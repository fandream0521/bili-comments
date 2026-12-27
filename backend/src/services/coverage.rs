//! Local evidence for a follow-up sync. Never starts a network task.
use crate::{
    search::Hit,
    store::{Store, audit::Quality},
};
use anyhow::{Result, ensure};
use std::collections::HashSet;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Filter {
    #[default]
    All,
    Short,
    Replies,
    Available,
}
impl Filter {
    pub fn matches(self, row: &Quality) -> bool {
        match self {
            Self::All => true,
            Self::Short => row.total.is_some_and(|n| n > row.saved),
            Self::Replies => row.pending_threads > 0,
            Self::Available => eligible(row),
        }
    }
}

pub fn eligible(row: &Quality) -> bool {
    !row.queued
        && !row.needs_login
        && !row.restricted
        && (Filter::Short.matches(row) || Filter::Replies.matches(row))
}

/// Recheck against the current account and filter in the same transaction as
/// the inserts. Stale selections require a refresh, never a silent partial write.
pub fn enqueue(
    db: &Store,
    account: Option<&str>,
    filter: Filter,
    selected: &HashSet<String>,
) -> Result<Vec<Hit>> {
    ensure!(!selected.is_empty(), "请先选择需要补采的视频");
    db.in_queue_transaction(|| {
        ensure!(db.blocked()?.is_none(), "访问暂停期间不能加入补采队列");
        let targets: Vec<_> = db
            .quality(account)?
            .into_iter()
            .filter(|q| selected.contains(&q.bv) && filter.matches(q) && eligible(q))
            .map(|q| Hit {
                bv: q.bv,
                title: q.title,
                ..Default::default()
            })
            .collect();
        ensure!(
            targets.len() == selected.len(),
            "所选视频的状态已变化，未加入队列，请重新选择"
        );
        db.insert_queue(account, &targets)?;
        Ok(targets)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Page, audit::Metrics, policy::Block};
    fn sample(db: &mut Store, bv: &str, total: Option<i64>, gate: bool) -> Result<()> {
        let p: Page = serde_json::from_value(
            serde_json::json!({"bv":bv,"title":"测试","total":total,"gate":gate,"rows":[]}),
        )?;
        db.merge(&p, &mut Default::default())?;
        Ok(())
    }

    #[test]
    fn known_shortfall_and_unverified_threads_are_independent() -> Result<()> {
        let mut db = Store::open(":memory:")?;
        let (a, b, c, d) = (
            "BV0000000001",
            "BV0000000002",
            "BV0000000003",
            "BV0000000004",
        );
        sample(&mut db, a, Some(12), false)?;
        sample(&mut db, b, None, false)?;
        sample(&mut db, c, Some(1), true)?;
        sample(&mut db, d, Some(0), false)?;
        let user = Some("42");
        let id = db.begin_attempt(
            user,
            &Hit {
                bv: b.into(),
                ..Default::default()
            },
        )?;
        db.snapshot_metrics(
            id,
            &Metrics {
                gaps: 3,
                ..Default::default()
            },
        )?;
        let rows = db.quality(user)?;
        let count = |f: Filter| rows.iter().filter(|r| f.matches(r)).count();
        assert_eq!(
            (
                count(Filter::Short),
                count(Filter::Replies),
                count(Filter::Available)
            ),
            (2, 1, 3)
        );
        assert_eq!(db.quality(None)?.iter().filter(|r| eligible(r)).count(), 1);
        let ids = HashSet::from([a.to_owned(), b.to_owned()]);
        assert!(enqueue(&db, user, Filter::Short, &ids).is_err());
        assert!(db.queue(user)?.is_empty());
        assert_eq!(enqueue(&db, user, Filter::Available, &ids)?.len(), 2);
        assert!(enqueue(&db, user, Filter::All, &ids).is_err());
        assert_eq!(db.queue(user)?.len(), 2);
        assert!(db.queue(None)?.is_empty());
        assert!(db.queue(Some("43"))?.is_empty());
        Ok(())
    }

    #[test]
    fn stale_selection_login_and_restrictions_cannot_start_work() -> Result<()> {
        let mut db = Store::open(":memory:")?;
        let (a, b) = ("BV0000000001", "BV0000000002");
        for bv in [a, b] {
            sample(&mut db, bv, Some(10), false)?;
        }
        let ids = HashSet::from([a.to_owned(), b.to_owned()]);
        let user = Some("42");
        db.set_block(Some(&Block {
            bv: a.into(),
            reason: "测试暂停".into(),
        }))?;
        assert!(enqueue(&db, user, Filter::All, &ids).is_err());
        db.set_block(None)?;
        sample(&mut db, a, Some(0), false)?;
        assert!(enqueue(&db, user, Filter::All, &ids).is_err());
        assert!(db.queue(user)?.is_empty());
        let id = db.begin_attempt(
            user,
            &Hit {
                bv: b.into(),
                ..Default::default()
            },
        )?;
        db.end_attempt(id, "失败", "登录已失效")?;
        assert!(!db.quality(user)?.iter().any(eligible));
        assert!(db.quality(Some("43"))?.iter().any(eligible));
        assert!(db.queue(user)?.is_empty());
        Ok(())
    }
}
