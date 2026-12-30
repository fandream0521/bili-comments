use super::*;
use crate::knowledge::{Document, Policy};
use std::{path::PathBuf, time::Instant};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "bili-vectors-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&path)?;
        Ok(Self(path.join("fixture.db")))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        for suffix in [
            "",
            "-wal",
            "-shm",
            ".vectors.db",
            ".vectors.db-wal",
            ".vectors.db-shm",
        ] {
            let mut name = self.0.as_os_str().to_owned();
            name.push(suffix);
            let _ = std::fs::remove_file(name);
        }
        let _ = std::fs::remove_dir(self.0.parent().unwrap());
    }
}
fn review(db: &mut Store, d: Document, rev: i64) -> Result<()> {
    let key = d.key();
    db.stage_docs("guest", &[d])?;
    db.review(
        "guest",
        &key,
        rev,
        &Policy {
            active: true,
            ..Default::default()
        },
    )
}

#[test]
#[ignore = "十万条独立片段；需要本机模型。设置 BILI_BENCH_FULL=1 执行全量冷启动推理"]
fn semantic_volume() -> Result<()> {
    let temp = Temp::new()?;
    let full = std::env::var("BILI_BENCH_FULL").as_deref() == Ok("1");
    let start = Instant::now();
    let mut db = Store::open(&temp.0)?;
    for n in 0..100 {
        let body = (0..1000)
            .map(|i| format!("铁矿石{:05}", n * 1000 + i))
            .collect::<Vec<_>>()
            .join("\n");
        let mut doc = Document::note(&format!("物品{n}"), "", &body);
        if n == 99 {
            doc.lines[999].body = "夜晚住宿的旅店".into();
        }
        review(&mut db, doc, 1)?;
    }
    ensure!(db.corpus_size("guest", "", "")? == 100000, "样本数不符");
    eprintln!("100k imported in {:?}", start.elapsed());
    let text = "夜晚住宿的旅店";
    if !full {
        // Isolate database and scoring speed. Simulate precomputed embeddings, except for the last row.
        let mut index = Index::open(&db)?;
        let mut after = 0;
        while after < 100000 {
            let (next, rows) = db.corpus_page("guest", "", "", after, 1024)?;
            ensure!(!rows.is_empty(), "页码异常");
            let mut batch = HashMap::new();
            for h in rows {
                if h.line.body == text {
                    continue;
                }
                let key = digest("guest", &h)?;
                let mut v = vec![0.; 512];
                v[key[0] as usize] = 1.;
                batch.insert(key, v);
            }
            index.save(&batch)?;
            after = next;
        }
    }
    drop(db);
    for i in 0..3 {
        let db = Store::reader(&temp.0)?;
        let start = Instant::now();
        let progress = Progress::default();
        let mut cache = Cache::default();
        let result = cache.query(&db, "guest", "", "", text, &progress)?;
        eprintln!(
            "pass {i}, full {full}, built {}, elapsed {:?}, size {}",
            progress.built(),
            start.elapsed(),
            std::fs::metadata(temp.0.with_extension("db.vectors.db"))?.len()
        );
        assert_eq!(progress.snapshot(), Some((100000, 100000)));
        assert_eq!(
            progress.built(),
            if i == 0 {
                if full { 100000 } else { 1 }
            } else {
                0
            }
        );
        assert_eq!(result[0].hit.line.body, text);
    }
    Ok(())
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
    use crate::services::knowledge::search::{Mode, Search};
    let temp = Temp::new()?;
    {
        let mut db = Store::open(&temp.0)?;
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
    Ok(())
}

#[test]
#[ignore = "需安装 BGE，验证重启、资料增量、跨页、账号隔离与清理"]
fn semantic_restart_and_incremental() -> Result<()> {
    let temp = Temp::new()?;
    let mut db = Store::open(&temp.0)?;
    let doc = Document::note(
        "笔记",
        "",
        "车站旁边有一家旅馆。\n可以在前台办理住宿手续。\n欢迎光临。",
    );
    review(&mut db, doc.clone(), 1)?;
    let run = |db: &Store, expected, rev| -> Result<()> {
        let mut cache = Cache::default();
        let p = Progress::default();
        let result = cache.query(db, "guest", "", "", "住宿手续", &p)?;
        assert_eq!(p.built(), expected);
        assert!(!result.is_empty() && result.iter().all(|m| m.hit.rev == rev));
        Ok(())
    };
    run(&db, 3, 1)?;
    drop(db);
    let mut db = Store::open(&temp.0)?;
    run(&db, 0, 1)?;
    let next = Document::note(
        "笔记",
        "",
        "欢迎光临。\n可以在前台办理住宿手续。\n地铁旁边有一家旅馆。",
    );
    db.stage_docs("guest", std::slice::from_ref(&next))?;
    run(&db, 0, 1)?;
    review(&mut db, next, 2)?;
    run(&db, 1, 2)?;
    let hit = db.corpus("guest", "", "", 2)?.remove(0);
    assert_ne!(digest("guest", &hit)?, digest("22", &hit)?);
    crate::store::vectors::clear(&temp.0)?;
    run(&db, 3, 2)?;
    assert_eq!(db.documents("guest")?[0].live, 2);
    db.integrity()?;
    Ok(())
}

#[test]
fn paging_reaches_tail_beyond_old_cap() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let body = (0..3077)
        .map(|i| format!("测试 {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    review(&mut db, Document::note("样本", "", &body), 1)?;
    let mut after = 0;
    let mut count = 0;
    loop {
        let (next, page) = db.corpus_page("guest", "", "", after, PAGE)?;
        if page.is_empty() {
            break;
        }
        assert!(next > after);
        after = next;
        for h in page {
            assert_eq!(h.line.body, format!("测试 {count}"));
            count += 1;
        }
    }
    assert_eq!(count, 3077);
    Ok(())
}

#[test]
#[ignore = "需安装 BGE，验证取消后复用已提交批次"]
fn semantic_resume() -> Result<()> {
    let temp = Temp::new()?;
    let mut db = Store::open(&temp.0)?;
    let body = (0..PAGE * 3)
        .map(|i| format!("矿石编号{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    review(&mut db, Document::note("测试", "", &body), 1)?;
    let progress = Progress::default();
    let p = progress.clone();
    let worker =
        std::thread::spawn(move || Cache::default().query(&db, "guest", "", "", "矿石", &p));
    let start = Instant::now();
    while progress.snapshot().is_none_or(|(done, _)| done <= PAGE) {
        ensure!(
            !worker.is_finished() && start.elapsed().as_secs() < 45,
            "未观察到首批提交"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    progress.cancel();
    assert!(worker.join().unwrap().is_err());
    let db = Store::open(&temp.0)?;
    let progress = Progress::default();
    let result = Cache::default().query(&db, "guest", "", "", "矿石", &progress)?;
    assert_eq!(result.len(), 80);
    assert!(progress.built() <= PAGE * 2);
    assert_eq!(progress.snapshot(), Some((PAGE * 3, PAGE * 3)));
    Ok(())
}
