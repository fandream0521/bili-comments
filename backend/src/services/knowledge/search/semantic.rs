use super::{Hit, Match, Store, bge::Encoder, collapse};
use crate::store::vectors::{Index, Key};
use anyhow::{Context, Result, ensure};
use ndarray::ArrayView1;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

// Keep one bounded in-memory cache per search worker. Never use the cache to determine visibility.
const PAGE: usize = 128;
const HOT: usize = 4096;
// Version the input recipe together with the pinned checkpoint and tokenizer.
fn digest(owner: &str, h: &Hit) -> Result<Key> {
    Ok(Sha256::digest(serde_json::to_vec(&(
        "bge-zh-354763b9-45bbac6b-420x380-v1",
        owner,
        &h.owner,
        &h.title,
        &h.line.who,
        &h.line.body,
    ))?)
    .into())
}
#[derive(Default)]
pub(super) struct Cache {
    encoder: Option<Encoder>,
    vectors: HashMap<Key, Vec<f32>>,
    index: Option<Index>,
}
#[derive(Default)]
struct State {
    total: AtomicUsize,
    done: AtomicUsize,
    built: AtomicUsize,
    cancelled: AtomicBool,
}
#[derive(Clone, Default)]
pub(super) struct Progress(Arc<State>);
impl Progress {
    pub fn snapshot(&self) -> Option<(usize, usize)> {
        let total = self.0.total.load(Relaxed);
        (total != 0).then(|| (self.0.done.load(Relaxed), total))
    }
    pub fn built(&self) -> usize {
        self.0.built.load(Relaxed)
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
    missing: &[(Key, &Hit)],
    progress: &Progress,
) -> Result<HashMap<Key, Vec<f32>>> {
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
                            parts.extend(encoder.encode(&text));
                        }
                        entries.push((*key, parts));
                        progress.0.built.fetch_add(1, Relaxed);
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
        let total = db.corpus_size(owner, bv, scope)?;
        if total == 0 {
            return Ok(vec![]);
        }
        progress.0.total.store(total, Relaxed);
        if self.index.is_none() {
            self.index = Some(Index::open(db)?);
        }
        let index = self.index.as_mut().expect("open index");
        if total > HOT || self.vectors.len() + total > HOT * 2 {
            self.vectors.clear();
        }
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
        let mut best = Vec::new();
        let mut after = 0;
        let mut scanned = 0;
        while scanned < total {
            progress.check()?;
            let (next, rows) = db.corpus_page(owner, bv, scope, after, PAGE)?;
            ensure!(
                !rows.is_empty() && scanned + rows.len() <= total,
                "检索范围变化，请重新检索"
            );
            after = next;
            scanned += rows.len();
            let keys = rows
                .iter()
                .map(|h| digest(owner, h))
                .collect::<Result<Vec<_>>>()?;
            let cold = keys
                .iter()
                .copied()
                .filter(|k| !self.vectors.contains_key(k))
                .collect::<Vec<_>>();
            let mut page = if cold.is_empty() {
                HashMap::new()
            } else {
                index.load(&cold)?
            };
            let mut seen = std::collections::HashSet::new();
            let missing = keys
                .iter()
                .copied()
                .zip(&rows)
                .filter(|(key, _)| {
                    seen.insert(*key) && !self.vectors.contains_key(key) && !page.contains_key(key)
                })
                .collect::<Vec<_>>();
            progress
                .0
                .done
                .fetch_add(rows.len() - missing.len(), Relaxed);
            let built = compute(encoder, &missing, progress)?;
            progress.check()?;
            index.save(&built)?;
            page.extend(built);
            for (h, key) in rows.into_iter().zip(keys) {
                progress.check()?;
                let parts = self
                    .vectors
                    .get(&key)
                    .or_else(|| page.get(&key))
                    .context("片段向量缺失")?;
                let score = parts
                    .chunks_exact(512)
                    .map(|v| query.dot(&ArrayView1::from(v)))
                    .fold(f32::NEG_INFINITY, f32::max);
                if score >= 0.30 {
                    best.push((score, h));
                }
            }
            if total <= HOT {
                self.vectors.extend(page);
            }
            // Merge only the highest-scoring distinct passages and their best duplicates.
            best.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut unique = std::collections::HashSet::new();
            let mut repeats = vec![];
            let mut top = vec![];
            for item in best {
                if super::repeated(&mut unique, &item.1) {
                    repeats.push(item);
                } else {
                    top.push(item);
                }
                if top.len() == 80 {
                    break;
                }
            }
            top.extend(repeats.into_iter().take(80 - top.len()));
            best = top;
        }
        let results = collapse(best.into_iter().map(|(score, hit)| Match {
            hit,
            relevance: super::Relevance {
                similarity: Some(score),
                ..Default::default()
            },
            reason: format!("语义相似度 {score:.3}"),
            repeated: false,
        }));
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
#[cfg(test)]
mod tests;
