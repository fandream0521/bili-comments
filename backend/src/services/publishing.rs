//! Manual replies. A read-only check cannot publish. Confirmation consumes that check.
use crate::{
    accounts::Accounts,
    capture, login,
    reply::send::{Delivery, Proof},
    store::{Store, policy::Block},
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::core::HSTRING;

#[derive(serde::Deserialize, Debug)]
struct Response {
    state: String,
    code: Option<i64>,
    receipt: Option<String>,
    #[serde(default)]
    listed: bool,
    hint: Option<String>,
}

impl Response {
    fn message(&self) -> String {
        let text = match self.state.as_str() {
            "identity" => "当前软件账号无法验证，请检查登录状态和 WebView2 版本。未发送",
            "unavailable" => "无法核对视频或目标原文，可能已变化或不在可核验范围。未发送",
            "duplicate" => "已找到当前账号的直接回复，请先核对原讨论。未发送",
            "restricted" => "站点要求验证或限制了访问，已暂停。请先检查访问状态",
            "rejected" => "站点拒绝了回复，草稿已保留",
            _ => "结果不明，已锁定目标。请核对原讨论，勿重复发送",
        };
        let base = self
            .code
            .map_or_else(|| text.to_string(), |code| format!("{text}（{code}）"));
        match self.hint.as_deref().filter(|h| !h.is_empty() && *h != "0") {
            Some(h) => format!("{base} · 站点提示「{h}」"),
            None => base,
        }
    }
    fn delivery(&self) -> Delivery {
        match self.state.as_str() {
            "accepted"
                if self
                    .receipt
                    .as_ref()
                    .is_some_and(|id| id.parse::<u64>().is_ok_and(|n| n > 0)) =>
            {
                Delivery::Sent(self.receipt.clone().unwrap())
            }
            "restricted" => Delivery::Restricted,
            "identity" | "unavailable" | "duplicate" | "rejected" => Delivery::Rejected,
            _ => Delivery::Unknown,
        }
    }
}

fn request(
    profile: PathBuf,
    target: serde_json::Value,
    publish: bool,
    cancel: mpsc::Receiver<()>,
) -> Result<Response> {
    let (_host, web) = capture::background(&profile)?;
    let who = login::verify(&web, &cancel)?.context("请在软件中重新登录")?;
    ensure!(target["owner"] == who.uid, "当前账号与草稿身份不一致");
    let action = if publish {
        include_str!("../reply/submit.js")
    } else {
        "null"
    };
    // Substitute data last: user text can contain literal template markers.
    let script = include_str!("../reply/inspect.js")
        .replace("/*submit*/null", action)
        .replace("/*target*/null", &target.to_string());
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let mut next = start;
    let mut waiting = false;
    let mut first = true;
    loop {
        login::pump();
        ensure!(
            publish || matches!(cancel.try_recv(), Err(mpsc::TryRecvError::Empty)),
            "已取消检查"
        );
        ensure!(start.elapsed() < Duration::from_secs(55), "接口响应超时");
        if let Ok(value) = rx.try_recv() {
            waiting = false;
            if let Some(result) = value? {
                return Ok(result);
            }
        }
        if !waiting && Instant::now() >= next {
            let js = if first {
                first = false;
                script.as_str()
            } else {
                "location.href==='https://api.bilibili.com/x/web-interface/nav' ? window.__replyResult || null : null"
            };
            web.extract::<Response>(HSTRING::from(js), tx.clone())?;
            waiting = true;
            next = Instant::now() + Duration::from_millis(140);
        }
    }
}

pub struct Check {
    proof: Proof,
    profile: PathBuf,
    target: serde_json::Value,
    result: mpsc::Receiver<Result<Response>>,
    cancel: mpsc::Sender<()>,
    ready: Option<Instant>,
}
fn validate(db: &Store, accounts: &Accounts, p: &Proof) -> Result<()> {
    let who = &accounts.current().context("请在软件中登录")?.identity;
    ensure!(
        who.uid == p.owner && !db.replies_paused()? && db.blocked()?.is_none(),
        "身份已变化或访问已暂停"
    );
    ensure!(
        db.check_draft(&p.owner, &p.bv, &p.id)? == *p,
        "草稿、上文或引用已变更"
    );
    Ok(())
}
impl Drop for Check {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
    }
}
impl Check {
    pub fn start(db: &Store, accounts: &Accounts, proof: Proof) -> Result<Self> {
        validate(db, accounts, &proof)?;
        let row = db.find(&proof.bv, &proof.id)?.context("原评论已移除")?.item;
        let root = db.find(&proof.bv, &proof.root)?.context("缺少主评论")?.item;
        ensure!(
            root.root.is_empty()
                && root.parent.is_empty()
                && (row.id == root.id || (row.root == root.id && !row.parent.is_empty())),
            "楼层关系不完整"
        );
        let target = json!({"owner":proof.owner,"bv":proof.bv,"root":proof.root,
            "rootText":root.body,"rootAuthor":root.uid,"parent":row.parent,
            "id":proof.id,"author":proof.author,"text":row.body});
        let profile = accounts.profile();
        let (cancel, stop) = mpsc::channel();
        let (tx, result) = mpsc::channel();
        let (dir, data) = (profile.clone(), target.clone());
        std::thread::spawn(move || {
            let _ = tx.send(request(dir, data, false, stop));
        });
        Ok(Self {
            proof,
            profile,
            target,
            result,
            cancel,
            ready: None,
        })
    }
    pub fn poll(&mut self, db: &Store) -> Result<bool> {
        if let Some(time) = self.ready {
            ensure!(
                time.elapsed() < Duration::from_secs(120),
                "核对已过期，请重新检查"
            );
            return Ok(true);
        }
        let response = match self.result.try_recv() {
            Ok(v) => v?,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(_) => anyhow::bail!("检查已中断，未发送"),
        };
        if response.state == "restricted" {
            db.set_block(Some(&Block {
                bv: self.proof.bv.clone(),
                reason: response.message(),
            }))?;
        }
        ensure!(response.state == "ready", "{}", response.message());
        self.ready = Some(Instant::now());
        Ok(true)
    }
    pub fn proof(&self) -> &Proof {
        &self.proof
    }
    pub fn confirm(mut self, db: &Store, accounts: &Accounts) -> Result<Submission> {
        ensure!(
            self.ready
                .is_some_and(|t| t.elapsed() < Duration::from_secs(120)),
            "请先重新核对目标"
        );
        validate(db, accounts, &self.proof)?;
        ensure!(accounts.profile() == self.profile, "账号已切换");
        let p = &self.proof;
        let seq = db.claim(p, time::OffsetDateTime::now_utc().unix_timestamp(), |_| {
            Ok(())
        })?;
        self.target["body"] = p.body.clone().into();
        let data = self.target.take();
        let profile = self.profile.clone();
        let (tx, result) = mpsc::channel();
        std::thread::spawn(move || {
            let (_keep, stop) = mpsc::channel();
            let _ = tx.send(request(profile, data, true, stop));
        });
        Ok(Submission { seq, result })
    }
}

