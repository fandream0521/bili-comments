#[test]
fn v2_send_rehearsal() -> anyhow::Result<()> {
    for (case, calls, blocked) in [
        (0, 1, true),
        (1, 1, true),
        (2, 1, false),
        (3, 1, false),
        (4, 0, false),
        (5, 0, false),
        (6, 0, false),
        (7, 1, true),
        (8, 0, false),
        (9, 0, false),
        (10, 0, false),
        (11, 1, true),
    ] {
        let result = rehearse(case)?;
        assert_eq!(result.paused, case == 2);
        assert_eq!(
            (result.calls, result.blocked),
            (calls, blocked),
            "case {case}"
        );
    }
    Ok(())
}

use super::{
    Capabilities,
    events::{Event, Source},
    schedule::{self, Rules},
};
use crate::{
    knowledge::{Document, Hit, Policy},
    store::Store,
};
use anyhow::{Result, ensure};
use std::cell::Cell;

#[derive(PartialEq, Clone, Debug)]
pub struct Proof {
    pub owner: String,
    pub bv: String,
    pub id: String,
    pub root: String,
    pub author: String,
    pub body: String,
    pub context: String,
    pub refs: Vec<Hit>,
}

#[derive(Clone, Debug)]
pub(crate) enum Delivery {
    Sent(String),
    Rejected,
    Restricted,
    Unknown,
}
enum Origin<'a> {
    Manual(Option<&'a Proof>),
    Automatic {
        notification: &'a Event,
        enabled: i64,
    },
}

struct Status {
    uid: String,
    cap: Capabilities,
    replyable: bool,
    already_replied: bool,
}
trait Publisher {
    fn inspect(&self, proof: &Proof) -> Status;
    fn publish(&self, proof: &Proof) -> Delivery;
    fn lookup(&self, _proof: &Proof) -> Option<String> {
        None
    }
}

fn dispatch(
    db: &Store,
    p: &Proof,
    origin: Origin<'_>,
    now: i64,
    channel: &impl Publisher,
) -> Result<Delivery> {
    let status = channel.inspect(p);
    ensure!(
        status.uid == p.owner && p.owner != "guest",
        "账号已切换或未登录"
    );
    ensure!(
        status.replyable && !status.already_replied,
        "目标不可回复或已人工回复"
    );
    let seq = db.claim(p, now, |history| {
        match origin {
            Origin::Manual(confirmed) => {
                ensure!(status.cap.manual(), "人工发布权限未核实");
                ensure!(confirmed == Some(p), "本次预览尚未确认或内容已变更");
            }
            Origin::Automatic {
                notification: e,
                enabled,
            } => {
                ensure!(status.cap.automatic(), "自动发布权限未核实");
                e.check(&p.owner, enabled).map_err(anyhow::Error::msg)?;
                ensure!(
                    e.bv == p.bv
                        && e.id == p.id
                        && e.root == p.root
                        && e.author == p.author
                        && e.created <= now,
                    "提及目标或时间不匹配"
                );
                let r = db.reply_rules(&p.owner)?;
                r.validate()?;
                ensure!(
                    r.simulate && r.video == p.bv && !p.refs.is_empty(),
                    "缺少规则范围或有效依据"
                );
                let docs = db.documents(&p.owner)?;
                for h in &p.refs {
                    ensure!(
                        h.key == r.knowledge
                            && h.owner == p.owner
                            && docs.iter().any(|d| d.key == h.key && d.policy.auto)
                            && db.resolve(&p.owner, &p.bv, h, h.line.id, true)?.as_ref() == Some(h),
                        "引用权限不足"
                    );
                }
                let plan = schedule::plan(&r, e, now, history, 0);
                ensure!(plan.at == Some(now), "未满足时间、额度或有效期约束");
            }
        }
        Ok(())
    })?;
    // The claim is durable before calling out. Never retry an ambiguous delivery.
    let mut outcome = channel.publish(p);
    if matches!(outcome, Delivery::Unknown)
        && status.cap.verify_result
        && let Some(receipt) = channel.lookup(p).filter(|id| !id.is_empty())
    {
        outcome = Delivery::Sent(receipt);
    }
    db.finish_attempt(seq, &outcome)?;
    Ok(outcome)
}

