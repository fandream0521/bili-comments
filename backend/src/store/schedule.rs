use super::*;
use crate::search::Hit;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Schedule {
    pub enabled: bool,
    pub minutes: u64,
    pub videos: Vec<String>,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            minutes: 60,
            videos: vec![],
        }
    }
}
impl Schedule {
    fn validate(&self) -> Result<()> {
        ensure!(
            (15..=10080).contains(&self.minutes),
            "间隔请输入 15 到 10080 分钟"
        );
        ensure!(!self.enabled || !self.videos.is_empty(), "请先添加视频");
        Ok(())
    }
}
fn key(uid: Option<&str>) -> String {
    format!("video_schedule_v1/{}", uid.unwrap_or("guest"))
}
impl Store {
    pub fn schedule(&self, uid: Option<&str>) -> Result<Schedule> {
        let plan: Schedule = self.pref(&key(uid))?;
        plan.validate()?;
        Ok(plan)
    }
    pub fn set_schedule(&self, uid: Option<&str>, plan: &Schedule) -> Result<()> {
        plan.validate()?;
        if plan.enabled {
            self.scheduled_targets(uid, plan)?;
        }
        self.put(&key(uid), plan)
    }
    pub(crate) fn scheduled_targets(&self, uid: Option<&str>, plan: &Schedule) -> Result<Vec<Hit>> {
        plan.validate()?;
        ensure!(plan.enabled, "定时同步尚未启用");
        ensure!(self.blocked()?.is_none(), "访问受限，请手动检查");
        let mut hits = vec![];
        let mut stmt = self.0.prepare(
            "SELECT title,EXISTS(SELECT 1 FROM sync_queue WHERE account=?1 AND bv=?2),
            EXISTS(SELECT 1 FROM sync_progress WHERE account=?1 AND bv=?2 AND root='' AND qty=1)
            FROM videos WHERE bv=?2",
        )?;
        for bv in &plan.videos {
            use rusqlite::OptionalExtension;
            let (title, queued, full): (String, bool, bool) = stmt
                .query_row([uid.unwrap_or_default(), bv], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?
                .ok_or_else(|| anyhow::anyhow!("{bv} 已不在视频库，请移除"))?;
            ensure!(!queued && !full, "{bv} 有待处理的任务，请先手动处理");
            hits.push(Hit {
                bv: bv.clone(),
                title,
                ..Default::default()
            });
        }
        Ok(hits)
    }
}

#[derive(Default)]
pub struct Timer {
    pub plan: Schedule,
    owner: Option<String>,
    next: Option<Instant>,
}
impl Timer {
    pub fn new(plan: Schedule, uid: Option<&str>, now: Instant) -> Self {
        let next = plan
            .enabled
            .then(|| now + Duration::from_secs(plan.minutes * 60));
        Self {
            plan,
            owner: uid.map(str::to_owned),
            next,
        }
    }
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.next.map(|t| t.saturating_duration_since(now))
    }
    pub fn due(&mut self, uid: Option<&str>, now: Instant, busy: bool) -> bool {
        if self.owner.as_deref() != uid || !self.plan.enabled || self.next.is_none_or(|t| now < t) {
            return false;
        }
        self.next = Some(now + Duration::from_secs(self.plan.minutes * 60));
        !busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_skips_busy_and_missed_ticks_and_gates_queue() -> Result<()> {
        let db = Store::open(":memory:")?;
        let uid = Some("42");
        let bv = "BV0000000001";
        db.0.execute("INSERT INTO videos VALUES(?1,'测试',0,0)", [bv])?;
        assert!(!db.schedule(uid)?.enabled);
        let mut p = Schedule {
            enabled: true,
            minutes: 15,
            videos: vec![],
        };
        assert!(db.set_schedule(uid, &p).is_err());
        p.videos.push(bv.into());
        db.set_schedule(uid, &p)?;
        assert!(!db.schedule(None)?.enabled);
        assert!(!db.schedule(Some("7"))?.enabled);
        let now = Instant::now();
        let mut t = Timer::new(db.schedule(uid)?, uid, now);
        let later = now + Duration::from_secs(900);
        assert!(!t.due(uid, now, false));
        assert!(!t.due(None, later, false));
        assert!(!t.due(uid, later, true));
        assert!(!t.due(uid, later, false));
        let next = now + Duration::from_secs(9000);
        assert!(t.due(uid, next, false));
        assert!(!t.due(uid, next, false));
        let hits = db.scheduled_targets(uid, &p)?;
        db.enqueue(uid, &hits)?;
        assert!(db.scheduled_targets(uid, &p).is_err());
        db.dequeue(uid, bv)?;
        db.set_block(Some(&policy::Block {
            bv: bv.into(),
            reason: "测试".into(),
        }))?;
        assert!(db.scheduled_targets(uid, &p).is_err());
        db.set_block(None)?;
        db.snapshot(bv, uid, true)?;
        assert!(db.scheduled_targets(uid, &p).is_err());
        db.0.execute("DELETE FROM videos", [])?;
        assert!(db.scheduled_targets(uid, &p).is_err());
        p.enabled = false;
        db.set_schedule(uid, &p)?;
        assert!(!db.schedule(uid)?.enabled);
        Ok(())
    }
}
