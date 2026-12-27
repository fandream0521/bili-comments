use crate::store::{Page, Threads};
use std::collections::HashSet;

pub(super) struct Scan {
    existing: HashSet<String>,
    roots: HashSet<String>,
    known_run: usize,
}
impl Scan {
    pub fn new(existing: HashSet<String>) -> Self {
        Self {
            existing,
            roots: HashSet::new(),
            known_run: 0,
        }
    }
    // Query only incoming IDs. Keep newly admitted IDs locally too, since
    // the UI may not have committed a previous page yet.
    pub fn lookup(&mut self, db: &crate::store::Store, page: &Page) -> anyhow::Result<()> {
        let ids: Vec<_> = page
            .rows
            .iter()
            .map(|r| r.id.as_str())
            .filter(|id| !self.existing.contains(*id))
            .collect();
        self.existing.extend(db.known_on_page(&page.bv, &ids)?);
        Ok(())
    }
    pub fn admit(&mut self, page: &mut Page, remaining: &mut usize) {
        if !page.latest || page.gate {
            self.known_run = 0;
        }
        // Admit roots first so a truncated batch cannot orphan newly discovered replies.
        page.rows.sort_by_key(|c| !c.root.is_empty());
        page.rows.retain(|c| {
            let known = self.existing.contains(&c.id);
            if !known {
                if *remaining == 0 {
                    return false;
                }
                *remaining -= 1;
                self.existing.insert(c.id.clone());
            }
            if c.root.is_empty() && self.roots.insert(c.id.clone()) {
                if !page.latest || page.gate || !known {
                    self.known_run = 0;
                } else if !c.media.tags.iter().any(|t| t == "置顶") {
                    self.known_run += 1;
                }
            }
            true
        });
    }
    pub fn caught_up(&self, page: &Page) -> bool {
        page.latest && !page.gate && self.known_run >= 20 && page.action == "加载后续评论"
    }
}

#[derive(Default)]
pub(super) struct Progress {
    pub seen: HashSet<String>,
    expected: Threads,
    saved: Threads,
    skip: Threads,
    complete: Threads,
    prior: Threads,
    reused: usize,
    pub network: bool,
}

impl Progress {
    pub fn with_marks(prior: Threads) -> Self {
        Self {
            prior,
            ..Default::default()
        }
    }
    pub fn gaps(&self) -> bool {
        self.expected
            .iter()
            .any(|(root, n)| *n > 0 && self.complete.get(root) != Some(n))
    }
    pub fn record(&mut self, page: &mut Page, account: Option<&str>) {
        let mut changed = HashSet::new();
        for (id, count) in &page.expected {
            if self.expected.insert(id.clone(), *count) != Some(*count) {
                changed.insert(id.clone());
                if self.prior.remove(id).is_some_and(|n| n != *count) {
                    page.checkpoint.changes.insert(id.clone(), 0);
                }
                if let Some(n) = self.skip.remove(id) {
                    self.complete.remove(id);
                    if n != *count {
                        page.checkpoint.changes.insert(id.clone(), 0);
                    }
                }
            }
        }
        for (id, count) in &page.skipped {
            if self.expected.get(id) == Some(count) && *count > 0 {
                self.skip.insert(id.clone(), *count);
                self.complete.insert(id.clone(), *count);
            }
        }
        for (root, count) in &page.resumed {
            self.reused += count;
            *self.saved.entry(root.clone()).or_default() += count;
            changed.insert(root.clone());
        }
        for c in &page.rows {
            if self.seen.insert(c.id.clone()) && !c.root.is_empty() {
                *self.saved.entry(c.root.clone()).or_default() += 1;
                changed.insert(c.root.clone());
            }
        }
        for root in changed {
            if self.skip.contains_key(&root) {
                continue;
            }
            let n = self.expected.get(&root).copied().unwrap_or_default();
            if n > 0 && self.saved.get(&root) == Some(&n) {
                self.complete.insert(root.clone(), n);
                page.checkpoint.changes.insert(root, n);
            } else if self.complete.remove(&root).is_some() {
                page.checkpoint.changes.insert(root, 0);
            }
        }
        if !page.gate {
            page.checkpoint.account = account.unwrap_or_default().into();
        }
    }

