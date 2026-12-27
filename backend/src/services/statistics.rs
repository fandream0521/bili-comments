//! One consistent read for charts and rankings, even while collection is writing.
use super::tasks::Task;
use crate::{
    calendar::{Date, period_ending},
    domain::User,
    store::{Store, stats::Stats},
};
use anyhow::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub video: String,
    pub days: u16,
    pub today: Date,
}
pub struct Snapshot {
    pub stats: Stats,
    pub users: Vec<User>,
}
impl Scope {
    fn read(&self, db: &Store) -> Result<Snapshot> {
        db.read_snapshot(|db| {
            let (from, to) = period_ending(self.today, self.days);
            Ok(Snapshot {
                stats: db.stats(&self.video, self.days, self.today)?,
                users: db.users_in(&self.video, &from, &to)?,
            })
        })
    }
    pub fn start(self, db: &Store) -> Task<Snapshot> {
        match db.database_path() {
            Some(path) => Task::run(move || self.read(&Store::reader(&path)?)),
            None => Task::ready(self.read(db)),
        }
    }
}
#[test]
fn file_snapshot_filters_both_charts_and_people() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "bili-stats-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut db = Store::open(&path)?;
    for (bv, day) in [
        ("BV1pjmDznE1N", "2026-12-22"),
        ("BV1tQmXzNE1k", "2026-12-21"),
    ] {
        let page = serde_json::from_value(
            serde_json::json!({"bv":bv,"title":"测试","gate":false,"rows":[{"id":"1","uid":"77","name":"用户","body":"测试","root":"","parent":"","time":format!("{day} 10:03"),"likes":1}]}),
        )?;
        db.save(&page)?;
    }
    let task = Scope {
        video: String::new(),
        today: Date::new(2026, 12, 22).unwrap(),
        days: 1,
    }
    .start(&db);
    let start = std::time::Instant::now();
    let result = loop {
        if let Some(result) = task.poll() {
            break result?;
        }
        anyhow::ensure!(start.elapsed().as_secs() < 5, "统计超时");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(result.stats.counts.posts, 1);
    assert_eq!(result.users[0].total, 1);
    assert_eq!(result.stats.previous.unwrap().2, 1);
    drop(db);
    std::fs::remove_file(path)?;
    Ok(())
}