// There is deliberately no network implementation. All inputs here belong to a disposable fixture.
struct Mock {
    calls: Cell<usize>,
    case: usize,
}
impl Publisher for Mock {
    fn inspect(&self, _: &Proof) -> Status {
        Status {
            uid: if self.case == 5 { "24" } else { "23" }.into(),
            cap: Capabilities {
                explicit_mention: true,
                read_target: true,
                reply: true,
                verify_result: true,
                unattended: self.case != 6,
            },
            replyable: self.case != 9,
            already_replied: self.case == 8,
        }
    }
    fn publish(&self, _: &Proof) -> Delivery {
        self.calls.set(self.calls.get() + 1);
        match self.case {
            1 | 7 => Delivery::Unknown,
            2 => Delivery::Restricted,
            3 => Delivery::Rejected,
            _ => Delivery::Sent("1234".into()),
        }
    }
    fn lookup(&self, _: &Proof) -> Option<String> {
        (self.case == 7).then(|| "1234".into())
    }
}
pub const CASES: [&str; 12] = [
    "人工确认后重复操作",
    "超时且无法查证",
    "平台限制",
    "平台明确拒绝",
    "普通回复冒充提及",
    "发布前切换账号",
    "撤销自动权限",
    "超时后查到回执",
    "此前已人工回复",
    "目标已关闭回复",
    "确认后草稿改变",
    "明确提及通过检查",
];
pub struct Report {
    pub calls: usize,
    pub blocked: bool,
    pub reason: String,
    pub paused: bool,
}
const NOW: i64 = schedule::MONDAY + 36000;
fn fixture(db: &mut Store) -> Result<(Proof, Event)> {
    let mut e = Event::example(NOW - 180);
    e.id = "101".into();
    let page = serde_json::from_value(
        serde_json::json!({"bv":e.bv,"title":"离线测试","gate":false,"rows":[
            {"id":"100","uid":"43","name":"甲","root":"","parent":"","time":"10:00","likes":0,"body":"说说礼物吧"},
            {"id":"101","uid":"42","name":"乙","root":"100","parent":"100","time":"10:01","likes":0,"body":"送的是风之翼吗？"}
        ]}),
    )?;
    db.merge(&page, &mut Default::default())?;
    let d = Document::note("礼物", "", "赠送风之翼。");
    db.stage_docs("23", std::slice::from_ref(&d))?;
    db.review(
        "23",
        &d.key(),
        1,
        &Policy {
            active: true,
            publish: true,
            remote: true,
            auto: true,
            ..Default::default()
        },
    )?;
    db.save_rules(
        "23",
        &Rules {
            simulate: true,
            video: e.bv.clone(),
            knowledge: d.key(),
            ..Default::default()
        },
    )?;
    let refs = db.lookup("23", &e.bv, "风之翼", "", true)?;
    let context = super::version(&super::context(db, &e.bv, &e.id)?.0);
    db.save_reply("23", (&e.bv, &e.id), "是风之翼。", &refs, &context, None)?;
    Ok((db.check_draft("23", &e.bv, &e.id)?, e))
}

pub fn rehearse(case: usize) -> Result<Report> {
    ensure!(case < CASES.len(), "无效场景");
    let mut db = Store::open(":memory:")?;
    let (p, mut e) = fixture(&mut db)?;
    if case == 4 {
        e.source = Source::Reply;
    }
    if case == 10 {
        db.save_reply("23", (&p.bv, &p.id), "已改稿", &p.refs, &p.context, None)?;
    }
    let channel = Mock {
        calls: Cell::new(0),
        case,
    };
    let run = || {
        dispatch(
            &db,
            &p,
            if matches!(case, 0 | 10) {
                Origin::Manual(Some(&p))
            } else {
                Origin::Automatic {
                    notification: &e,
                    enabled: NOW - 3600,
                }
            },
            NOW,
            &channel,
        )
    };
    let reason = match run() {
        Ok(Delivery::Sent(_)) => {
            ensure!(run().is_err(), "重复调用未拦截");
            if case == 7 {
                "模拟超时后查到回执，重复操作被拦截"
            } else {
                "模拟收到回执，重复操作被拦截"
            }
            .into()
        }
        Ok(Delivery::Unknown) => "模拟结果未知，保留占用，不自动重试".into(),
        Ok(Delivery::Rejected) => "模拟明确拒绝，未计作成功".into(),
        Ok(Delivery::Restricted) => "模拟受限，演练库已暂停".into(),
        Err(err) => format!("检查拦截 · {err}"),
    };
    Ok(Report {
        calls: channel.calls.get(),
        blocked: db.delivery_blocked(&p.owner, &p.bv, &p.id)?,
        reason,
        paused: db.replies_paused()?,
    })
}

