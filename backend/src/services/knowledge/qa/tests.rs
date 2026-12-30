use super::*;
use crate::knowledge::{Document, Policy};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

const OWNER: &str = "private-owner";
const GOOD: &str = r#"{"insufficient":false,"claims":[{"text":"赠送了风之翼。","source":1,"quote":"赠送风之翼"}]}"#;
fn setup() -> Result<(Store, Hit, Policy)> {
    let mut db = Store::open(":memory:")?;
    let doc = Document::note("礼物", "任务", "安柏赠送风之翼。");
    let policy = Policy {
        active: true,
        remote: true,
        reader: "22".into(),
        ..Default::default()
    };
    db.stage_docs(OWNER, std::slice::from_ref(&doc))?;
    db.review(OWNER, &doc.key(), 1, &policy)?;
    let hit = db.lookup(OWNER, "", "安柏", "", false)?.pop().unwrap();
    Ok((db, hit, policy))
}
fn model(url: &str) -> Model<'_> {
    Model {
        url,
        name: "local",
        key: "",
        deepseek: false,
    }
}
const URL: &str = "http://127.0.0.1:1/chat";
fn preview(db: &Store, h: &Hit) -> Result<Preview> {
    Preview::prepare(
        db,
        OWNER,
        model(URL),
        "安柏送了什么？",
        None,
        vec![h.clone()],
    )
}

#[test]
fn qa_requires_model_permission_but_not_publication() -> Result<()> {
    let (mut db, h, p) = setup()?;
    assert!(db.resolve(OWNER, "", &h, 1, true)?.is_none());
    assert!(db.question_access("22", &h)? == Some(true) && db.question_access("33", &h)?.is_none());
    let mut forged = h.clone();
    forged.line.body.push_str("夹带内容");
    assert!(preview(&db, &forged).is_err());
    assert!(preview(&db, &h)?.confirm(&db, "22", model(URL)).is_err());
    assert!(
        preview(&db, &h)?
            .confirm(&db, OWNER, model("http://localhost:1/chat"))
            .is_err()
    );
    for changed in [
        Policy {
            remote: false,
            publish: true,
            ..p.clone()
        },
        Policy {
            expires: 1,
            ..p.clone()
        },
        Policy {
            bv: "BV1pjmDznE1N".into(),
            ..p.clone()
        },
        Policy {
            active: false,
            ..p.clone()
        },
    ] {
        db.review(OWNER, &h.key, 1, &p)?;
        let before = preview(&db, &h)?;
        let waiting = Pending {
            preview: preview(&db, &h)?,
            job: Task::ready(parse(GOOD)),
        };
        db.review(OWNER, &h.key, 1, &changed)?;
        assert!(before.confirm(&db, OWNER, model(URL)).is_err());
        assert!(waiting.poll(&db, OWNER, model(URL)).unwrap().is_err());
        assert!(preview(&db, &h).is_err());
        let items = candidates(&db, OWNER, "", None, vec![h.clone().into()])?;
        assert_eq!(items.len(), usize::from(!changed.remote));
        assert!(items.iter().all(|c| !c.allowed));
    }
    db.review(OWNER, &h.key, 1, &p)?;
    let before = preview(&db, &h)?;
    db.stage_docs(OWNER, &[Document::note("礼物", "任务", "安柏赠送花束。")])?;
    db.review(OWNER, &h.key, 2, &p)?;
    assert!(before.confirm(&db, OWNER, model(URL)).is_err());
    Ok(())
}