    pub fn metrics(&self, stage: &str) -> crate::store::audit::Metrics {
        let mut stage = stage.to_string();
        if let Some((id, total)) = self
            .expected
            .iter()
            .filter(|(k, n)| **n > 0 && !self.complete.contains_key(*k))
            .max_by_key(|(k, _)| self.saved.get(*k).copied().unwrap_or(0))
        {
            stage.push_str(&format!(
                " · 楼 {id} 已核对 {}/{total}",
                self.saved.get(id).copied().unwrap_or_default()
            ));
        }
        crate::store::audit::Metrics {
            read: self.seen.len(),
            roots: self.expected.len(),
            gaps: self
                .expected
                .iter()
                .filter(|(id, n)| **n > 0 && self.complete.get(*id) != Some(*n))
                .count(),
            reused: self.reused
                + self
                    .skip
                    .iter()
                    .map(|(r, n)| n.saturating_sub(self.saved.get(r).copied().unwrap_or(0)))
                    .sum::<usize>(),
            stage,
            ..Default::default()
        }
    }
    pub fn label(&self, action: &str) -> String {
        let source = if self.network {
            "接口数据"
        } else {
            "页面读取"
        };
        let mut s = format!("{action} · {source} · 已读 {} 条", self.seen.len());
        if !self.skip.is_empty() {
            s.push_str(&format!(" · 续采跳过 {} 楼", self.skip.len()));
        }
        s
    }
    pub fn summary(&self, total: Option<i64>) -> String {
        let n = self.seen.len()
            + self.reused
            + self
                .skip
                .iter()
                .map(|(r, n)| n.saturating_sub(self.saved.get(r).copied().unwrap_or(0)))
                .sum::<usize>();
        let gaps = self
            .expected
            .iter()
            .filter(|(id, n)| **n > 0 && self.complete.get(*id) != Some(*n))
            .count();
        let mut s = format!("已到末尾 · 核对 {n} 条");
        if let Some(m) = total.filter(|m| *m > n as i64) {
            s.push_str(&format!(" · 比站点少 {} 条", m - n as i64));
        }
        if gaps > 0 {
            s.push_str(&format!(" · {gaps} 个讨论的回复数不符"));
        }
        if !self.skip.is_empty() {
            s.push_str(&format!(" · 复用 {} 楼", self.skip.len()));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use serde_json::json;
    const BV: &str = "BV1hD4y1X7Rm";
    fn page(n: usize) -> Page {
        serde_json::from_value(json!({"bv":BV,"gate":false,"title":"测试","expected":{"1":n},"rows":[
            {"id":"1","root":"","parent":"","uid":"1","name":"","likes":0,"time":"","body":"主评论"},
            {"id":"2","root":"1","parent":"1","uid":"2","name":"","likes":0,"time":"","body":"回复"}
        ]})).unwrap()
    }
    #[test]
    fn budget_counts_only_new_ids_and_does_not_finish_a_truncated_thread() {
        let mut p = page(1);
        p.rows.reverse();
        let mut scan = Scan::new(Default::default());
        let mut left = 1;
        scan.admit(&mut p, &mut left);
        assert_eq!(left, 0);
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].id, "1");
        let mut progress = Progress::with_marks(Threads::from([("1".into(), 3)]));
        progress.record(&mut p, Some("1"));
        assert!(progress.gaps());
        assert_eq!(p.checkpoint.changes["1"], 0);
        let mut p = page(1);
        left = 1;
        scan.admit(&mut p, &mut left);
        assert_eq!(p.rows.len(), 2);
        assert_eq!(left, 0);
        progress.record(&mut p, Some("1"));
        assert!(!progress.gaps());
        assert_eq!(p.checkpoint.changes["1"], 1);
    }
    #[test]
    fn page_lookup_is_scoped_and_inflight_ids_are_free() -> anyhow::Result<()> {
        let mut db = Store::open(":memory:")?;
        let mut prior = page(1);
        prior.rows.truncate(1);
        db.save(&prior)?;
        let mut elsewhere = page(1);
        elsewhere.bv = "BV0000000002".into();
        db.save(&elsewhere)?;
        let mut p = page(1);
        let mut scan = Scan::new(Default::default());
        scan.lookup(&db, &p)?;
        let mut left = 2;
        scan.admit(&mut p, &mut left);
        assert_eq!(left, 1);
        scan.lookup(&db, &p)?;
        scan.admit(&mut p, &mut left);
        assert_eq!(left, 1);
        scan.known_run = 20;
        p.rows.clear();
        p.latest = false;
        scan.admit(&mut p, &mut left);
        assert_eq!(scan.known_run, 0);
        Ok(())
    }

