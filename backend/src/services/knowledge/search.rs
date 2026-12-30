//! Search is local. All candidate lists are read from the same authorized snapshot.
mod bge;
mod semantic;
use super::{Hit, Result, Row, Store, Task};
use crate::{
    knowledge::{GLOSSARY_KEY, terms},
    services::tasks::Worker,
};
use semantic::{Cache, Progress};
use std::collections::{HashMap, HashSet};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Hybrid,
    Exact,
    Semantic,
    Fusion,
}

/// Keep selection signals separate from localized match explanations.
#[derive(Default, Clone, Copy)]
pub(super) struct Relevance {
    pub body_terms: usize,
    pub alias: bool,
    pub similarity: Option<f32>,
}

#[derive(Clone)]
pub struct Match {
    pub(super) relevance: Relevance,
    pub hit: Hit,
    pub reason: String,
    pub repeated: bool,
}
impl From<Hit> for Match {
    fn from(hit: Hit) -> Self {
        Self {
            hit,
            relevance: Relevance::default(),
            reason: String::new(),
            repeated: false,
        }
    }
}

#[derive(Default)]
pub struct Search {
    worker: Worker<Cache, Vec<Match>>,
    progress: Progress,
}
impl Drop for Search {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Search {
    pub fn cancel(&self) {
        self.progress.cancel();
        self.worker.cancel();
    }
    pub fn computed(&self) -> usize {
        self.progress.built()
    }
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.progress.snapshot()
    }
    pub fn query(
        &mut self,
        db: &Store,
        owner: &str,
        bv: &str,
        scope: &str,
        mode: Mode,
        text: &str,
    ) -> Task<Vec<Match>> {
        let (owner, bv, scope, text) = (
            owner.to_owned(),
            bv.to_owned(),
            scope.to_owned(),
            text.to_owned(),
        );
        self.cancel();
        self.progress = Progress::default();
        let progress = self.progress.clone();
        self.worker.run(db, move |db, cache| {
            if matches!(mode, Mode::Semantic | Mode::Fusion) {
                let hits = cache.query(db, &owner, &bv, &scope, &text, &progress)?;
                if mode == Mode::Fusion {
                    return fusion(db, &owner, &bv, &scope, &text, hits);
                }
                return Ok(hits);
            }
            db.read_snapshot(|db| {
                let exact = db.lookup(&owner, &bv, &text, &scope, false)?;
                if mode == Mode::Exact {
                    let terms = tokens(&text);
                    return Ok(exact
                        .into_iter()
                        .map(|hit| {
                            let mut item = Match::from(hit);
                            item.relevance.body_terms =
                                body_matches(&terms, &item.hit.line.body.to_ascii_lowercase())
                                    .len();
                            item
                        })
                        .collect());
                }
                hybrid(db, &owner, &bv, &scope, &text, exact)
            })
        })
    }
    pub fn context(
        &mut self,
        db: &Store,
        owner: &str,
        rows: &[Row],
        scope: &str,
    ) -> Task<Vec<Match>> {
        let (owner, scope) = (owner.to_owned(), scope.to_owned());
        let rows = rows[rows.len().saturating_sub(4)..].to_vec();
        self.cancel();
        self.progress = Progress::default();
        self.worker.run(db, move |db, _| {
            Ok(db
                .suggest(&owner, &rows, &scope)?
                .into_iter()
                .map(Match::from)
                .collect())
        })
    }
}

