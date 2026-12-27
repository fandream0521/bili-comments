use super::*;
use crate::{
    store::{Page, csv},
    threads::{Feed, PAGE_SIZE},
};
use std::{
    thread,
    time::{Duration, Instant},
};

fn setup(db: &mut Store) -> Result<()> {
    for bv in ["BV0000000001", "BV0000000002"] {
        let mut p: Page = serde_json::from_value(
            serde_json::json!({"bv":bv,"title":"样例","gate":false,"rows":[]}),
        )?;
        for i in 0..47 {
            let count = if i == 0 { 120 } else { i % 4 + 1 };
            let root = format!("{}", 1000 * i + 1);
            for j in 0..count {
                p.rows.push(crate::store::Comment {
                    id: (i * 1000 + j + 1).to_string(),
                    uid: (10 + j % 3).to_string(),
                    name: format!("用户{j}"),
                    root: if j == 0 { String::new() } else { root.clone() },
                    parent: if j == 0 {
                        String::new()
                    } else {
                        (i * 1000 + j).to_string()
                    },
                    likes: (i + j) % 11,
                    time: format!("2026-11-{:02} 12:00", 1 + (i + j) % 28),
                    body: if j == 0 {
                        "=主评论".into()
                    } else {
                        "子评论,含换行\n内容".into()
                    },
                    media: Default::default(),
                });
            }
        }
        db.save(&p)?;
    }
    Ok(())
}
fn keys(rows: &[Row], feed: &Feed) -> Vec<Vec<String>> {
    feed.groups
        .iter()
        .map(|g| {
            g.main
                .iter()
                .chain(g.replies.iter())
                .map(|&i| format!("{}-{}", rows[i].bv, rows[i].item.id))
                .collect()
        })
        .collect()
}

#[test]
fn pages_preserve_order_orphans_targets_and_sample() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    setup(&mut db)?;
    let mut pager = Pager::default();
    for scope in [
        Scope::default(),
        Scope {
            text: "样例".into(),
            ..Default::default()
        },
        Scope {
            text: "BV0000000002".into(),
            ..Default::default()
        },
        Scope {
            text: "用户3".into(),
            ..Default::default()
        },
        Scope {
            text: "1".into(),
            ..Default::default()
        },
        Scope {
            text: " 子评论 ".into(),
            ..Default::default()
        },
        Scope {
            uid: " 11 ".into(),
            ..Default::default()
        },
        Scope {
            from: "2026-11-06".into(),
            to: "2026-11-26".into(),
            source: "本地".into(),
            ..Default::default()
        },
        Scope {
            bv: "BV0000000001".into(),
            thread: true,
            text: "1".into(),
            ..Default::default()
        },
        Scope {
            source: "导入".into(),
            ..Default::default()
        },
    ] {
        let old = scope.query().load(&db)?;
        for order in 0..=2 {
            let mut full = Feed {
                order,
                ..Default::default()
            };
            full.rebuild(&old.rows, &db)?;
            let expected = keys(&old.rows, &full);
            let pages = full.groups.len().div_ceil(PAGE_SIZE).max(1);
            let mut actual = vec![];
            for i in 0..pages {
                let window = pager
                    .request(
                        &db,
                        scope.clone(),
                        order,
                        if i == pages - 1 { usize::MAX } else { i },
                    )
                    .poll()
                    .unwrap()?;
                assert_eq!(window.feed.page, i);
                assert_eq!(window.total, old.rows.len());
                assert_eq!(window.discussions, expected.len());
                assert_eq!(window.counts, old.counts);
                assert_eq!(window.participants, old.participants);
                assert_eq!(
                    csv(&window.sample),
                    csv(&old.rows[..old.rows.len().min(100)])
                );
                assert!(window.feed.groups.len() <= PAGE_SIZE);
                actual.extend(keys(&window.rows, &window.feed));
                for (local, row) in window.rows.iter().enumerate() {
                    let global = old
                        .rows
                        .iter()
                        .position(|r| r.bv == row.bv && r.item.id == row.item.id)
                        .unwrap();
                    assert_eq!(window.feed.targets.get(&local), full.targets.get(&global));
                }
            }
            assert_eq!(actual, expected);
        }
    }
    Ok(())
}

fn wait<T: Send + 'static>(task: crate::services::tasks::Task<T>) -> Result<T> {
    let start = Instant::now();
    loop {
        if let Some(r) = task.poll() {
            return r;
        }
        anyhow::ensure!(start.elapsed() < Duration::from_secs(8), "后台任务超时");
        thread::sleep(Duration::from_millis(3));
    }
}
#[test]
fn file_reader_invalidates_cache_and_export_is_not_page_limited() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "comment-paging-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let path = dir.join("library.db");
    let mut db = Store::open(&path)?;
    setup(&mut db)?;
    let mut pager = Pager::default();
    let scope = Scope::default();
    for _ in 0..25 {
        drop(pager.request(
            &db,
            Scope {
                text: "错过".into(),
                ..Default::default()
            },
            0,
            0,
        ));
    }
    let keyword = Scope {
        text: "更新".into(),
        ..Default::default()
    };
    assert_eq!(wait(pager.request(&db, keyword.clone(), 0, 0))?.total, 0);
    let page = wait(pager.request(&db, scope.clone(), 0, 1))?;
    assert_eq!(page.feed.page, 1);
    assert!(page.total > page.rows.len());
    db.save(&serde_json::from_value(serde_json::json!({"bv":"BV0000000002","title":"样例","gate":false,"rows":[
        {"id":"999999","uid":"18","name":"新用户","root":"","parent":"","time":"2026-12-30","body":"更新","likes":9999}]}))?)?;
    assert_eq!(wait(pager.request(&db, keyword, 0, 0))?.total, 1);
    let latest = wait(pager.request(&db, scope.clone(), 0, 0))?;
    assert_eq!(latest.total, page.total + 1);
    assert_eq!(latest.feed.groups[0].key.1, "999999");
    assert_eq!(latest.sample[0].item.id, "999999");
    let export = Export::start(&db, scope.clone(), dir.clone());
    let start = Instant::now();
    let file = loop {
        if let Some(r) = export.poll() {
            break r?;
        }
        anyhow::ensure!(start.elapsed() < Duration::from_secs(8), "导出超时");
        thread::sleep(Duration::from_millis(3));
    };
    assert_eq!(std::fs::read_to_string(&file)?, csv(&db.list("", "", "")?));
    let stop = AtomicBool::new(true);
    assert!(db.stream_csv(&scope.query(), &dir, &stop).is_err());
    assert!(
        !std::fs::read_dir(&dir)?
            .flatten()
            .any(|e| e.path().extension().is_some_and(|ext| ext == "partial"))
    );
    drop(pager);
    drop(db);
    for _ in 0..100 {
        if std::fs::remove_dir_all(&dir).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("测试库未释放")
}

#[test]
fn popular_sample_respects_full_filter_and_stable_ties() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    setup(&mut db)?;
    let mut pager = Pager::default();
    for uid in ["", "11"] {
        let scope = Scope {
            uid: uid.into(),
            ..Default::default()
        };
        let mut expected = scope.query().load(&db)?.rows;
        expected.sort_by_key(|r| std::cmp::Reverse(r.item.likes));
        expected.truncate(100);
        let window = pager
            .request_ranked(&db, scope, 2, 1, true)
            .poll()
            .unwrap()?;
        assert_eq!(csv(&window.sample), csv(&expected));
        assert!(window.sample.iter().any(|r| !r.item.root.is_empty()));
    }
    Ok(())
}
