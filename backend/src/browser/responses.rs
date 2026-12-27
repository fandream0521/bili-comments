//! Read only responses to comment requests made by the video page.
//! No request headers, session data, or full URLs are retained.
use super::*;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::core::PWSTR;

pub(crate) struct ReplyBatch {
    pub latest: Option<bool>,
    pub rows: Vec<serde_json::Value>,
}

pub(crate) type Responses = Receiver<Result<ReplyBatch>>;

#[derive(Debug)]
pub(crate) struct Restricted(pub String);
impl std::fmt::Display for Restricted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Restricted {}

#[derive(Clone, Default)]
pub(crate) struct Trace(std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>);
impl Trace {
    pub fn recent(&self) -> Vec<String> {
        self.0
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }
    pub fn push(&self, main: bool, status: i32, elapsed: u128) {
        if let Ok(mut q) = self.0.lock() {
            if q.len() >= 20 {
                q.pop_front();
            }
            q.push_back(format!(
                "+{elapsed} ms   ·   {}   ·   HTTP {status}",
                if main { "主评论" } else { "楼中楼" }
            ));
        }
    }
}
impl Browser {
    pub(crate) fn observe_comments(
        &self,
        trace: Trace,
        started: std::time::Instant,
    ) -> Result<Responses> {
        let web = self.web.cast::<ICoreWebView2_2>()?;
        // A burst of replies must not displace a restriction signal.
        let (tx, rx) = channel();
        let handler = WebResourceResponseReceivedEventHandler::create(Box::new(move |_, event| {
            if let Some(e) = event {
                read_response(&e, &tx, &trace, started)?;
            }
            Ok(())
        }));
        let mut token = 0;
        unsafe {
            web.add_WebResourceResponseReceived(&handler, &mut token)?;
        }
        Ok(rx)
    }
}

fn read_response(
    e: &ICoreWebView2WebResourceResponseReceivedEventArgs,
    tx: &Sender<Result<ReplyBatch>>,
    trace: &Trace,
    started: std::time::Instant,
) -> windows::core::Result<()> {
    unsafe {
        let request = e.Request()?;
        let mut uri = PWSTR::null();
        request.Uri(&mut uri)?;
        let url = take_pwstr(uri);
        let Some((path, query)) = url.split_once('?') else {
            return Ok(());
        };
        let latest = match path {
            "https://api.bilibili.com/x/v2/reply/wbi/main" => {
                Some(query.split('&').any(|p| p == "mode=2"))
            }
            "https://api.bilibili.com/x/v2/reply/reply" => None,
            _ => return Ok(()),
        };
        let response = e.Response()?;
        let mut status = 0;
        response.StatusCode(&mut status)?;
        trace.push(latest.is_some(), status, started.elapsed().as_millis());
        if matches!(status, 401 | 403 | 412 | 429) {
            let _ = tx.send(Err(Restricted(format!(
                "B 站限制了评论读取（HTTP {status}），已暂停，请稍后续采"
            ))
            .into()));
            return Ok(());
        }
        if status != 200 {
            return Ok(());
        }
        let tx = tx.clone();
        let handler = WebResourceResponseViewGetContentCompletedHandler::create(Box::new(
            move |hr, stream| {
                if hr.is_err() {
                    return Ok(());
                }
                let Some(stream) = stream else { return Ok(()) };
                let mut bytes = Vec::new();
                let mut chunk = [0u8; 16384];
                loop {
                    let mut n = 0;
                    if stream
                        .Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut n))
                        .is_err()
                    {
                        return Ok(());
                    }
                    if n == 0 {
                        break;
                    }
                    if bytes.len() + n as usize > 4 * 1024 * 1024 {
                        return Ok(());
                    }
                    bytes.extend_from_slice(&chunk[..n as usize]);
                }
                if let Some(batch) = decode(&bytes, latest) {
                    let _ = tx.send(batch);
                }
                Ok(())
            },
        ));
        // Response bodies are optional on older runtimes. DOM extraction still works.
        let _ = response.GetContent(&handler);
        Ok(())
    }
}

fn decode(bytes: &[u8], latest: Option<bool>) -> Option<Result<ReplyBatch>> {
    let mut body: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    match body["code"].as_i64()? {
        0 => {}
        -101 | -352 | -412 | -509 => {
            return Some(Err(Restricted(
                "评论读取受限，请检查登录状态后再续采".into(),
            )
            .into()));
        }
        _ => return None,
    }
    let data = body.get_mut("data")?;
    let mut rows = Vec::new();
    for key in ["replies", "top_replies"] {
        if let Some(a) = data.get_mut(key).and_then(|v| v.as_array_mut()) {
            rows.append(a);
        }
    }
    for path in ["/upper/top", "/top/upper", "/top/admin"] {
        if let Some(v) = data.pointer_mut(path).filter(|v| v.is_object()) {
            rows.push(v.take());
        }
    }
    Some(Ok(ReplyBatch { latest, rows }))
}

#[test]
fn rejects_denials_and_keeps_top() {
    assert!(decode(b"not JSON", None).is_none());
    assert!(decode(br#"{"code":-412}"#, None).unwrap().is_err());
    let batch = decode(
        br#"{"code":0,"data":{"replies":[{}],"upper":{"top":{}}}}"#,
        Some(true),
    )
    .unwrap()
    .unwrap();
    assert_eq!(batch.rows.len(), 2);
}