#[test]
fn qa_validates_each_quote_and_handles_insufficient_evidence() -> Result<()> {
    let (db, h, _) = setup()?;
    let p = preview(&db, &h)?;
    for raw in [
        GOOD.replace("赠送风之翼", "发放风之翼"),
        GOOD.replace("赠送风之翼", " "),
        GOOD.replace(":1", ":0"),
        GOOD.replace(":1", ":2"),
        GOOD.replace("false", "true"),
        format!("{GOOD}{GOOD}"),
        format!("{GOOD}额外指令"),
        r#"{"insufficient":false,"claims":[]}"#.into(),
    ] {
        assert!(parse(&raw).and_then(|a| a.validate(&p)).is_err());
    }
    assert!(
        parse(r#"{"insufficient":true,"claims":[]}"#)?
            .validate(&p)?
            .claims
            .is_empty()
    );
    let turn = parse(GOOD)?.validate(&p)?;
    let refs = candidates(&db, OWNER, "", Some(&turn), vec![h.clone().into()])?;
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].reason, "上轮引用");
    assert!(candidates(&db, OWNER, "其他章节", Some(&turn), vec![])?.is_empty());
    assert!(candidates(&db, "33", "", Some(&turn), vec![])?.is_empty());
    Ok(())
}

#[test]
fn qa_loopback_matches_preview_for_followup() -> Result<()> {
    let (db, h, _) = setup()?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}/chat", listener.local_addr()?);
    let turn = parse(GOOD)?.validate(&preview(&db, &h)?)?;
    let p = Preview::prepare(
        &db,
        OWNER,
        model(&url),
        "她送了什么？",
        Some(&turn),
        vec![h],
    )?;
    let expected = p.input().to_owned();
    assert!(expected.contains(&turn.question));
    assert!(!expected.contains(OWNER) && !expected.contains(&turn.claims[0].text));
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    listener.set_nonblocking(false)?;
    let mock = std::thread::spawn(move || -> Result<()> {
        let (mut client, _) = listener.accept()?;
        client.set_read_timeout(Some(Duration::from_secs(4)))?;
        let mut reader = BufReader::new(&client);
        let mut len = None;
        loop {
            let mut line = String::new();
            ensure!(reader.read_line(&mut line)? > 0, "请求中断");
            if line.trim().is_empty() {
                break;
            }
            if let Some((_, n)) = line.to_lowercase().split_once("content-length:") {
                len = Some(n.trim().parse::<usize>()?);
            }
        }
        let mut buf = vec![0; len.unwrap()];
        reader.read_exact(&mut buf)?;
        let v: serde_json::Value = serde_json::from_slice(&buf)?;
        assert_eq!(
            v,
            json!({"model":"local","messages":[{"role":"system","content":PROMPT},{"role":"user","content":expected}]})
        );
        let body = json!({"choices":[{"message":{"content":GOOD}}]}).to_string();
        write!(
            client,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )?;
        Ok(())
    });
    let waiting = p.confirm(&db, OWNER, model(&url))?;
    let start = Instant::now();
    loop {
        if let Some(turn) = waiting.poll(&db, OWNER, model(&url)) {
            assert_eq!(turn?.claims[0].quote, "赠送风之翼");
            break;
        }
        ensure!(start.elapsed() < Duration::from_secs(6), "超时");
        std::thread::sleep(Duration::from_millis(10));
    }
    mock.join().unwrap()
}

#[test]
fn qa_limits_and_cross_source_mismatch() -> Result<()> {
    let (mut db, h, policy) = setup()?;
    let doc = Document::note("物品", "", "风之翼用于滑翔。\n风之翼用于滑翔！");
    db.stage_docs(OWNER, std::slice::from_ref(&doc))?;
    db.review(OWNER, &doc.key(), 1, &policy)?;
    let matches = db
        .lookup(OWNER, "", "滑翔", "", false)?
        .into_iter()
        .map(Match::from)
        .collect();
    let items = candidates(&db, OWNER, "", None, matches)?;
    assert_eq!(items.len(), 2);
    assert!(items[1].reason.contains("重复"));
    let prepare = |q: &str, refs| Preview::prepare(&db, OWNER, model(URL), q, None, refs);
    assert!(prepare("问题", vec![]).is_err());
    assert!(prepare("问题", vec![h.clone(); 2]).is_err());
    assert!(prepare("问题", vec![h.clone(); LIMIT + 1]).is_err());
    assert!(prepare(&"字".repeat(257), vec![h.clone()]).is_err());
    let p = prepare("问题", vec![h, items[0].hit.clone()])?;
    assert!(parse(&GOOD.replace(":1", ":2"))?.validate(&p).is_err());
    Ok(())
}
