//! Explicit synthetic disk benchmark. Never opens the application data directory.
use super::*;
use crate::{calendar::Date, services::comments::Query, threads::Feed};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn timed<T>(name: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let begin = Instant::now();
    let out = f()?;
    println!("{name}: {} ms", begin.elapsed().as_millis());
    Ok(out)
}

#[test]
#[ignore = "磁盘压力测试，在临时目录生成百万条合成评论"]
fn million_comments() -> Result<()> {
    volume(Benchmark::All)
}
#[test]
#[ignore = "在本机临时库验证百万条评论分页与增量刷新"]
fn million_paged() -> Result<()> {
    volume(Benchmark::Paged)
}
#[test]
#[ignore = "百万条评论中单个 UID 含十万条发言的后台分页测试"]
fn prolific_author() -> Result<()> {
    volume(Benchmark::Author)
}
enum Benchmark {
    All,
    Paged,
    Author,
}
fn volume(mode: Benchmark) -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "bili-bench-{}-{}.db",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    std::fs::File::create_new(&path)?;
    let mut db = Store::open(&path)?;
    timed("seed", || {
        // Batches of 10k per video. Each author appears in ten videos.
        let tx = db.0.transaction()?;
        for n in 0..100 {
            let bv = format!("BV{n:010}");
            tx.execute("INSERT INTO videos VALUES(?1,'合成视频',10000,0)", [&bv])?;
            tx.execute(
                "WITH RECURSIVE seq(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM seq WHERE i<9999),
                sample AS (SELECT i, ?2*10000+i+1 AS id, (?2*10000+i)%100000+1 AS uid FROM seq)
                INSERT INTO comments SELECT ?1,id,uid,'用户'||uid,
                CASE WHEN i=0 THEN '唯一关键字' ELSE '合成评论正文，验证跨视频检索和分组。' END,
                CASE WHEN i%5=0 THEN '' ELSE id-i%5 END,
                CASE WHEN i%5=0 THEN '' WHEN i%5=4 THEN id-1 ELSE id-i%5 END,
                printf('2026-12-%02d 10:%02d',?2%28+1,i%60),i%37 FROM sample",
                params![bv, n],
            )?;
        }
        if matches!(mode, Benchmark::Author) {
            // One reply in every other discussion belongs to the same author.
            tx.execute(
                "UPDATE comments SET uid='99999999',name='合成高频用户' WHERE rowid%10=2",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    })?;
    drop(db);
    println!("db bytes: {}", std::fs::metadata(&path)?.len());
    db = timed("reopen", || Store::open(&path))?;
    if matches!(mode, Benchmark::Author) {
        check_author(&db)?;
        drop(db);
        return remove(&path);
    }
    if matches!(mode, Benchmark::Paged) {
        use crate::services::comments::{Pager, Scope};
        let mut pager = Pager::default();
        let mut load = |db: &Store, order, page| {
            let task = pager.request(db, Scope::default(), order, page);
            let start = Instant::now();
            loop {
                if let Some(r) = task.poll() {
                    break r;
                }
                ensure!(start.elapsed().as_secs() < 120, "分页查询超时");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        for (label, order, index) in [
            ("first", 0, 0),
            ("second", 0, 1),
            ("last", 0, 9999),
            ("latest", 1, 0),
            ("replies", 2, 0),
        ] {
            let page = timed(label, || load(&db, order, index))?;
            assert_eq!(page.feed.page, index);
            assert_eq!(page.feed.groups.len(), 20);
            assert_eq!(page.rows.len(), 100);
            assert_eq!(page.sample.len(), 100);
            assert_eq!(page.total, 1000000);
            assert_eq!(page.discussions, 200000);
            assert_eq!(page.participants, 100000);
        }
        db.0.execute(
            "UPDATE comments SET likes=9999 WHERE bv='BV0000000000' AND id='1'",
            [],
        )?;
        let changed = timed("refresh", || load(&db, 0, 0))?;
        assert_eq!(changed.feed.groups[0].key.1, "1");
        for (label, text, expected) in [
            ("keyword first", "唯一关键字", 100),
            ("other", "不存在", 0),
            ("keyword repeat", "唯一关键字", 100),
        ] {
            let scope = Scope {
                text: text.into(),
                ..Default::default()
            };
            let window = timed(label, || wait(pager.request(&db, scope, 0, 0)))?;
            assert_eq!(window.total, expected);
        }
        drop(pager);
        use crate::services::users::{FilterPage, Pager as Directory};
        let mut directory = Directory::default();
        for (label, page, count) in [
            ("users first", 0, 30),
            ("users second", 1, 30),
            ("users last", 3333, 10),
        ] {
            let q = FilterPage {
                page,
                ..Default::default()
            };
            let result = timed(label, || wait(directory.request(&db, q)))?;
            assert_eq!(result.rows.len(), count);
            assert_eq!(result.page, page);
            assert_eq!(
                (result.total, result.matched, result.cross),
                (100000, 100000, 100000)
            );
        }
        drop(directory);
        let (snapshot, reader_path) = db.capture_snapshot("BV0000000000", Some("42"), false)?;
        assert!(snapshot.existing.is_empty());
        let reader = Store::reader(&reader_path.unwrap())?;
        assert_eq!(
            reader
                .known_on_page("BV0000000000", &["1", "2", "10000", "10001", "9999999"])?
                .len(),
            3
        );
        drop(reader);
        drop(db);
        return remove(&path);
    }
    let bv = "BV0000000000";
    let all = Query {
        bv: "",
        uid: "",
        text: "",
        from: "",
        to: "",
        source: "",
        thread: false,
    };
    let page = timed("single_video", || Query { bv, ..all }.load(&db))?;
    assert_eq!(page.rows.len(), 10000);
    assert_eq!(page.participants, 10000);
    let thread = timed("exact_thread", || {
        Query {
            bv,
            text: "1",
            thread: true,
            ..all
        }
        .load(&db)
    })?;
    assert_eq!(thread.rows.len(), 5);
    let uid = timed("uid_lookup", || db.list("", "1", ""))?;
    assert_eq!(uid.len(), 10);
    let filtered = timed("uid_view", || Query { uid: "1", ..all }.load(&db))?;
    assert_eq!(filtered.rows.len(), 10);
    assert_eq!(filtered.participants, 100000);
    assert_eq!(
        timed("keyword", || db.list("", "", "唯一关键字"))?.len(),
        100
    );
    let people = timed("users", || db.users())?;
    assert_eq!(people.len(), 100000);
    assert!(people.iter().all(|u| u.total == 10 && u.videos == 10));
    drop(people);
    let stats = timed("stats", || {
        db.stats("", 0, Date::new(2026, 12, 31).unwrap())
    })?;
    assert_eq!(stats.counts.posts, 1000000);
    assert_eq!(stats.counts.users, 100000);
    assert_eq!(stats.cross_video, 100000);
    drop(stats);
    let rows = timed("all_view", || all.load(&db))?;
    assert_eq!(rows.rows.len(), 1000000);
    assert_eq!(rows.counts, (200000, 800000));
    let mut feed = Feed::default();
    timed("group_sort", || feed.rebuild(&rows.rows, &db))?;
    assert_eq!(feed.groups.len(), 200000);
    assert_eq!(feed.targets.len(), 200000);
    drop(feed);
    drop(rows);
    let mut page: Page = serde_json::from_value(
        serde_json::json!({"bv":bv,"title":"合成视频","gate":false,"rows":[]}),
    )?;
    page.rows = db.list(bv, "", "")?.into_iter().map(|r| r.item).collect();
    assert_eq!(timed("resync_10k", || db.save(&page))?, 0);
    assert_eq!(db.counts("")?, (200000, 800000));
    timed("integrity", || db.integrity())?;
    drop(db);
    std::fs::remove_file(path)?;
    Ok(())
}

fn wait<T: Send + 'static>(task: crate::services::tasks::Task<T>) -> Result<T> {
    let start = Instant::now();
    loop {
        if let Some(result) = task.poll() {
            return result;
        }
        ensure!(start.elapsed().as_secs() < 120, "后台查询超时");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn remove(path: &Path) -> Result<()> {
    for _ in 0..100 {
        if std::fs::remove_file(path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    anyhow::bail!("测试库未释放")
}
fn check_author(db: &Store) -> Result<()> {
    use crate::services::users::history::{Author, Pager, Scope};
    let mut pager = Pager::default();
    let mut scope = Scope {
        author: Author {
            uid: "99999999".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    for (label, page, n) in [
        ("author first", 0, 30),
        ("author second", 1, 30),
        ("author last", 3333, 10),
    ] {
        let h = timed(label, || {
            wait(pager.request(db, scope.clone(), page, false))
        })?;
        assert_eq!(
            (
                h.summary.videos.len(),
                h.summary.user.total,
                h.summary.user.replies()
            ),
            (100, 100000, 100000)
        );
        assert_eq!((h.matched, h.page, h.rows.len()), (100000, page, n));
        assert!(h.rows.iter().all(|r| r.item.uid == scope.author.uid));
        assert!(h.insights.is_none());
    }
    for label in ["author insights", "author cached insights"] {
        let h = timed(label, || wait(pager.request(db, scope.clone(), 0, true)))?;
        let stats = h.insights.unwrap();
        assert_eq!(stats.months[0].count, 100000);
        assert_eq!(stats.contacts.len(), 10);
        assert!(h.rows.is_empty());
    }
    scope.order = 2;
    let h = timed("author likes", || {
        wait(pager.request(db, scope.clone(), 0, false))
    })?;
    assert_eq!(h.rows[0].item.likes, 36);
    scope.term = "跨视频检索".into();
    let h = timed("author body", || {
        wait(pager.request(db, scope.clone(), 0, false))
    })?;
    assert_eq!(h.matched, 100000);
    scope.bv = "BV0000000012".into();
    let h = timed("author one video", || {
        wait(pager.request(db, scope, usize::MAX, false))
    })?;
    assert_eq!((h.matched, h.page, h.rows.len()), (1000, 33, 10));
    Ok(())
}
