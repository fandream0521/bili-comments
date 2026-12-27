use crate::{
    capture::{self, Job, Update},
    search::Hit,
    store::{Changes, Store, Video},
};
use anyhow::Result;
use std::{path::PathBuf, sync::mpsc::TryRecvError};

#[derive(Debug, PartialEq)]
pub enum State {
    Waiting,
    Running,
    Finished,
    Failed,
    Stopped,
}

pub struct Item {
    pub hit: Hit,
    pub state: State,
    pub changes: Changes,
    pub attempt: i64,
    pub metrics: crate::store::audit::Metrics,
    pub started: std::time::Instant,
    latest: bool,
    pub saved: i64,
    pub total: Option<i64>,
    pub note: String,
}

#[derive(Default)]
pub struct Batch {
    pub items: Vec<Item>,
    pub index: usize,
    job: Option<Job>,
    pub library: bool,
    pub single: bool,
    budget: Option<capture::Budget>,
    paused: String,
    scheduled: bool,
}

pub fn library_targets(videos: &[Video], bv: &str) -> Vec<Hit> {
    videos
        .iter()
        .filter(|v| bv.is_empty() || v.bv == bv)
        .map(|v| Hit {
            bv: v.bv.clone(),
            title: if v.title.is_empty() {
                v.bv.clone()
            } else {
                v.title.clone()
            },
            ..Default::default()
        })
        .collect()
}

impl Batch {
    pub fn single_running(&self) -> bool {
        self.single && self.running()
    }
    pub fn active(&self) -> Option<&Item> {
        self.job.as_ref().and_then(|_| self.items.get(self.index))
    }
    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    pub fn start(
        &mut self,
        db: &Store,
        selected: Vec<Hit>,
        profile: PathBuf,
        uid: Option<String>,
        library: bool,
    ) -> Result<()> {
        self.start_with(db, selected, profile, uid, library, false)
    }
    pub fn scheduled(
        &mut self,
        db: &Store,
        profile: PathBuf,
        uid: Option<String>,
        plan: &crate::store::schedule::Schedule,
    ) -> Result<()> {
        anyhow::ensure!(db.schedule(uid.as_deref())? == *plan, "定时设置已变化");
        let selected = db.scheduled_targets(uid.as_deref(), plan)?;
        self.start_with(db, selected, profile, uid, true, true)
    }
    fn start_with(
        &mut self,
        db: &Store,
        selected: Vec<Hit>,
        profile: PathBuf,
        uid: Option<String>,
        library: bool,
        scheduled: bool,
    ) -> Result<()> {
        if selected.is_empty() || self.running() {
            return Ok(());
        }
        anyhow::ensure!(
            db.blocked()?.is_none(),
            "站点暂时限制访问，请稍后检查访问状态"
        );
        let mut policy = db.policy()?;
        if scheduled {
            policy.full = false;
        }
        self.budget = Some(capture::Budget::from(policy));
        db.enqueue(uid.as_deref(), &selected)?;
        self.paused.clear();
        self.library = library;
        self.scheduled = scheduled;
        self.single = false;
        self.prepare(selected);
        self.launch(db, profile, uid)
    }

    fn prepare(&mut self, selected: Vec<Hit>) {
        self.items = selected
            .into_iter()
            .map(|hit| Item {
                hit,
                state: State::Waiting,
                changes: Changes::default(),
                latest: false,
                attempt: 0,
                metrics: Default::default(),
                started: std::time::Instant::now(),
                saved: 0,
                total: None,
                note: "等待同步".into(),
            })
            .collect();
        self.index = 0;
    }

    fn launch(&mut self, db: &Store, profile: PathBuf, uid: Option<String>) -> Result<()> {
        if let Some(item) = self.items.get_mut(self.index) {
            item.started = std::time::Instant::now();
            item.state = State::Running;
            item.note = "正在读取评论…".into();
            let (main, replies) = db.counts(&item.hit.bv)?;
            item.saved = main + replies;
            item.metrics.saved = item.saved;
            item.attempt = db.begin_attempt(uid.as_deref(), &item.hit)?;
            self.job = Some(capture::start_ordered(
                db,
                item.hit.bv.clone(),
                profile,
                uid,
                self.budget.expect("batch budget"),
            )?);
        }
        Ok(())
    }