pub struct Submission {
    seq: i64,
    result: mpsc::Receiver<Result<Response>>,
}
impl Submission {
    pub fn poll(&self, db: &Store) -> Option<Result<String>> {
        let response = match self.result.try_recv() {
            Ok(Ok(r)) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            _ => Response {
                state: "unknown".into(),
                code: None,
                receipt: None,
                listed: false,
                hint: None,
            },
        };
        let outcome = response.delivery();
        let saved = db.finish_attempt(self.seq, &outcome);
        Some(match outcome {
            Delivery::Sent(id) => Ok(format!(
                "站点已接收 · 回复 ID {id} · {} · 公开可见性以站点为准{}",
                if response.listed {
                    "已在当前账号的原楼核对"
                } else {
                    "暂未在列表核实"
                },
                if saved.is_ok() {
                    ""
                } else {
                    "。本机记录失败，请勿重复发送"
                }
            )),
            _ if saved.is_err() => Err(anyhow::anyhow!(
                "本机记录失败，请先核对原讨论，切勿重复发送"
            )),
            _ => Err(anyhow::anyhow!(response.message())),
        })
    }
}

#[test]
fn rejection_keeps_site_reason_but_is_not_a_receipt() {
    let response: Response =
        serde_json::from_value(json!({"state":"rejected","code":12074,"hint":"模拟拒绝原因"}))
            .unwrap();
    assert!(response.message().contains("12074"));
    assert!(response.message().contains("模拟拒绝原因"));
    assert!(matches!(response.delivery(), Delivery::Rejected));
    let incomplete: Response = serde_json::from_value(json!({"state":"accepted"})).unwrap();
    assert!(matches!(incomplete.delivery(), Delivery::Unknown));
}
