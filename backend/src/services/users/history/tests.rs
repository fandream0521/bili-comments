use super::*;
use crate::{
    services::comments::Export,
    store::{Page, csv},
};
use anyhow::{Result, ensure};
use std::{
    thread,
    time::{Duration, Instant},
};

fn wait<T>(mut poll: impl FnMut() -> Option<Result<T>>) -> Result<T> {
    let start = Instant::now();
    loop {
        if let Some(r) = poll() {
            return r;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(10),
            "等候发言查询超时"
        );
        thread::sleep(Duration::from_millis(2));
    }
}
fn page(bv: &str, contact: &str) -> Result<Page> {
    let mut rows = vec![
        serde_json::json!({"uid":contact,"name":"主楼","id":"1","body":"上文","root":"","parent":"","time":"2025-12-23","likes":0}),
        serde_json::json!({"uid":"7","name":"直接作者","id":"2","body":"上文","root":"1","parent":"1","time":"2025-12-23","likes":0}),
    ];
    for i in 0..37 {
        let parent = match i {
            0 => "2",
            1 => "100",
            2 => "404",
            _ => "",
        };
        rows.push(serde_json::json!({"uid":"42","name":"用户","id":(100+i).to_string(),"body":if i==0{"=外部内容"}else{" ÄBC，正文
换行 "},"root":"1","parent":parent,
            "time":if i==0{"2026-01-01"}else{"2026-02-02"},"likes":i%5}));
    }
    Ok(serde_json::from_value(
        serde_json::json!({"bv":bv,"title":"样例","gate":false,"rows":rows}),
    )?)
}
fn scope() -> Scope {
    Scope {
        author: Author {
            uid: "42".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn charts_use_direct_targets_and_off_page_examples() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    db.save(&page("BV0000000001", "8")?)?;
    db.save(&page("BV0000000002", "9")?)?;
    let mut pager = Pager::default();
    let mut q = scope();
    let h = pager.request(&db, q.clone(), 1, true).poll().unwrap()?;
    assert_eq!((h.summary.user.total, h.matched, h.page), (74, 74, 1));
    assert!(h.rows.is_empty());
    let data = h.insights.unwrap();
    assert_eq!(
        data.months
            .iter()
            .map(|b| (&*b.label, b.count))
            .collect::<Vec<_>>(),
        [("2026-02", 72), ("2026-01", 2)]
    );
    assert_eq!(data.months[1].id, "100");
    assert_eq!(data.months[1].bv, "BV0000000002");
    assert_eq!(
        data.contacts.iter().map(|b| b.count).collect::<Vec<_>>(),
        [34, 34, 2]
    );
    assert_eq!(data.contacts[2].label, "直接作者  ·  UID 7");
    q.bv = "BV0000000001".into();
    q.author.from = "2026-01-01".into();
    q.author.to = "2026-02-01".into();
    let one = pager.request(&db, q.clone(), 99, false).poll().unwrap()?;
    assert_eq!((one.summary.user.total, one.matched, one.page), (2, 1, 0));
    assert_eq!(one.rows[0].item.parent, "2");
    q.term = "没有".into();
    let empty = pager.request(&db, q, 2, true).poll().unwrap()?;
    assert_eq!(empty.matched, 0);
    assert!(empty.insights.unwrap().contacts.is_empty());
    Ok(())
}

#[test]
fn background_paging_export_and_mutation() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "bili-author-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let mut db = Store::open(dir.join("comments.db"))?;
    db.save(&page("BV0000000001", "8")?)?;
    db.save(&page("BV0000000002", "9")?)?;
    let mut pager = Pager::default();
    let mut q = scope();
    for term in ["x", "abc", "正文"] {
        q.term = term.into();
        drop(pager.request(&db, q.clone(), 0, false));
    }
    pager.cancel();
    let all = db.list("", "42", "")?;
    for order in 0..4 {
        q.order = order;
        q.term = if order == 0 {
            String::new()
        } else {
            " äBc ".into()
        };
        q.bv = if order == 2 {
            "BV0000000001".into()
        } else {
            String::new()
        };
        let mut expected = all
            .iter()
            .filter(|r| {
                (q.bv.is_empty() || r.bv == q.bv)
                    && (q.term.is_empty() || r.item.body.contains("ÄBC"))
            })
            .cloned()
            .collect::<Vec<_>>();
        expected.sort_by(|a, b| {
            let recent = b.item.time.cmp(&a.item.time);
            match order {
                1 => recent.reverse(),
                2 => b.item.likes.cmp(&a.item.likes).then(recent),
                3 => a.bv.cmp(&b.bv).then(recent),
                _ => recent,
            }
        });
        let mut actual = vec![];
        for i in 0..expected.len().div_ceil(PAGE) {
            let t = pager.request(&db, q.clone(), i, false);
            let h = wait(|| t.poll())?;
            assert_eq!((h.matched, h.page), (expected.len(), i));
            assert!(h.rows.len() <= PAGE);
            actual.extend(h.rows);
        }
        assert_eq!(csv(&actual), csv(&expected));
        let job = Export::history(&db, q.clone(), dir.clone());
        let path = wait(|| job.poll())?;
        assert_eq!(std::fs::read_to_string(path)?, csv(&expected));
    }
    let mut change = page("BV0000000001", "8")?;
    change.rows[5].body = "新的发言".into();
    db.save(&change)?;
    let t = pager.request(&db, q.clone(), usize::MAX, false);
    let last = wait(|| t.poll())?;
    assert_eq!((last.page, last.matched, last.rows.len()), (2, 71, 11));
    assert!(
        db.history_csv(&q, &dir, &std::sync::atomic::AtomicBool::new(true))
            .is_err()
    );
    assert!(
        std::fs::read_dir(&dir)?
            .flatten()
            .all(|e| e.path().extension().is_none_or(|x| x != "partial"))
    );
    drop(db);
    drop(pager);
    for _ in 0..100 {
        if std::fs::remove_dir_all(&dir).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("临时发言库未释放")
}