    #[test]
    fn incremental_needs_latest_and_twenty_distinct_known_roots() {
        let mut p = page(0);
        p.latest = true;
        p.action = "加载后续评论".into();
        let mut scan = Scan::new((1..=20).map(|i| i.to_string()).collect());
        let mut left = 3;
        p.rows.truncate(1);
        for i in 1..=20 {
            assert!(!scan.caught_up(&p));
            p.rows[0].id = i.to_string();
            scan.admit(&mut p, &mut left);
            scan.admit(&mut p, &mut left);
        }
        assert!(scan.caught_up(&p));
        p.latest = false;
        assert!(!scan.caught_up(&p));
        p.latest = true;
        p.rows[0].id = "21".into();
        scan.admit(&mut p, &mut left);
        assert!(!scan.caught_up(&p));
        assert_eq!(left, 2);
    }
    #[test]
    fn stored_cursor_must_reference_saved_rows_and_full_pass_ignores_previous_marks() {
        let mut db = Store::open(":memory:").unwrap();
        let mut p = page(5);
        p.checkpoint.account = "42".into();
        let account = Some("42");
        let snap = |db: &Store, full| db.snapshot(BV, account, full).unwrap();
        assert!(!snap(&db, false).incremental);
        p.cursors.insert(
            "1".into(),
            crate::store::policy::Cursor {
                number: 3,
                count: 5,
                first: vec!["2".into()],
                last: vec!["4".into()],
            },
        );
        db.save(&p).unwrap();
        assert!(snap(&db, false).cursors.is_empty());
        for id in ["3", "4"] {
            p.rows[1].id = id.into();
            db.save(&p).unwrap();
        }
        assert_eq!(snap(&db, false).cursors["1"].number, 3);
        assert!(
            db.snapshot(BV, Some("43"), false)
                .unwrap()
                .cursors
                .is_empty()
        );
        p.cursors.clear();
        p.checkpoint.changes.insert("1".into(), 3);
        p.checkpoint.finished = true;
        db.save(&p).unwrap();
        let s = snap(&db, false);
        assert!(s.incremental);
        assert_eq!(s.marks["1"], 3);
        assert!(s.cursors.is_empty());
        assert!(snap(&db, true).marks.is_empty());
        p.checkpoint.finished = false;
        p.checkpoint.full = true;
        db.save(&p).unwrap();
        assert_eq!(snap(&db, true).marks["1"], 3);
    }
    #[test]
    fn checkpoint_tracks_distinct_replies_and_survives_restart() {
        let dir = std::env::temp_dir().join(format!(
            "bili-progress-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut db = Store::open(&dir).unwrap();
        let mut run = Progress::default();
        let who = Some("20");
        for _ in 0..2 {
            let mut p = page(2);
            run.record(&mut p, who);
            db.save(&p).unwrap();
        }
        assert!(db.resume(BV, who).unwrap().is_empty());
        assert!(run.summary(Some(3)).contains("少 1 条"));
        let mut p = page(2);
        p.rows[1].id = "3".into();
        run.record(&mut p, who);
        db.save(&p).unwrap();
        drop(db);
        let mut db = Store::open(&dir).unwrap();
        assert!(db.pending_videos(who).unwrap().contains(BV));
        assert_eq!(db.resume(BV, who).unwrap()["1"], 2);
        assert!(db.resume(BV, Some("21")).unwrap().is_empty());
        assert!(db.resume(BV, None).unwrap().is_empty());
        let mut resumed = Progress::default();
        let mut p = page(2);
        p.skipped.insert("1".into(), 2);
        resumed.record(&mut p, who);
        assert_eq!(resumed.summary(Some(3)), "已到末尾 · 核对 3 条 · 复用 1 楼");
        let mut change = page(3);
        resumed.record(&mut change, who);
        db.save(&change).unwrap();
        assert!(db.resume(BV, who).unwrap().is_empty());
        change.checkpoint.finished = true;
        db.save(&change).unwrap();
        assert!(!db.pending_videos(who).unwrap().contains(BV));
        drop(db);
        std::fs::remove_file(dir).unwrap();
    }
}
