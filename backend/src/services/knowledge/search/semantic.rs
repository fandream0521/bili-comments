use super::{
    Hit, Match, Store,
    bge::{Encoder, Vector},
    collapse,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

// Keep one bounded in-memory cache per search worker. Never use the cache to determine visibility.
const MAX: usize = 3000;
#[derive(Default)]
pub(super) struct Cache {
    encoder: Option<Encoder>,
    vectors: HashMap<[u8; 32], Vec<Vector>>,
}
#[derive(Default)]
struct State {
    total: AtomicUsize,
    done: AtomicUsize,
    cancelled: AtomicBool,
}
#[derive(Clone, Default)]
pub(super) struct Progress(Arc<State>);
impl Progress {
    pub fn snapshot(&self) -> Option<(usize, usize)> {
        let total = self.0.total.load(Relaxed);
        (total != 0).then(|| (self.0.done.load(Relaxed), total))
    }
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Relaxed);
    }
    fn check(&self) -> Result<()> {
        ensure!(!self.0.cancelled.load(Relaxed), "已停止语义检索");
        Ok(())
    }
}
fn passages(hit: &Hit) -> Vec<String> {
    let prefix = format!(
        "{} {} ",
        hit.title.chars().take(48).collect::<String>(),
        hit.line.who.chars().take(32).collect::<String>()
    );
    let chars = hit.line.body.chars().collect::<Vec<_>>();
    let mut chunks = vec![];
    for start in (0..chars.len()).step_by(380) {
        let end = (start + 420).min(chars.len());
        let mut text = prefix.clone();
        text.extend(&chars[start..end]);
        chunks.push(text);
        if end == chars.len() {
            break;
        }
    }
    chunks
}

// Drain a dynamic work list. Short dialogue nodes and long table records have very different costs.
fn compute(
    encoder: &Encoder,
    missing: &[([u8; 32], &Hit)],
    progress: &Progress,
) -> Result<HashMap<[u8; 32], Vec<Vector>>> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(4)
        .min(missing.len());
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for _ in 0..threads {
            jobs.push(
                std::thread::Builder::new().spawn_scoped(scope, || -> Result<Vec<_>> {
                    let mut entries = vec![];
                    while let Some((key, hit)) = missing.get(next.fetch_add(1, Relaxed)) {
                        let mut parts = vec![];
                        for text in passages(hit) {
                            progress.check()?;
                            parts.push(encoder.encode(&text));
                        }
                        entries.push((*key, parts));
                        progress.0.done.fetch_add(1, Relaxed);
                    }
                    Ok(entries)
                })?,
            );
        }
        let mut out = HashMap::new();
        for job in jobs {
            out.extend(
                job.join()
                    .map_err(|_| anyhow::anyhow!("语义检索线程异常"))??,
            );
        }
        Ok(out)
    })
}

impl Cache {
    pub fn query(
        &mut self,
        db: &Store,
        owner: &str,
        bv: &str,
        scope: &str,
        text: &str,
        progress: &Progress,
    ) -> Result<Vec<Match>> {
        progress.check()?;
        ensure!(text.chars().count() <= 256, "问题最多 256 字");
        if !text.chars().any(char::is_alphanumeric) {
            return Ok(vec![]);
        }
        let rows = db.corpus(owner, bv, scope, MAX + 1)?;
        ensure!(
            rows.len() <= MAX,
            "语义检索一次最多覆盖 {MAX} 个片段，请限定章节或改用混合检索"
        );
        if rows.is_empty() {
            return Ok(vec![]);
        }
        progress.0.total.store(rows.len(), Relaxed);
        if self.encoder.is_none() {
            self.encoder = Some(Encoder::load(
                &crate::services::storage::Storage::local().embedding_model(),
            )?);
        }
        let encoder = self.encoder.as_ref().expect("loaded");
        progress.check()?;
        let query = encoder.encode(&format!(
            "为这个句子生成表示以用于检索相关文章：{}",
            text.trim()
        ));
        let mut keep = std::collections::HashSet::new();
        let mut missing = vec![];
        let mut keys = Vec::with_capacity(rows.len());
        for h in &rows {
            progress.check()?;
            let key: [u8; 32] =
                Sha256::digest(serde_json::to_vec(&(&h.title, &h.line.who, &h.line.body))?).into();
            keys.push(key);
            if keep.insert(key) && !self.vectors.contains_key(&key) {
                missing.push((key, h));
            }
        }
        self.vectors.retain(|id, _| keep.contains(id));
        progress.0.done.store(rows.len() - missing.len(), Relaxed);
        self.vectors.extend(compute(encoder, &missing, progress)?);
        let mut ranked = Vec::new();
        for (h, key) in rows.into_iter().zip(keys) {
            progress.check()?;
            let parts = self.vectors.get(&key).context("片段向量缺失")?;
            let score = parts
                .iter()
                .map(|v| query.dot(v))
                .fold(f32::NEG_INFINITY, f32::max);
            if score >= 0.30 {
                ranked.push((
                    score,
                    Match {
                        hit: h,
                        reason: format!("语义相似度 {score:.3}"),
                        repeated: false,
                    },
                ));
            }
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let results = collapse(ranked.into_iter().map(|(_, m)| m));
        // Encoding can take seconds. Re-check every returned passage in a fresh transaction.
        db.read_snapshot(|db| {
            for m in &results {
                progress.check()?;
                let h = &m.hit;
                ensure!(
                    db.resolve(owner, bv, h, h.line.id, false)?.as_ref() == Some(h),
                    "资料权限或版本已变更，请重新检索"
                );
            }
            Ok(results)
        })
    }
}
#[test]
fn cancellation_and_visibility_without_model() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut cache = Cache::default();
    let p = Progress::default();
    db.stage_docs(
        "11",
        &[crate::knowledge::Document::note("测试", "", "测试材料")],
    )?;
    assert!(cache.query(&db, "11", "", "", "测试", &p)?.is_empty());
    assert!(
        cache
            .query(&db, "11", "", "", &"字".repeat(257), &p)
            .is_err()
    );
    p.cancel();
    assert!(cache.query(&db, "11", "", "", "测试", &p).is_err());
    assert!(cache.encoder.is_none());
    Ok(())
}

