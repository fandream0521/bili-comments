//! Aggregate local attempts per account. Active attempts have a provisional paused state.
use super::*;
use crate::{
    calendar::{period_ending, today},
    services::tasks::Task,
};

#[derive(Default, Debug)]
pub struct Speed {
    pub read: u64,
    pub added: u64,
    pub elapsed: u64,
    pub samples: usize,
}
impl Speed {
    fn add(&mut self, m: &audit::Metrics) {
        self.read += m.read as u64;
        self.added += m.added as u64;
        self.elapsed += m.elapsed;
        self.samples += 1;
    }
    pub fn rate(&self) -> f64 {
        self.read as f64 * 1000. / self.elapsed.max(1) as f64
    }
}
#[derive(Default)]
pub struct Report {
    pub completed: usize,
    pub failed: usize,
    pub paused: usize,
    pub failures: [usize; 4],
    pub speed: Speed,
    pub daily: std::collections::BTreeMap<String, Speed>,
}
impl Store {
    pub fn throughput(&self, uid: Option<String>, days: u16, active: i64) -> Task<Report> {
        let (from, to) = period_ending(today(), days);
        let read = move |db: &Store| db.measure(uid.as_deref(), &from, &to, active);
        match self.database_path() {
            Some(path) => Task::run(move || read(&Store::reader(&path)?)),
            None => Task::ready(read(self)),
        }
    }
    fn measure(&self, uid: Option<&str>, from: &str, to: &str, active: i64) -> Result<Report> {
        let mut report = Report::default();
        let mut stmt=self.0.prepare("SELECT substr(h.stamp,1,10),h.state,h.note,s.data FROM task_history h
            LEFT JOIN snapshots s ON h.id=s.attempt WHERE h.account=?1 AND h.stamp>=?2 AND h.stamp<?3 AND h.id<>?4")?;
        let mut rows = stmt.query(params![uid.unwrap_or_default(), from, to, active])?;
        while let Some(r) = rows.next()? {
            match r.get_ref(1)?.as_str()? {
                "已完成" => report.completed += 1,
                "失败" => {
                    report.failed += 1;
                    let note = r.get_ref(2)?.as_str()?;
                    let i = ["身份核验", "加载超时", "读取异常"]
                        .iter()
                        .position(|s| note.contains(s))
                        .unwrap_or(3);
                    report.failures[i] += 1;
                }
                "已暂停" => report.paused += 1,
                _ => continue,
            }
            if let Some(raw) = r.get::<_, Option<String>>(3)?
                && let Ok(m) = serde_json::from_str::<audit::Metrics>(&raw)
                && m.elapsed > 0
            {
                report.speed.add(&m);
                report.daily.entry(r.get(0)?).or_default().add(&m);
            }
        }
        Ok(report)
    }
}
#[test]
fn only_count_eligible_attempts() -> Result<()> {
    let db = Store::open(":memory:")?;
    let hit = crate::search::Hit::default();
    for (uid, state, note) in [
        (None, "已完成", ""),
        (None, "失败", "失败 · 加载超时"),
        (None, "已暂停", ""),
        (Some("1"), "失败", "身份核验"),
    ] {
        let id = db.begin_attempt(uid, &hit)?;
        if state != "已暂停" {
            db.snapshot_metrics(
                id,
                &audit::Metrics {
                    elapsed: if state == "失败" { 3000 } else { 1000 },
                    read: 50,
                    added: 1,
                    ..Default::default()
                },
            )?;
        }
        db.end_attempt(id, state, note)?;
    }
    let old = db.begin_attempt(None, &hit)?;
    db.0.execute(
        "UPDATE task_history SET stamp='2000-01-01' WHERE id=?",
        [old],
    )?;
    let active = db.begin_attempt(None, &hit)?;
    let r = db.throughput(None, 7, active).poll().unwrap()?;
    assert_eq!((r.completed, r.failed, r.paused), (1, 1, 1));
    assert_eq!(r.failures, [0, 1, 0, 0]);
    assert_eq!(
        (r.speed.samples, r.speed.added, r.speed.rate()),
        (2, 2, 25.)
    );
    assert_eq!(r.daily.len(), 1);
    Ok(())
}