#[test]
fn v2_send_concurrent_claim_and_restart() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "v23-concurrent-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut first = Store::open(&path)?;
    let (proof, _) = fixture(&mut first)?;
    let second = Store::open(&path)?;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let jobs = [first, second].map(|db| {
        let b = barrier.clone();
        let p = proof.clone();
        std::thread::spawn(move || {
            b.wait();
            db.claim(&p, NOW, |_| Ok(())).is_ok()
        })
    });
    assert_eq!(
        jobs.into_iter()
            .filter_map(|j| j.join().ok())
            .filter(|v| *v)
            .count(),
        1
    );
    let db = Store::open(&path)?;
    assert!(db.delivery_blocked("23", &proof.bv, &proof.id)?);
    assert!(db.claim(&proof, NOW, |_| Ok(())).is_err());
    drop(db);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn v2_send_proof_changes() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let (p, e) = fixture(&mut db)?;
    let ch = Mock {
        calls: Cell::new(0),
        case: 0,
    };
    assert_eq!(p.root, "100");
    assert_eq!(p.id, "101");
    assert!(dispatch(&db, &p, Origin::Manual(None), NOW, &ch).is_err());
    db.pause_replies(true)?;
    assert!(dispatch(&db, &p, Origin::Manual(Some(&p)), NOW, &ch).is_err());
    db.pause_replies(false)?;
    db.disable_doc("23", &p.refs[0].key)?;
    assert!(
        dispatch(
            &db,
            &p,
            Origin::Automatic {
                notification: &e,
                enabled: NOW - 600
            },
            NOW,
            &ch
        )
        .is_err()
    );
    assert_eq!(ch.calls.get(), 0);
    Ok(())
}

#[test]
fn v2_send_unknown_occupies_quota_and_deleted_target_stops() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let (p, mut e) = fixture(&mut db)?;
    let mut r = db.reply_rules(&p.owner)?;
    r.hour = 1;
    r.user = 0;
    r.thread = 0;
    db.save_rules(&p.owner, &r)?;
    let ch = Mock {
        calls: Cell::new(0),
        case: 1,
    };
    assert!(matches!(
        dispatch(&db, &p, Origin::Manual(Some(&p)), NOW, &ch)?,
        Delivery::Unknown
    ));
    let next = NOW + 600;
    e.created = next - 180;
    e.id = e.root.clone();
    e.author = "43".into();
    let context = super::version(&super::context(&db, &e.bv, &e.id)?.0);
    db.save_reply("23", (&e.bv, &e.id), "第二条回复", &p.refs, &context, None)?;
    let q = db.check_draft("23", &e.bv, &e.id)?;
    let err = dispatch(
        &db,
        &q,
        Origin::Automatic {
            notification: &e,
            enabled: NOW - 600,
        },
        next,
        &ch,
    )
    .unwrap_err();
    assert!(err.to_string().contains("额度"));
    let dir = std::env::temp_dir().join(format!("v23-remove-{}", std::process::id()));
    db.remove_local(&dir, true, &e.bv)?;
    assert!(dispatch(&db, &q, Origin::Manual(Some(&q)), next, &ch).is_err());
    assert!(db.delivery_blocked("23", &p.bv, &p.id)?);
    assert_eq!(ch.calls.get(), 1);
    Ok(())
}