pub(super) fn tokens(query: &str) -> Vec<String> {
    let mut out = vec![];
    for group in query.split_whitespace() {
        let clean = group.trim_matches(|c: char| !c.is_alphanumeric());
        let parts = if clean.chars().count() == 1 {
            clean.to_ascii_lowercase()
        } else {
            terms(clean)
        };
        for part in parts.split_whitespace() {
            if part == "资料" && clean != part {
                // Plain notes all share the chapter 我的资料 and speaker 资料.
                continue;
            }
            if !matches!(
                part,
                "什么"
                    | "怎么"
                    | "为什么"
                    | "为何"
                    | "到底"
                    | "请问"
                    | "哪个"
                    | "这个"
                    | "一个"
                    | "那个"
                    | "就是"
                    | "是什"
                    | "不是"
                    | "的是"
                    | "可以"
                    | "谁的"
                    | "哪里"
                    | "时候"
                    | "如何"
                    | "说的"
                    | "知道"
                    | "了什"
                    | "为什"
                    | "么时"
            ) && !out.iter().any(|v| v == part)
            {
                out.push(part.to_string());
                if out.len() == 32 {
                    return out;
                }
            }
        }
    }
    out
}

// Only expand explicit, whole entries. Do not feed user-provided FTS syntax to SQLite.
fn expand(query: &str, glossary: &str) -> Vec<String> {
    let query = query.to_ascii_lowercase();
    let mut out = Vec::new();
    for line in glossary.lines() {
        let line = line.to_ascii_lowercase();
        let group: Vec<_> = line.split(['=', '＝']).map(str::trim).collect();
        if !(2..=8).contains(&group.len())
            || group.iter().any(|s| {
                !(2..=32).contains(&s.chars().count()) || !s.chars().all(char::is_alphanumeric)
            })
        {
            continue;
        }
        let present = |word: &str| {
            if word.is_ascii() {
                query
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|s| s == word)
            } else {
                query.contains(word)
            }
        };
        if !group.iter().any(|w| present(w)) {
            continue;
        }
        for word in group {
            if !present(word) && !out.iter().any(|s| s == word) && !terms(word).is_empty() {
                out.push(word.to_owned());
                if out.len() == 12 {
                    return out;
                }
            }
        }
    }
    out
}

// Explain matches using complete original words where possible (风之翼, not 风之、之翼).
fn matched_phrases(query: &str, body: &str, matches: &[&String]) -> String {
    let mut sample: Vec<&str> = Vec::new();
    let lower = query.to_ascii_lowercase();
    for group in lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        if body.contains(group)
            && matches.iter().any(|word| group.contains(word.as_str()))
            && !sample.contains(&group)
        {
            sample.push(group);
        }
    }
    for word in matches {
        if !sample.iter().any(|s| s.contains(word.as_str())) {
            sample.push(word);
        }
    }
    sample.truncate(3);
    sample.join("、")
}

#[derive(Default)]
struct Evidence {
    exact: bool,
    words: bool,
    synonym: bool,
    score: usize,
}

fn body_matches<'a>(words: &'a [String], body: &str) -> Vec<&'a String> {
    let body_terms = terms(body);
    let set: HashSet<_> = body_terms.split_whitespace().collect();
    words
        .iter()
        .filter(|s| {
            set.contains(s.as_str())
                || (!s.is_ascii() && s.chars().count() == 1 && body.contains(*s))
        })
        .collect()
}

