use super::*;
use std::sync::mpsc;

fn entries(n: usize) -> Result<Vec<Entry>> {
    let files: Vec<_> = (0..n)
        .map(|i| {
            let dir = if i % 2 == 0 { "books" } else { "characters" };
            serde_json::json!({"type":"blob","mode":"100644","sha":"c".repeat(40),
            "path":format!("{dir}/测试-{i}.md"),"size":25})
        })
        .collect();
    materials::directory(serde_json::json!({"sha":"a".repeat(40),"truncated":false,"tree":files}))
}

fn mock_docs(batch: Vec<Entry>, progress: &dyn Fn(usize) -> bool) -> Result<Vec<Document>> {
    batch
        .iter()
        .enumerate()
        .map(|(n, e)| {
            ensure!(progress(n), "cancelled");
            let mut doc = Document::note(&e.name, "", "模拟资料正文");
            doc.origin = Some(e.origin());
            Ok(doc)
        })
        .collect()
}

fn drain(ws: &mut Workspace, db: &mut Store) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while ws.job.is_some() {
        ensure!(std::time::Instant::now() < deadline, "导入超时");
        ws.poll(db)?;
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

#[test]
fn all_102_pages_including_filtered_selection_and_removal() -> Result<()> {
    let items = entries(1223)?;
    let all: Vec<_> = items.iter().collect();
    let books: Vec<_> = items.iter().filter(|e| e.matches("书籍", "")).collect();
    let mut set = HashSet::new();
    select(&all[..12], &mut set, true);
    assert_eq!(set.len(), 12);
    select(&books, &mut set, true);
    assert_eq!(set.len(), 612 + 6);
    assert!(set.contains(&items.last().unwrap().path));
    select(&books, &mut set, false);
    assert_eq!(set.len(), 6);
    assert!(set.contains(&items[1].path));
    select(&all, &mut set, true);
    assert_eq!(set.len(), 1223);
    select(&all[101 * 12..], &mut set, false);
    assert_eq!(set.len(), 1212);
    select(&all, &mut set, true);
    assert!(set.remove(&items[780].path));
    assert_eq!(set.len(), 1222);
    Ok(())
}

#[test]
fn skip_unlinked_and_import_quest_batches() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut ws = Workspace::default();
    ws.init(&db, "guest")?;
    ws.tab = Quest::TAB;
    let mut parts = serde_json::json!({});
    let quests: Vec<_> = (1..=45).map(|id| {
        parts[id.to_string()] = 1.into();
        let status = if id == 18 { "unknown" } else { "has_dialogue" };
        serde_json::json!({"id":id,"title":format!("任务{id}"),"category":"魔神任务","lines":1,"status":status})
    }).collect();
    let tasks = catalog(serde_json::json!({"quests":quests,"parts":parts}))?;
    select(
        &tasks.iter().collect::<Vec<_>>(),
        &mut ws.quests.selected,
        true,
    );
    assert_eq!(ws.quests.selected.len(), 44);
    assert!(!ws.quests.selected.contains(&18));
    let load = tasks
        .into_iter()
        .filter(|q| ws.quests.selected.contains(&q.id))
        .collect();
    let (tx, rx) = mpsc::channel();
    ws.start_import(load, move |batch, progress| {
        tx.send(batch.len())?;
        batch
            .into_iter()
            .enumerate()
            .map(|(i, q): (usize, Quest)| {
                ensure!(progress(i), "已取消");
                let mut doc = Document::note(&q.title, "", "对白");
                doc.quest = Some(q.id);
                Ok(doc)
            })
            .collect()
    });
    drain(&mut ws, &mut db)?;
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [20, 20, 4]);
    assert!(ws.quests.selected.is_empty());
    assert_eq!(ws.docs.len(), 44);
    assert_eq!(ws.tab, 1);
    assert!(ws.notice.contains("44 条对白"));
    Ok(())
}

