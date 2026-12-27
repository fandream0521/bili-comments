use crate::store::{Row, Store};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
pub type Key = (String, String);
pub const PAGE_SIZE: usize = 20;

pub struct Thread {
    pub key: Key,
    pub main: Option<usize>,
    pub replies: Vec<usize>,
}
impl Thread {
    fn lead(&self) -> usize {
        self.main.unwrap_or_else(|| self.replies[0])
    }
}

#[derive(Default, Clone)]
pub struct Folds {
    default: Option<bool>,
    controls: Option<(bool, bool)>,
    changes: HashMap<Key, bool>,
    limits: HashMap<Key, usize>,
}
impl Folds {
    pub fn visible(&self, key: &Key, count: usize) -> usize {
        match self.changes.get(key).copied().or(self.default) {
            Some(false) => 0,
            Some(true) => count,
            None => count.min(2),
        }
    }
    pub fn limit(&self, key: &Key) -> usize {
        self.limits.get(key).copied().unwrap_or(50)
    }
    pub fn more(&mut self, key: &Key) {
        self.limits.insert(key.clone(), self.limit(key) + 50);
    }
    pub fn set(&mut self, key: &Key, open: bool) {
        self.limits.remove(key);
        self.changes.insert(key.clone(), open);
        self.controls = None;
    }
    pub fn all(&mut self, open: bool) {
        self.default = Some(open);
        self.controls = None;
        self.changes.clear();
        self.limits.clear();
    }
}

#[derive(Default)]
pub struct Feed {
    pub groups: Vec<Thread>,
    pub targets: HashMap<usize, String>,
    pub folds: Folds,
    pub full_text: HashSet<Key>,
    pub order: u8,
    pub page: usize,
    pub epoch: u64,
}
impl Feed {
    /// Only fold changes and a new result set affect these buttons.
    pub fn fold_controls(&mut self) -> (bool, bool) {
        if let Some(state) = self.folds.controls {
            return state;
        }
        let (mut open, mut close) = (false, false);
        for g in &self.groups {
            if g.main.is_none() || g.replies.is_empty() {
                continue;
            }
            let shown = self.folds.visible(&g.key, g.replies.len());
            open |= shown < g.replies.len();
            close |= shown > 0;
            if open && close {
                break;
            }
        }
        self.folds.controls = Some((open, close));
        (open, close)
    }
    pub fn restore_display(&mut self, old: &mut Feed) {
        self.folds = std::mem::take(&mut old.folds);
        self.folds.controls = None;
        self.full_text = std::mem::take(&mut old.full_text);
        self.epoch = old.epoch;
    }
    pub fn reset(&mut self) {
        self.page = 0;
        self.epoch = self.epoch.wrapping_add(1);
        self.folds = Folds::default();
        self.full_text.clear();
    }
    pub fn rebuild(&mut self, rows: &[Row], db: &Store) -> anyhow::Result<()> {
        self.groups.clear();
        self.targets.clear();
        let mut roots = HashMap::new();
        self.folds.controls = None;
        for (i, r) in rows.iter().enumerate() {
            let c = &r.item;
            let root = if c.root.is_empty() { &c.id } else { &c.root };
            let index = *roots.entry((&r.bv, root)).or_insert_with(|| {
                let idx = self.groups.len();
                self.groups.push(Thread {
                    key: (r.bv.clone(), root.clone()),
                    main: None,
                    replies: Vec::new(),
                });
                idx
            });
            if c.root.is_empty() {
                self.groups[index].main = Some(i);
            } else {
                self.groups[index].replies.push(i);
            }
        }
        drop(roots);
        // Only index authors who are actually addressed. Most direct replies
        // already display their root, and need no additional name lookup.
        let mut authors = HashMap::new();
        for t in &self.groups {
            for &i in &t.replies {
                let row = &rows[i];
                let c = &row.item;
                if !c.parent.is_empty() && (c.parent != c.root || t.main.is_none()) {
                    authors.insert((row.bv.as_str(), c.parent.as_str()), None);
                }
            }
        }
        if !authors.is_empty() {
            for r in rows {
                if let Some(slot) = authors.get_mut(&(r.bv.as_str(), r.item.id.as_str())) {
                    *slot = Some(r.item.name.as_str());
                }
            }
        }
        for t in &mut self.groups {
            t.replies.sort_by(|&a, &b| {
                (&rows[a].item.time, &rows[a].item.id).cmp(&(&rows[b].item.time, &rows[b].item.id))
            });
            for &i in &t.replies {
                let r = &rows[i];
                let c = &r.item;
                if c.parent.is_empty() || (c.root == c.parent && t.main.is_some()) {
                    continue;
                }
                let target = match authors.get(&(r.bv.as_str(), c.parent.as_str())) {
                    Some(Some(name)) => Some((*name).to_owned()),
                    _ => db.author(&r.bv, &c.parent)?,
                };
                if let Some(name) = target {
                    self.targets.insert(i, name);
                }
            }
        }
        self.sort(rows);
        self.page = self
            .page
            .min(self.groups.len().saturating_sub(1) / PAGE_SIZE);
        Ok(())
    }
    pub fn sort(&mut self, rows: &[Row]) {
        self.groups.sort_by_key(|t| {
            let c = &rows[t.lead()].item;
            rank(self.order, t.replies.len(), c.likes, &c.time, &c.id)
        });
    }
}

pub(crate) fn rank<'a>(
    order: u8,
    replies: usize,
    likes: i64,
    time: &'a str,
    id: &'a str,
) -> Reverse<(i64, &'a str, &'a str)> {
    let score = match order {
        1 => 0,
        2 => replies as i64,
        _ => likes.saturating_add(replies as i64),
    };
    Reverse((score, time, id))
}
