use anyhow::{Result, ensure};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use windows::core::HSTRING;

#[derive(Clone, Debug, Deserialize, Default)]
pub struct Hit {
    pub bv: String,
    pub title: String,
    pub owner: String,
    pub date: String,
    pub duration: String,
}
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Results {
    pub rows: Vec<Hit>,
    pub more: bool,
    error: String,
}
pub struct Search {
    pub rx: Receiver<Result<Results>>,
    cancel: mpsc::Sender<()>,
}
impl Drop for Search {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
    }
}
fn url(term: &str, page: usize) -> String {
    format!(
        "https://search.bilibili.com/video?keyword={}&page={page}",
        utf8_percent_encode(term.trim(), NON_ALPHANUMERIC)
    )
}
pub fn start(dir: PathBuf, term: String, page: usize) -> Search {
    let (send, rx) = mpsc::channel();
    let (cancel, stop) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(run(dir, term, page, stop));
    });
    Search { rx, cancel }
}
fn run(dir: PathBuf, term: String, page: usize, stop: Receiver<()>) -> Result<Results> {
    ensure!(!term.trim().is_empty(), "请输入关键词");
    let (_host, web) = crate::capture::background(&dir)?;
    web.navigate_to(&url(&term, page))?;
    let (tx, rx) = mpsc::channel();
    let script = HSTRING::from(include_str!("search.js"));
    let start = Instant::now();
    let mut next = start + Duration::from_millis(850);
    let mut pending = false;
    let mut last = None;
    loop {
        crate::login::pump();
        ensure!(stop.try_recv().is_err(), "已取消搜索");
        ensure!(
            start.elapsed() < Duration::from_secs(25),
            "B 站搜索未返回结果，请检查网络或稍后重试"
        );
        if let Ok(result) = rx.try_recv() {
            pending = false;
            let result: Option<Results> = result?;
            if let Some(mut r) = result {
                ensure!(r.error.is_empty(), "{}", r.error);
                r.rows.retain(|v| crate::store::parse_bv(&v.bv).is_ok());
                if last == Some(r.rows.len()) {
                    return Ok(r);
                }
                last = Some(r.rows.len());
            }
        }
        if !pending && Instant::now() >= next {
            web.extract(script.clone(), tx.clone())?;
            next = Instant::now() + Duration::from_millis(450);
            pending = true;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encoded_query() {
        assert!(
            url(" 中文 &+?# ", 2).ends_with("keyword=%E4%B8%AD%E6%96%87%20%26%2B%3F%23&page=2")
        );
    }
    #[test]
    #[ignore = "需要访问 B 站视频搜索"]
    fn video_search() {
        let dir = std::env::temp_dir().join(format!("bili-search-{}", std::process::id()));
        let mut first = String::new();
        for page in [1, 2] {
            let search = start(dir.clone(), "原神".into(), page);
            let result = search
                .rx
                .recv_timeout(Duration::from_secs(40))
                .unwrap()
                .unwrap();
            println!(
                "page {page} len={} more={} first={:?}",
                result.rows.len(),
                result.more,
                result.rows.first()
            );
            assert!(!result.rows.is_empty());
            assert_ne!(first, result.rows[0].bv);
            first = result.rows[0].bv.clone();
        }
    }
}