    fn pause(&mut self, reason: String) {
        self.job = None;
        self.paused = reason;
        for item in &mut self.items[self.index..] {
            item.note = if item.state == State::Running {
                format!("已暂停 · {}", self.paused)
            } else {
                "等待继续".into()
            };
            item.state = State::Stopped;
        }
    }
    fn halt(&mut self, db: &Store, reason: String) -> Result<()> {
        if self.running() {
            let recent = self.job.as_ref().unwrap().trace.recent();
            self.pause(reason);
            self.items[self.index].metrics.recent = recent;
            let item = &mut self.items[self.index];
            item.metrics.elapsed = item.started.elapsed().as_millis() as u64;
            db.snapshot_metrics(item.attempt, &item.metrics)?;
            db.end_attempt(
                item.attempt,
                "已暂停",
                &format!("{} · 新增 {} 条", item.note, item.changes.added()),
            )?;
        }
        Ok(())
    }
    pub fn stop(&mut self, db: &Store) -> Result<()> {
        self.halt(db, "已保存进度".into())
    }

    // Only one WebView reads comments at a time. A failing video doesn't lose the rest.
    pub fn poll(&mut self, db: &mut Store, profile: PathBuf, uid: Option<String>) -> Result<bool> {
        let mut changed = false;
        while let Some(job) = &self.job {
            let msg = match job.rx.try_recv() {
                Ok(msg) => msg,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("采集中断")),
            };
            let item = &mut self.items[self.index];
            item.metrics.recent = job.trace.recent();
            anyhow::ensure!(job.bv == item.hit.bv, "任务视频发生变化");
            match msg {
                Ok(Update::Page(mut page)) => {
                    page.checkpoint.attempt = item.attempt;
                    anyhow::ensure!(page.bv == item.hit.bv, "返回的视频编号与同步任务不一致");
                    let before = item.changes.added();
                    let start = std::time::Instant::now();
                    changed |= db.merge(&page, &mut item.changes)?;
                    let ms = item.started.elapsed().as_millis() as u64;
                    let m = &mut item.metrics;
                    m.write_ms += start.elapsed().as_millis() as u64;
                    if !page.rows.is_empty() {
                        m.first_ms.get_or_insert(ms);
                    }
                    m.elapsed = ms;
                    m.added = item.changes.added();
                    m.updated = item.changes.updated();
                    let metrics = page.checkpoint.metrics.clone();
                    m.startup_ms = metrics.startup_ms;
                    m.verify_ms = metrics.verify_ms;
                    m.page_ms = m.page_ms.or(metrics.page_ms);
                    m.read = metrics.read;
                    m.reused = metrics.reused;
                    m.gaps = metrics.gaps;
                    m.roots = metrics.roots;
                    m.stage = metrics.stage;
                    m.result = metrics.result;
                    let budget = self.budget.as_mut().expect("batch budget");
                    budget.remaining = budget
                        .remaining
                        .saturating_sub(item.changes.added() - before);
                    item.latest |= page.latest;
                    item.saved += (item.changes.added() - before) as i64;
                    item.total = page.total.or(item.total);
                    m.saved = item.saved;
                    m.total = item.total;
                    db.snapshot_metrics(item.attempt, m)?;
                    item.note = if page.gate || page.total == Some(0) && page.rows.is_empty() {
                        page.status().into()
                    } else if page.action.is_empty() {
                        "同步中".into()
                    } else {
                        page.action
                    };
                    if self.library && !page.gate && !page.rows.is_empty() {
                        let mode = if item.latest {
                            "最新优先"
                        } else {
                            "站点默认排序"
                        };
                        item.note = format!("{mode} · {}", item.note);
                    }
                    continue;
                }
                Ok(Update::Done(note)) => {
                    item.state = State::Finished;
                    item.note = if note.contains("访客预览") {
                        "访客预览".into()
                    } else if note.contains("暂停") || note.contains("核对") {
                        note.clone()
                    } else if let Some(total) = item.total.filter(|&n| n > item.saved) {
                        format!("部分收录 · 比站点少 {} 条", total - item.saved)
                    } else if item.total == Some(0) {
                        "暂无评论".into()
                    } else {
                        "本次同步结束".into()
                    };
                    if self.library
                        && !item.latest
                        && item.total != Some(0)
                        && !note.contains("访客预览")
                    {
                        item.note.push_str(" · 站点默认排序");
                    }
                }
                Err(e) => {
                    if e.is::<crate::browser::responses::Restricted>() {
                        db.set_block(Some(&crate::store::policy::Block {
                            bv: item.hit.bv.clone(),
                            reason: e.to_string(),
                        }))?;
                        let _ = db.diagnostic("访问限制", "已暂停队列，等待手动检查");
                        self.halt(db, e.to_string())?;
                        break;
                    }
                    if e.is::<capture::Pause>() {
                        self.halt(db, e.to_string())?;
                        break;
                    }
                    item.state = State::Failed;
                    let category = if e.to_string().contains("登录") {
                        "身份核验"
                    } else if e.to_string().contains("未读到") {
                        "加载超时"
                    } else {
                        "读取异常"
                    };
                    let _ = db.diagnostic("采集失败", category);
                    item.note = format!("失败 · {category} · {e}");
                }
            }
            let finished = item.state == State::Finished;
            if item.attempt != 0 {
                item.metrics.elapsed = item.started.elapsed().as_millis() as u64;
                db.snapshot_metrics(item.attempt, &item.metrics)?;
                let note = format!(
                    "{} · 新增 {} 条 · 更新 {} 条",
                    item.note,
                    item.changes.added(),
                    item.changes.updated()
                );
                db.end_attempt(
                    item.attempt,
                    if finished { "已完成" } else { "失败" },
                    &note,
                )?;
            } else if finished {
                db.dequeue(uid.as_deref(), &item.hit.bv)?;
            }
            self.job = None;
            self.index += 1;
            if self.scheduled && !finished {
                self.pause("定时采集失败，请手动核对".into());
                break;
            }
            if self.index < self.items.len()
                && let Some(reason) = self.budget.unwrap().pause()
            {
                self.pause(reason.into());
                break;
            }
            self.launch(db, profile, uid)?;
            break;
        }
        Ok(changed)
    }
    pub fn summary(&self) -> String {
        let added: usize = self.items.iter().map(|v| v.changes.added()).sum();
        let updated: usize = self.items.iter().map(|v| v.changes.updated()).sum();
        if self.running() {
            let item = &self.items[self.index];
            format!(
                "正在同步 {}/{} · 新增 {added} 条 · 更新 {updated} 条 · {}",
                self.index + 1,
                self.items.len(),
                item.note
            )
        } else {
            let failed = self
                .items
                .iter()
                .filter(|v| v.state == State::Failed)
                .count();
            let state = if self.paused.is_empty() {
                "同步结束".into()
            } else {
                format!("已暂停 · {}", self.paused)
            };
            let mut text = format!(
                "{state} · 已处理 {}/{} · 新增 {added} 条 · 更新 {updated} 条",
                self.index,
                self.items.len()
            );
            if failed > 0 {
                text.push_str(&format!(" · 失败 {failed}"));
            }
            if self.items.len() == 1 && self.paused.is_empty() {
                text.push_str(&format!(" · {}", self.items[0].note));
            } else if self.items.iter().any(|i| i.note.contains("访客预览")) {
                text.push_str(" · 含访客预览");
            }
            text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn audit_batch_metrics_only_count_new_rows_and_survive_completion() {
        let mut db = Store::open(":memory:").unwrap();
        let hit = Hit {
            bv: "BV1pjmDznE1N".into(),
            ..Default::default()
        };
        let mut b = Batch::default();
        b.prepare(vec![hit.clone()]);
        b.budget = Some(capture::Budget::from(db.policy().unwrap()));
        let id = db.begin_attempt(None, &hit).unwrap();
        b.items[0].attempt = id;
        let page = |likes| {
            let mut p:crate::store::Page=serde_json::from_value(serde_json::json!({
                "bv":hit.bv,"title":"视频","gate":false,"total":1,
                "rows":[{"id":"11","uid":"22","name":"作者","likes":likes,"root":"","parent":"","time":"","body":"示例"}]
            })).unwrap();
            p.checkpoint.metrics.read = 1;
            p.checkpoint.metrics.page_ms = Some(75);
            Ok(Update::Page(Box::new(p)))
        };
        let job = Job::mock(
            &hit.bv,
            vec![page(1), page(2), Ok(Update::Done("已完成".into()))],
        );
        job.trace.push(true, 200, 65);
        b.job = Some(job);
        b.poll(&mut db, PathBuf::new(), None).unwrap();
        assert!(!b.running());
        let m = db.latest_metrics(None).unwrap().unwrap();
        assert_eq!((m.saved, m.added, m.updated, m.read), (1, 1, 0, 1));
        assert_eq!(m.page_ms, Some(75));
        assert_eq!(m.recent.len(), 1);
        assert_eq!(db.revisions(&hit.bv, "", id, 0).unwrap().len(), 2);
        assert_eq!(
            db.list_source(&hit.bv, "", "", "", "", "游客")
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn timer_failure_never_launches_another_video() -> Result<()> {
        let mut db = Store::open(":memory:")?;
        let mut batch = Batch {
            scheduled: true,
            ..Default::default()
        };
        let hits = ["BV0000000001", "BV0000000002"].map(|bv| Hit {
            bv: bv.into(),
            ..Default::default()
        });
        db.enqueue(Some("42"), &hits)?;
        batch.prepare(hits.to_vec());
        batch.items[0].attempt = db.begin_attempt(Some("42"), &hits[0])?;
        batch.items[0].state = State::Running;
        batch.job = Some(Job::mock(
            &hits[0].bv,
            vec![Err(anyhow::anyhow!("登录失败"))],
        ));
        batch.poll(&mut db, PathBuf::new(), Some("42".into()))?;
        assert!(!batch.running());
        assert_eq!(batch.items[0].state, State::Failed);
        assert_eq!(batch.items[1].state, State::Stopped);
        assert_eq!(db.queue(Some("42"))?.len(), 2);
        assert_eq!(db.history(Some("42"))?.len(), 1);
        Ok(())
    }
    #[test]
    fn restriction_persists_without_advancing_queue_or_auto_restarting() {
        let path = std::env::temp_dir().join(format!("bili-queue-{}.db", std::process::id()));
        let mut db = Store::open(&path).unwrap();
        let uid = Some("22");
        let hits = ["BV1pjmDznE1N", "BV1tQmXzNE1k"].map(|bv| Hit {
            bv: bv.into(),
            ..Default::default()
        });
        let mut policy = db.policy().unwrap();
        assert_eq!((policy.limit, policy.minutes), (500, 10));
        policy.limit = 0;
        assert!(db.set_policy(policy).is_err());
        policy.limit = 22;
        db.set_policy(policy).unwrap();
        db.enqueue(uid, &hits).unwrap();
        let mut b = Batch::default();
        b.prepare(hits.to_vec());
        b.items[0].state = State::Running;
        b.items[0].attempt = db.begin_attempt(uid, &hits[0]).unwrap();
        b.job = Some(Job::mock(
            &hits[0].bv,
            vec![Err(crate::browser::responses::Restricted(
                "HTTP 412".into(),
            )
            .into())],
        ));
        b.poll(&mut db, PathBuf::new(), Some("22".into())).unwrap();
        assert_eq!(b.index, 0);
        assert!(!b.running());
        assert!(b.items.iter().all(|v| v.state == State::Stopped));
        assert!(!b.summary().contains("失败"));
        drop(db);
        let db = Store::open(&path).unwrap();
        assert_eq!(db.policy().unwrap(), policy);
        assert_eq!(db.blocked().unwrap().unwrap().reason, "HTTP 412");
        assert_eq!(db.history(uid).unwrap()[0].state, "已暂停");
        assert_eq!(db.queue(uid).unwrap().len(), 2);
        assert!(db.queue(None).unwrap().is_empty());
        assert!(
            b.start(&db, hits.to_vec(), Default::default(), None, true)
                .is_err()
        );
        db.set_block(None).unwrap();
        assert!(db.blocked().unwrap().is_none());
        assert!(!b.running());
        db.dequeue(uid, &hits[0].bv).unwrap();
        assert_eq!(db.queue(uid).unwrap()[0].bv, hits[1].bv);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn batch_budget_stops_before_another_video() {
        let mut db = Store::open(":memory:").unwrap();
        let hits = ["BV1pjmDznE1N", "BV1tQmXzNE1k"].map(|bv| Hit {
            bv: bv.into(),
            ..Default::default()
        });
        db.enqueue(None, &hits).unwrap();
        let mut b = Batch::default();
        b.prepare(hits.to_vec());
        let mut budget = capture::Budget::from(db.policy().unwrap());
        budget.until = Instant::now();
        assert!(budget.pause().is_some());
        budget.until += Duration::from_secs(20);
        budget.remaining = 1;
        b.budget = Some(budget);
        let page=serde_json::from_value(serde_json::json!({"bv":hits[0].bv,"title":"测试","gate":false,"rows":[
            {"id":"1","root":"","parent":"","uid":"1","name":"","likes":0,"time":"","body":"测试"}
        ]})).unwrap();
        b.job = Some(Job::mock(
            &hits[0].bv,
            vec![Ok(Update::Page(page)), Ok(Update::Done("完成".into()))],
        ));
        b.poll(&mut db, Default::default(), None).unwrap();
        assert_eq!(b.index, 1);
        assert!(b.summary().contains("条数上限"));
        assert_eq!(db.queue(None).unwrap().len(), 1);
        assert!(!b.running());
    }
    #[test]
    fn library_scope_uses_selected_video_or_entire_library() {
        let videos = ["BV1pjmDznE1N", "BV1tQmXzNE1k"].map(|bv| Video {
            bv: bv.into(),
            title: format!("标题 {bv}"),
            total: None,
            gate: false,
        });
        let all = library_targets(&videos, "");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].bv, videos[0].bv);
        let one = library_targets(&videos, &videos[1].bv);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].title, videos[1].title);
        assert!(library_targets(&videos, "BV1234567890").is_empty());
        assert!(library_targets(&[], "").is_empty());
    }

    #[test]
    #[ignore = "需要连接 B 站，使用临时游客目录和内存数据库"]
    fn refresh_existing_video() {
        let profile = std::env::temp_dir().join(format!("bili-refresh-{}", std::process::id()));
        let mut db = Store::open(":memory:").unwrap();
        let bv = "BV1pjmDznE1N";
        let seed = serde_json::from_value(serde_json::json!({
            "bv":bv,"title":"已保存视频","gate":false,"rows":[
                {"id":"1","uid":"10","name":"甲","body":"保留旧记录","parent":"","root":"","likes":0,"time":""}
            ]
        })).unwrap();
        db.save(&seed).unwrap();
        let mut batch = Batch::default();
        for _ in 0..2 {
            let videos = db.videos().unwrap();
            let before = db.list(bv, "", "").unwrap().len();
            batch
                .start(
                    &db,
                    library_targets(&videos, bv),
                    profile.clone(),
                    None,
                    true,
                )
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(55);
            while batch.running() && Instant::now() < deadline {
                batch.poll(&mut db, profile.clone(), None).unwrap();
                std::thread::sleep(Duration::from_millis(120));
            }
            println!("{}", batch.summary());
            let item = &batch.items[0];
            assert_eq!(item.state, State::Finished);
            assert!(item.saved > 1);
            assert_eq!(before + item.changes.added(), item.saved as usize);
            assert!(db.find(bv, "1").unwrap().is_some());
        }
    }

    #[test]
    #[ignore = "需要连接 B 站，使用临时游客目录和内存数据库"]
    fn search_then_batch_sync() {
        let profile = std::env::temp_dir().join(format!("bili-batch-{}", std::process::id()));
        let search = crate::search::start(profile.clone(), "原神".into(), 1);
        let mut results = search
            .rx
            .recv_timeout(Duration::from_secs(40))
            .unwrap()
            .unwrap()
            .rows;
        results.truncate(2);
        assert_eq!(results.len(), 2);
        let mut db = Store::open(":memory:").unwrap();
        let mut batch = Batch::default();
        batch
            .start(&db, results.clone(), profile.clone(), None, false)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(110);
        while batch.running() && Instant::now() < deadline {
            batch.poll(&mut db, profile.clone(), None).unwrap();
            std::thread::sleep(Duration::from_millis(120));
        }
        for item in &batch.items {
            println!(
                "{} {:?} {} saved={} added={}",
                item.hit.bv,
                item.state,
                item.note,
                item.saved,
                item.changes.added()
            );
        }
        assert_eq!(batch.index, 2);
        assert_eq!(db.videos().unwrap().len(), 2);
        assert!(
            batch
                .items
                .iter()
                .all(|i| i.state == State::Finished && (i.saved > 0 || i.total == Some(0)))
        );
        batch.start(&db, results, profile, None, false).unwrap();
        batch.stop(&db).unwrap();
        assert!(!batch.running());
        assert!(batch.items.iter().all(|i| i.state == State::Stopped));
        assert_eq!(db.videos().unwrap().len(), 2);
    }
}