fn hybrid(
    db: &Store,
    owner: &str,
    bv: &str,
    scope: &str,
    query: &str,
    exact: Vec<Hit>,
) -> Result<Vec<Match>> {
    let words = tokens(query);
    if !query.chars().any(char::is_alphanumeric) {
        return Ok(vec![]);
    }
    let aliases = db
        .glossary(owner, bv)?
        .map(|doc| expand(query, &doc.raw))
        .unwrap_or_default();
    let partial = db.related(owner, bv, scope, &words)?;
    let expanded = db.related(
        owner,
        bv,
        scope,
        &aliases.iter().map(|s| terms(s)).collect::<Vec<_>>(),
    )?;

    // Weighted reciprocal rank fusion. Preserve exact matches ahead of partial matches.
    let mut candidates = Vec::<(Hit, Evidence)>::new();
    let mut index = HashMap::new();
    for (channel, list) in [exact, partial, expanded].into_iter().enumerate() {
        for (rank, h) in list.into_iter().enumerate() {
            if h.key == GLOSSARY_KEY {
                continue;
            }
            let key = (h.owner.clone(), h.key.clone(), h.rev, h.line.id);
            let i = *index.entry(key).or_insert_with(|| {
                candidates.push((h, Evidence::default()));
                candidates.len() - 1
            });
            let e = &mut candidates[i].1;
            match channel {
                0 => e.exact = true,
                1 => e.words = true,
                _ => e.synonym = true,
            }
            e.score += [3000, 1200, 1100][channel] / (20 + rank);
        }
    }
    // A title/alias can match every paragraph. Prefer the actual passages that contain the keywords.
    let mut ranked = Vec::new();
    for (h, mut e) in candidates {
        let body = h.line.body.to_ascii_lowercase();
        let matches = body_matches(&words, &body);
        let mut relevance = Relevance {
            body_terms: matches.len(),
            ..Default::default()
        };
        let mut reasons = Vec::new();
        if e.exact {
            reasons.push("关键词齐全".to_string());
        }
        if !matches.is_empty() {
            e.score += matches.len() * 12;
            let sample = matched_phrases(query, &body, &matches);
            reasons.push(format!("原文含 {sample}"));
        } else if e.words {
            reasons.push("标题、章节、说话人或别名".into());
        }
        if e.synonym {
            if let Some(word) = aliases.iter().find(|word| {
                if word.is_ascii() {
                    body.split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|s| s == word.as_str())
                } else {
                    body.contains(word.as_str())
                }
            }) {
                relevance.alias = true;
                e.score += 18;
                reasons.push(format!("词表关联 {word}"));
            } else {
                reasons.push("词表关联".into());
            }
        }
        ranked.push((
            (e.exact, e.score),
            Match {
                hit: h,
                relevance,
                reason: reasons.join(" · "),
                repeated: false,
            },
        ));
    }
    ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    Ok(collapse(ranked.into_iter().map(|(_, m)| m)))
}
fn collapse(ranked: impl Iterator<Item = Match>) -> Vec<Match> {
    let mut seen = HashSet::new();
    let mut results = Vec::new();
    for mut item in ranked {
        item.repeated = repeated(&mut seen, &item.hit);
        results.push(item);
    }
    // Reserve room for distinct results before including other sources.
    results.sort_by_key(|m| m.repeated);
    results.truncate(80);
    results
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod evaluation;

pub(super) fn repeated(seen: &mut HashSet<(String, bool, String)>, hit: &Hit) -> bool {
    let line = &hit.line;
    let text = line.body.split_whitespace().collect::<Vec<_>>().join(" ");
    let key = text.trim_end_matches(['。', '！', '!', '.', '…']);
    !key.is_empty() && !seen.insert((line.who.clone(), line.option, key.to_owned()))
}

fn fusion(
    db: &Store,
    owner: &str,
    bv: &str,
    scope: &str,
    text: &str,
    semantic: Vec<Match>,
) -> Result<Vec<Match>> {
    let lexical = db.read_snapshot(|db| {
        let exact = if text.split_whitespace().count() <= 12 {
            db.lookup(owner, bv, text, scope, false)?
        } else {
            vec![]
        };
        hybrid(db, owner, bv, scope, text, exact)
    })?;
    let mut merged: Vec<(f64, Match)> = vec![];
    let mut index = HashMap::new();
    for (weight, list) in [(1.2, semantic), (1., lexical)] {
        for (i, m) in list.into_iter().enumerate() {
            let h = &m.hit;
            let key = (h.owner.clone(), h.key.clone(), h.rev, h.line.id);
            let score = weight / (5 + i) as f64;
            if let Some(&id) = index.get(&key) {
                let (value, item): &mut (f64, Match) = &mut merged[id];
                *value += score;
                // The semantic list is merged first, followed by lexical matches.
                item.relevance.body_terms = m.relevance.body_terms;
                item.relevance.alias = m.relevance.alias;
                item.reason.push_str(" · ");
                item.reason.push_str(&m.reason);
            } else {
                index.insert(key, merged.len());
                merged.push((score, m));
            }
        }
    }
    merged.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(collapse(merged.into_iter().map(|(_, m)| m)))
}
