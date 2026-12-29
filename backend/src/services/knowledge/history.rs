//! Revision previews load the selected document on demand and cache row indices.
mod align;
use crate::{
    knowledge::{Document, Revision, Summary},
    store::Store,
};
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Change {
    Added(usize),
    Edited(usize, usize),
    Removed(usize),
    Same(usize),
}

#[derive(Default)]
pub struct Diff {
    rows: Vec<Change>,
    changes: Vec<Change>,
    pub added: usize,
    pub edited: usize,
    pub removed: usize,
    pub metadata: bool,
}
impl Diff {
    pub fn compare(old: &Document, new: &Document) -> Self {
        let mut diff = Self {
            metadata: old.title != new.title
                || old.chapter != new.chapter
                || old.tags != new.tags
                || old.origin != new.origin
                || old.quest != new.quest,
            ..Default::default()
        };
        diff.rows = if old.quest.is_some() {
            nodes(old, new)
        } else {
            align::paragraphs(old, new)
        };
        for &item in &diff.rows {
            match item {
                Change::Same(_) => continue,
                Change::Added(_) => diff.added += 1,
                Change::Edited(_, _) => diff.edited += 1,
                Change::Removed(_) => diff.removed += 1,
            }
            diff.changes.push(item);
        }
        diff
    }
    pub fn rows(&self, only_changes: bool) -> &[Change] {
        if only_changes {
            &self.changes
        } else {
            &self.rows
        }
    }
}

fn nodes(old: &Document, new: &Document) -> Vec<Change> {
    let before: HashMap<_, _> = old
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id, i))
        .collect();
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for (i, line) in new.lines.iter().enumerate() {
        seen.insert(line.id);
        rows.push(match before.get(&line.id) {
            None => Change::Added(i),
            Some(&j) if line != &old.lines[j] => Change::Edited(j, i),
            _ => Change::Same(i),
        });
    }
    for (i, line) in old.lines.iter().enumerate() {
        if !seen.contains(&line.id) {
            rows.push(Change::Removed(i));
        }
    }
    rows
}

pub struct History {
    owner: String,
    key: String,
    head: i64,
    live: i64,
    versions: Vec<Revision>,
    chosen: i64,
    preview: Document,
    diff: Diff,
    same: bool,
}
impl History {
    pub fn open(db: &Store, owner: &str, summary: &Summary, latest: &Document) -> Result<Self> {
        ensure!(
            !owner.is_empty() && latest.key() == summary.key,
            "资料与账号不匹配"
        );
        let versions = db.document_revisions(owner, &summary.key)?;
        ensure!(
            versions.first().map(|r| r.number) == Some(summary.head),
            "资料已更新，请重新选择"
        );
        let chosen = versions.get(1).map_or(summary.head, |v| v.number);
        let preview = db.version(owner, &summary.key, chosen)?;
        ensure!(preview.key() == summary.key, "历史资料标识异常");
        Ok(Self {
            owner: owner.into(),
            key: summary.key.clone(),
            head: summary.head,
            live: summary.live,
            versions,
            chosen,
            diff: Diff::compare(&preview, latest),
            same: &preview == latest,
            preview,
        })
    }
    pub fn revisions(&self) -> &[Revision] {
        &self.versions
    }
    pub fn chosen(&self) -> i64 {
        self.chosen
    }
    pub fn preview(&self) -> &Document {
        &self.preview
    }
    pub fn diff(&self) -> &Diff {
        &self.diff
    }
    pub fn restorable(&self) -> bool {
        self.chosen < self.head && !self.same
    }
    pub fn select(&mut self, db: &Store, latest: &Document, rev: i64) -> Result<()> {
        ensure!(
            latest.key() == self.key && self.versions.iter().any(|r| r.number == rev),
            "版本不匹配"
        );
        let doc = db.version(&self.owner, &self.key, rev)?;
        ensure!(doc.key() == self.key, "历史资料标识异常");
        self.diff = Diff::compare(&doc, latest);
        self.same = &doc == latest;
        self.preview = doc;
        self.chosen = rev;
        Ok(())
    }
    pub fn restore(&self, db: &mut Store, owner: &str) -> Result<i64> {
        ensure!(
            owner == self.owner && self.restorable(),
            "账号或所选版本不适用"
        );
        db.restore_version(
            owner,
            &self.key,
            self.head,
            self.live,
            self.chosen,
            &self.preview,
        )
    }
}

#[cfg(test)]
mod tests;