#[test]
fn long_records_include_the_tail_and_share_boundaries() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut doc = crate::knowledge::Document::note("记录", "", "内容");
    doc.lines[0].body = format!("{}最后一行", "行".repeat(3996));
    db.stage_docs("11", std::slice::from_ref(&doc))?;
    let policy = crate::knowledge::Policy {
        active: true,
        reader: "22".into(),
        bv: "BV1pjmDznE1N".into(),
        ..Default::default()
    };
    db.review("11", &doc.key(), 1, &policy)?;
    assert!(db.corpus("22", "", "", 20)?.is_empty());
    assert!(db.corpus("33", &policy.bv, "", 20)?.is_empty());
    assert!(db.corpus("22", &policy.bv, "其他", 20)?.is_empty());
    let hit = db.corpus("22", &policy.bv, "", 20)?.remove(0);
    let parts = passages(&hit);
    assert!(parts.last().unwrap().ends_with("最后一行"));
    assert!(parts.iter().all(|s| s.chars().count() <= 502));
    db.disable_doc("11", &doc.key())?;
    assert!(db.corpus("22", &policy.bv, "", 20)?.is_empty());
    Ok(())
}

#[test]
#[ignore = "需安装本机 BGE 模型，使用临时库检查只读后台任务和权限变动"]
fn semantic_disk_worker() -> Result<()> {
    use super::{Mode, Search};
    use crate::knowledge::{Document, Policy};
    let path = std::env::temp_dir().join(format!(
        "semantic-worker-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    {
        let mut db = Store::open(&path)?;
        let mut worker = Search::default();
        let doc = Document::note("旅店", "", "这里夜间提供住宿。\n住宿须知：不要喧哗。");
        db.stage_docs("11", std::slice::from_ref(&doc))?;
        db.review(
            "11",
            &doc.key(),
            1,
            &Policy {
                active: true,
                ..Default::default()
            },
        )?;
        let search = |worker: &mut Search, db: &Store| -> Result<Vec<Match>> {
            let task = worker.query(db, "11", "", "", Mode::Semantic, "晚上能住在哪里");
            let start = std::time::Instant::now();
            loop {
                if let Some(result) = task.poll() {
                    return result;
                }
                ensure!(start.elapsed().as_secs() < 20, "后台查询超时");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let cold = search(&mut worker, &db)?;
        assert!(!cold.is_empty());
        assert_eq!(worker.progress(), Some((2, 2)));
        assert_eq!(cold[0].hit, search(&mut worker, &db)?[0].hit);
        db.disable_doc("11", &doc.key())?;
        assert!(search(&mut worker, &db)?.is_empty());
    }
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn too_many_passages_are_not_silently_truncated() -> Result<()> {
    use crate::knowledge::{Document, Policy};
    let mut db = Store::open(":memory:")?;
    let doc = Document::note("资料", "", "整段\n".repeat(MAX + 1).as_str());
    db.stage_docs("guest", std::slice::from_ref(&doc))?;
    db.review(
        "guest",
        &doc.key(),
        1,
        &Policy {
            active: true,
            ..Default::default()
        },
    )?;
    let mut cache = Cache::default();
    let err = cache
        .query(&db, "guest", "", "", "片段", &Progress::default())
        .err()
        .unwrap();
    assert!(err.to_string().contains("限定章节"));
    assert!(cache.encoder.is_none());
    Ok(())
}
