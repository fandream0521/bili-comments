//! Recommendations are a local convenience. Preview and confirm always re-check authorization.
use super::{Hit, MAX_BYTES, Match, Result, Store, Turn, payload};
use crate::{
    knowledge::GLOSSARY_KEY,
    services::knowledge::search::{Relevance, repeated, tokens},
};
use std::collections::HashSet;

const PICKS: usize = 3;
pub struct Candidate {
    pub hit: Hit,
    pub allowed: bool,
    pub reason: String,
    pub recommended: bool,
}

pub fn candidates(
    db: &Store,
    owner: &str,
    scope: &str,
    question: &str,
    previous: Option<&Turn>,
    hits: Vec<Match>,
) -> Result<Vec<Candidate>> {
    let mut rows = db.read_snapshot(|db| {
        // Only fresh search hits carry relevance. Keep other previous quotes for manual reuse.
        let prior = previous
            .into_iter()
            .flat_map(|t| &t.claims)
            .map(|c| Match::from(c.hit.clone()));
        let mut rows = vec![];
        let mut ids = HashSet::new();
        let mut seen = HashSet::new();
        for m in hits.into_iter().chain(prior) {
            let hit = m.hit;
            if (!scope.is_empty() && hit.chapter != scope)
                || !ids.insert((hit.owner.clone(), hit.key.clone(), hit.rev, hit.line.id))
            {
                continue;
            }
            if let Some(allowed) = db.question_access(owner, &hit)? {
                let mut reason = m.reason;
                if reason.is_empty() && m.relevance.body_terms > 0 {
                    reason = "正文匹配".into();
                }
                if previous.is_some_and(|turn| turn.claims.iter().any(|c| c.hit == hit)) {
                    reason = format!("上轮引用  {reason}").trim_end().to_owned();
                }
                if repeated(&mut seen, &hit) {
                    reason = format!("正文重复  {reason}");
                }
                rows.push((
                    Candidate {
                        hit,
                        allowed,
                        reason,
                        recommended: false,
                    },
                    m.relevance,
                ));
            }
        }
        Ok(rows)
    })?;
    recommend(&mut rows, question, previous)?;
    rows.sort_by_key(|(c, _)| !c.recommended);
    Ok(rows.into_iter().map(|(c, _)| c).collect())
}

fn recommend(
    rows: &mut [(Candidate, Relevance)],
    question: &str,
    previous: Option<&Turn>,
) -> Result<()> {
    let eligible = |c: &Candidate| c.allowed && c.hit.key != GLOSSARY_KEY;
    let mut best_terms = 0;
    let mut best_similarity = 0.0_f32;
    for (_, r) in rows.iter().filter(|(c, _)| eligible(c)) {
        best_terms = best_terms.max(r.body_terms);
        best_similarity = best_similarity.max(r.similarity.unwrap_or_default());
    }
    // Preserve the chosen retrieval mode's order, filtering weak and redundant evidence.
    // A single common bigram in a longer question is usually an accidental match.
    let floor = if tokens(question).len() >= 5 { 2 } else { 1 };
    let min_terms = best_terms.div_ceil(2).clamp(floor, 3);
    let min_similarity = (best_similarity - 0.09).max(0.50);
    let mut sources = Vec::<&Hit>::new();
    let mut seen = HashSet::new();
    for (c, r) in rows {
        if !eligible(c)
            || (!r.alias
                && r.body_terms < min_terms
                && !r.similarity.is_some_and(|s| s >= min_similarity))
        {
            continue;
        }
        let h = &c.hit;
        if sources
            .iter()
            .filter(|other| other.key == h.key && other.owner == h.owner)
            .count()
            >= 2
        {
            continue;
        }
        let proposed = sources.iter().copied().chain([h]);
        if payload(question.trim(), previous, proposed)?.len() > MAX_BYTES || repeated(&mut seen, h)
        {
            continue;
        }
        sources.push(h);
        c.recommended = true;
        if sources.len() == PICKS {
            break;
        }
    }
    Ok(())
}
