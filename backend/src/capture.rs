//! WebView2 runs on a separate STA with an unshown host. The CPUI thread only receives data.
mod progress;
mod response;
use crate::{
    browser::Browser,
    store::{
        Page, Store,
        policy::{Policy, Snapshot},
    },
};
use anyhow::{Result, ensure};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

pub enum Update {
    Page(Box<Page>),
    Done(String),
}
pub struct Job {
    pub(crate) trace: crate::browser::responses::Trace,
    pub bv: String,
    pub rx: Receiver<Result<Update>>,
    stop: Sender<()>,
}
#[cfg(test)]
impl Job {
    pub fn mock(bv: &str, messages: Vec<Result<Update>>) -> Self {
        let (tx, rx) = mpsc::channel();
        for m in messages {
            tx.send(m).unwrap()
        }
        Self {
            rx,
            stop: mpsc::channel().0,
            trace: Default::default(),
            bv: bv.into(),
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}
#[derive(Debug)]
pub struct Pause(pub String);
impl std::fmt::Display for Pause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Pause {}

#[derive(Clone, Copy)]
pub struct Budget {
    pub remaining: usize,
    pub until: Instant,
    pub full: bool,
}
impl Budget {
    pub fn from(policy: Policy) -> Self {
        Self {
            remaining: policy.limit,
            until: Instant::now() + Duration::from_secs(60 * policy.minutes),
            full: policy.full,
        }
    }
    pub fn pause(&self) -> Option<&'static str> {
        if self.remaining == 0 {
            Some("达到本次新增条数上限")
        } else if Instant::now() >= self.until {
            Some("达到本次采集时长上限")
        } else {
            None
        }
    }
}
struct Plan {
    latest: bool,
    check: bool,
    snapshot: Snapshot,
    library: Option<PathBuf>,
    budget: Budget,
}

#[cfg(test)]
pub fn start(bv: String, dir: PathBuf, expected: Option<String>) -> Job {
    spawn(
        bv,
        dir,
        expected,
        Plan {
            latest: false,
            check: false,
            snapshot: Snapshot::default(),
            library: None,
            budget: Budget::from(Policy::default()),
        },
    )
}
pub fn check(bv: String, dir: PathBuf, expected: Option<String>) -> Job {
    spawn(
        bv,
        dir,
        expected,
        Plan {
            latest: false,
            check: true,
            snapshot: Snapshot::default(),
            library: None,
            budget: Budget::from(Policy::default()),
        },
    )
}
pub fn start_ordered(
    db: &Store,
    bv: String,
    dir: PathBuf,
    expected: Option<String>,
    budget: Budget,
) -> Result<Job> {
    ensure!(
        db.blocked()?.is_none(),
        "站点暂时限制访问，请稍后检查访问状态"
    );
    let (snapshot, library) = db.capture_snapshot(&bv, expected.as_deref(), budget.full)?;
    Ok(spawn(
        bv,
        dir,
        expected,
        Plan {
            latest: !budget.full,
            check: false,
            snapshot,
            library,
            budget,
        },
    ))
}
fn spawn(bv: String, dir: PathBuf, expected: Option<String>, plan: Plan) -> Job {
    let (tx, rx) = mpsc::channel();
    let (stop, cancel) = mpsc::channel();
    let target = bv.clone();
    let trace = crate::browser::responses::Trace::default();
    let observer = trace.clone();
    thread::spawn(move || {
        let result = run(bv, dir, &tx, cancel, expected, plan, observer);
        let _ = tx.send(result.map(Update::Done));
    });
    Job {
        rx,
        stop,
        bv: target,
        trace,
    }
}
pub(crate) struct Host(HWND);
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
            CoUninitialize();
        }
    }
}
pub(crate) fn background(dir: &std::path::Path) -> Result<(Host, Browser)> {
    std::fs::create_dir_all(dir)?;
    // No WS_VISIBLE or ShowWindow. A full layout viewport lets the site's lazy list render.
    let host = unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        Host(CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1500,
            1100,
            None,
            None,
            None,
            None,
        )?)
    };
    let web = Browser::new(host.0, dir)?;
    Ok((host, web))
}
fn run(
    bv: String,
    dir: PathBuf,
    tx: &Sender<Result<Update>>,
    cancel: Receiver<()>,
    expected: Option<String>,
    plan: Plan,
    trace: crate::browser::responses::Trace,
) -> Result<String> {
    anyhow::ensure!(crate::store::parse_bv(&bv)? == bv, "视频编号无效");
    let Plan {
        latest,
        check,
        snapshot,
        library,
        mut budget,
    } = plan;
    let Snapshot {
        marks,
        cursors,
        incremental,
        existing,
    } = snapshot;
    let mut resume = serde_json::to_string(&marks)?;
    let mut anchors = serde_json::to_string(&cursors)?;
    drop(cursors);
    let mut scan = progress::Scan::new(existing);
    let reader = library.as_deref().map(Store::reader).transpose()?;
    let started = Instant::now();
    if let Some(reason) = budget.pause() {
        return Err(Pause(reason.into()).into());
    }
    let (_host, web) = background(&dir)?;
    let startup_ms = started.elapsed().as_millis() as u64;
    let verify = Instant::now();
    if let Some(uid) = expected.as_deref() {
        let identity = crate::login::verify(&web, &cancel)?;
        ensure!(
            identity.is_some_and(|who| who.uid == uid),
            "账号登录已失效或不匹配，请在设置中重新登录"
        );
    }
    let verify_ms = expected
        .as_ref()
        .map(|_| verify.elapsed().as_millis() as u64);
    let responses = web.observe_comments(trace, started)?;
    if let Some(reason) = budget.pause() {
        return Err(Pause(reason.into()).into());
    }
    let mut pending = Vec::new();
    let navigation = Instant::now();
    web.navigate(&bv)?;
    let (send, recv) = mpsc::channel();
    let mut last_progress = Instant::now();
    let mut next = Instant::now() + Duration::from_millis(400);
    let mut interval = Duration::from_millis(400);
    let mut waiting = false;
    let mut progress = progress::Progress::with_marks(marks);
    let mut guest_seen = false;
    let mut end_since = None;
    let mut last_metadata = None;
    loop {
        if cancel.try_recv().is_ok() {
            anyhow::bail!("已取消");
        }
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        {
            for result in responses.try_iter() {
                let batch = result?;
                if (check || expected.is_some()) && pending.len() < 12 {
                    pending.push(batch);
                }
            }
        }
        if let Some(reason) = budget.pause() {
            return Err(Pause(reason.into()).into());
        }
        ensure!(
            !check || started.elapsed() < Duration::from_secs(32),
            "未确认评论区可用，请稍后再检查"
        );
        match recv.try_recv() {
            Ok(result) => {
                waiting = false;
                if let Some(page) = result? {
                    let mut page: Page = page;
                    ensure!(page.bv == bv, "视频编号发生变化，采集已暂停");
                    if check {
                        pending.retain(|b| b.latest.is_some());
                        if !page.aid.is_empty()
                            && !page.gate
                            && response::merge(
                                &mut page,
                                std::mem::take(&mut pending),
                                &progress.seen,
                            ) > 0
                        {
                            return Ok("已确认评论区可访问，可手动继续任务".into());
                        }
                        next = Instant::now() + Duration::from_millis(700);
                        continue;
                    }
                    if !page.expected.is_empty() {
                        anchors.clear();
                        anchors.push_str("{}");
                        resume.truncate(1);
                        resume.push('}');
                    }
                    let before = progress.seen.len();
                    progress.network |=
                        response::merge(&mut page, std::mem::take(&mut pending), &progress.seen)
                            > 0;
                    if let Some(db) = &reader {
                        scan.lookup(db, &page)?;
                    }
                    scan.admit(&mut page, &mut budget.remaining);
                    progress.record(&mut page, expected.as_deref());
                    page.checkpoint.full = budget.full;
                    let caught_up = incremental && scan.caught_up(&page) && !progress.gaps();
                    let seen = &progress.seen;
                    if seen.len() > before {
                        last_progress = Instant::now();
                        interval = Duration::from_millis(600);
                    } else if !seen.is_empty() {
                        interval = (interval + Duration::from_millis(350))
                            .min(Duration::from_millis(1500));
                    }
                    next = Instant::now() + interval;
                    let gate = page.gate;
                    let status = page.status().to_owned();
                    let zero = page.total == Some(0) && seen.is_empty();
                    let end = confirmed_end(
                        &mut end_since,
                        page.at_end
                            && !seen.is_empty()
                            && before == seen.len()
                            && page.rows.is_empty(),
                        Instant::now(),
                    );
                    let metadata = (page.title.clone(), page.total, gate, page.latest);
                    page.checkpoint.finished =
                        (end || caught_up) && !progress.gaps() && budget.remaining > 0;
                    let total = page.total;
                    page.checkpoint.metrics = progress.metrics(&page.action);
                    page.checkpoint.metrics.startup_ms = Some(startup_ms);
                    page.checkpoint.metrics.verify_ms = verify_ms;
                    if !page.rows.is_empty() {
                        page.checkpoint.metrics.page_ms =
                            Some(navigation.elapsed().as_millis() as u64);
                    }
                    page.checkpoint.metrics.result = if page.gate {
                        "游客预览"
                    } else if !page.checkpoint.finished {
                        "未完整核对"
                    } else if caught_up {
                        "增量结束"
                    } else {
                        "末尾已核对"
                    }
                    .into();
                    if !page.gate && !seen.is_empty() {
                        page.action = progress.label(&page.action);
                    }
                    if end
                        || caught_up
                        || !page.cursors.is_empty()
                        || !page.checkpoint.changes.is_empty()
                        || !page.rows.is_empty()
                        || ((zero || !seen.is_empty()) && last_metadata.as_ref() != Some(&metadata))
                    {
                        last_metadata = Some(metadata);
                        if tx.send(Ok(Update::Page(Box::new(page)))).is_err() {
                            return Ok("已取消".into());
                        }
                    }
                    if let Some(reason) = budget.pause() {
                        return Err(Pause(reason.into()).into());
                    }
                    if caught_up {
                        return Ok("增量核对结束 · 已连续遇到 20 条已收录主评论".into());
                    }
                    if end {
                        if progress.gaps() {
                            return Err(Pause(progress.summary(total)).into());
                        }
                        return Ok(progress.summary(total));
                    }
                    if gate && guest_seen && !seen.is_empty() && seen.len() == before {
                        return Ok(status);
                    }
                    guest_seen = gate;
                    if zero && last_progress.elapsed() > Duration::from_secs(8) {
                        return Ok(status);
                    }
                }
            }
            Err(TryRecvError::Disconnected) => anyhow::bail!("读取中断"),
            Err(TryRecvError::Empty) => {}
        }
        if !progress.seen.is_empty() && last_progress.elapsed() > Duration::from_secs(12) {
            return Err(Pause("连续 12 秒未读到新评论".into()).into());
        }
        ensure!(
            last_progress.elapsed() < Duration::from_secs(40),
            "暂未读到评论，可能需要登录或验证。已保留本地数据"
        );
        if !waiting && Instant::now() >= next {
            web.read(&bv, latest, &resume, &anchors, check, send.clone())?;
            waiting = true;
            next = Instant::now() + interval;
        }
        thread::sleep(Duration::from_millis(16));
    }
}

// A main list can end while replies are still loading. Require a quiet interval
// at the visible end marker and reset on any new rows or expansion.
fn confirmed_end(since: &mut Option<Instant>, quiet_end: bool, now: Instant) -> bool {
    if !quiet_end {
        *since = None;
        return false;
    }
    now.duration_since(*since.get_or_insert(now)) >= Duration::from_secs(2)
}

#[test]
fn reply_activity_restarts_end_confirmation() {
    let mut since = None;
    let start = Instant::now();
    let mut check =
        |secs, quiet| confirmed_end(&mut since, quiet, start + Duration::from_secs(secs));
    assert!(!check(0, true));
    assert!(!check(1, false));
    assert!(!check(3, true));
    assert!(check(5, true));
    assert!(!check(20, false));
}