#[test]
fn import_1223_files_pending_and_deduplicated() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut ws = Workspace::default();
    ws.init(&db, "guest")?;
    let files = entries(1223)?;
    ws.books.replace(files.clone());
    for _ in 0..2 {
        ws.books.selected = files.iter().map(|e| e.path.clone()).collect();
        ws.start_import(files.clone(), mock_docs);
        drain(&mut ws, &mut db)?;
        assert!(ws.books.selected.is_empty());
        assert_eq!(ws.docs.len(), 1223);
        assert!(
            ws.docs
                .iter()
                .all(|d| d.live == 0 && d.head == 1 && !d.policy.active)
        );
        assert!(db.documents("42")?.is_empty());
        assert_eq!(ws.tab, 0);
    }
    assert!(ws.notice.contains("1223 项未变"));
    Ok(())
}

#[test]
fn import_error_rollback_stop_and_resume() -> Result<()> {
    for failure in ["network", "database", "stop"] {
        let mut db = Store::open(":memory:")?;
        let mut ws = Workspace::default();
        ws.init(&db, "guest")?;
        let files = entries(43)?;
        ws.books.selected = files.iter().map(|e| e.path.clone()).collect();
        let mut index = 0;
        let (go, wait) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        ws.start_import(files.clone(), move |batch, progress| {
            index += 1;
            let mut docs = mock_docs(batch, progress)?;
            if index == 2 {
                match failure {
                    "network" => anyhow::bail!("模拟断网"),
                    "database" => docs[19].lines.clear(),
                    _ => {
                        ready.send(())?;
                        wait.recv_timeout(Duration::from_secs(5))?;
                    }
                }
            }
            Ok(docs)
        });
        if failure == "stop" {
            let start = std::time::Instant::now();
            while ws.docs.is_empty() {
                ensure!(start.elapsed() < Duration::from_secs(5), "未完成首批");
                ws.poll(&mut db)?;
                std::thread::sleep(Duration::from_millis(1));
            }
            started.recv_timeout(Duration::from_secs(5))?;
            ws.stop_import("已停止");
            go.send(())?;
        } else {
            let err = drain(&mut ws, &mut db).unwrap_err();
            ws.stop_import(&err.to_string());
        }
        assert_eq!(db.documents("guest")?.len(), 20);
        assert!(ws.notice.contains("剩余 23 项"));
        assert_eq!(ws.books.selected.len(), 23);
        let load: Vec<_> = files
            .into_iter()
            .filter(|e| ws.books.selected.contains(&e.path))
            .collect();
        assert_eq!(load[0].name, "20");
        ws.start_import(load, mock_docs);
        drain(&mut ws, &mut db)?;
        assert_eq!(ws.docs.len(), 43);
        assert!(ws.books.selected.is_empty());
    }
    Ok(())
}

#[test]
fn background_import_blocks_maintenance_and_isolation_survives_switch() -> Result<()> {
    let tmp = std::env::temp_dir().join(format!(
        "bili-identity-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp)?;
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../../assets/icon.png"))?;
    let mut app = Library::new(
        Store::open(":memory:")?,
        backend::services::storage::Storage::under(&tmp),
        icon,
    )?;
    app.kb.init(&app.db, "guest")?;
    app.kb.start_import(entries(21)?, mock_docs);
    assert!(app.maintenance_busy());
    app.nav.screen = Screen::Settings;
    let mut ctx = cpui::Context::new(theme(false));
    let mut target = cpui::Offscreen::new(900., 575., 1.)?;
    let start = std::time::Instant::now();
    while app.maintenance_busy() && start.elapsed().as_secs() < 5 {
        ctx.frame(&mut target, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.maintenance_busy());
    assert_eq!(app.db.documents("guest")?.len(), 21);
    app.kb.writer.body = "guest draft".into();
    app.kb.start_import(entries(42)?, mock_docs);
    let id = app.session.accounts.reserve()?;
    app.session.accounts.save(
        id,
        backend::accounts::Identity {
            uid: "123456".into(),
            name: "模拟账号".into(),
        },
    )?;
    app.identity_changed()?;
    assert!(!app.maintenance_busy());
    assert!(app.kb.writer.body.is_empty());
    assert!(app.db.documents("123456")?.is_empty());
    assert_eq!(app.db.documents("guest")?.len(), 21);
    Ok(())
}
