use super::*;
#[test]
fn v2_kb_window() -> Result<()> {
    let tmp = std::env::temp_dir().join(format!("kb-render-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let mut db = Store::open(":memory:")?;
    let d = Document::note("任务资料", "蒙德", "安柏赠送风之翼。\n安柏赠送风之翼！");
    db.stage_docs("guest", std::slice::from_ref(&d))?;
    db.review(
        "guest",
        &d.key(),
        1,
        &Policy {
            active: true,
            remote: true,
            ..Default::default()
        },
    )?;
    let p: store::Page = serde_json::from_value(
        serde_json::json!({"bv":"BV1pjmDznE1N","title":"剧情讨论","gate":false,"rows":[{"id":"11","uid":"23","name":"用户","body":"安柏送了什么？","root":"","parent":"","time":"今天","likes":1}]}),
    )?;
    db.merge(&p, &mut Default::default())?;
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../assets/icon.png"))?;
    let mut app = Library::new(db, backend::services::storage::Storage::under(&tmp), icon)?;
    app.nav.screen = Screen::Knowledge;
    app.kb.attach(&app.db, "guest", &p.bv, "11")?;
    app.kb.pick_role(&app.db, -1)?;
    app.kb.writer.origin = Some(app.kb.personas.current().stamp());
    app.kb.writer.body = "看这段任务对白，安柏送的是风之翼。".into();
    app.kb.lookup.query = "安柏送了什么？".into();
    if std::env::var_os("KB_FUSION_RENDER").is_some() {
        app.kb.lookup.mode = Mode::Fusion;
    } else if std::env::var_os("KB_SEMANTIC_RENDER").is_some() {
        app.kb.lookup.mode = Mode::Semantic;
    }
    app.kb.find(&app.db);
    app.kb.lookup.poll();
    assert_eq!(app.kb.lookup.visible().count(), 1);
    app.kb.writer.refs = app.kb.lookup.visible().map(|(h, _)| h.clone()).collect();
    app.kb.view(&app.db, app.kb.docs[0].clone())?;
    app.kb.quests.catalog = catalog(
        serde_json::json!({"quests":[{"id":354,"title":"随风而来的骑士","category":"魔神任务","chapter_title":"捕风的异乡人","lines":33,"status":"has_dialogue"}],"parts":{"354":234}}),
    )?;
    let tree = if let Some(folder) = std::env::var_os("GI_EBOOK_SAMPLE") {
        serde_json::from_slice(&std::fs::read(PathBuf::from(folder).join("tree.json"))?)?
    } else {
        serde_json::json!({"sha":"a".repeat(40),"truncated":false,"tree":[{"sha":"b".repeat(40),"type":"blob","mode":"100644","path":"characters/1.0-蒙德-安柏.md","size":14013}]})
    };
    app.kb.books.replace(materials::directory(tree)?);
    app.kb.books.selected = app
        .kb
        .books
        .entries
        .iter()
        .map(|e| e.path.clone())
        .collect();
    for i in 1..=56 {
        let mut q = app.kb.quests.catalog[0].clone();
        q.id += i;
        q.title = format!("剧情测试 · 第 {i} 段");
        if i > 40 {
            q.category = "传说任务".into();
        }
        app.kb.quests.catalog.push(q);
    }
    app.kb.quests.selected = app.kb.quests.catalog.iter().map(|q| q.id).collect();
    let mut pending = Vec::new();
    for title in [
        "蒙德 · 城邦笔记",
        "蒙德 · 风之翼",
        "蒙德 · 西风骑士团",
        "蒙德 · 风起地",
        "蒙德 · 侦察骑士",
        "蒙德 · 初遇安柏",
    ] {
        pending.push(Document::note(
            title,
            "剧情片段",
            "一份用于核对审核界面的本机测试资料。",
        ));
    }
    app.db.stage_docs("guest", &pending)?;
    let title = "蒙德 · 任务笔记";
    app.db.stage_docs(
        "guest",
        &[Document::note(
            title,
            "线索",
            "抵达城门。\n向导在广场附近。",
        )],
    )?;
    app.db.review(
        "guest",
        &format!("note:{title}"),
        1,
        &Policy {
            active: true,
            ..Default::default()
        },
    )?;
    app.db.stage_docs(
        "guest",
        &[
            Document::note(title, "线索", "抵达城门。\n向导在城门附近。"),
            Document::note(
                title,
                "线索",
                "抵达城门。\n向导在城门右侧。\n交谈后获得下一条线索。",
            ),
        ],
    )?;
    let glider = Document::note("滑翔指引", "动作", "装备风之翼后，可以在空中展开双翼滑翔。");
    app.db.stage_docs("guest", std::slice::from_ref(&glider))?;
    app.db.review(
        "guest",
        &glider.key(),
        1,
        &Policy {
            active: true,
            remote: true,
            ..Default::default()
        },
    )?;
    app.kb.docs = app.db.documents("guest")?;
    app.kb.view(&app.db, app.kb.docs[0].clone())?;
    app.kb.notice.clear();
    app.kb.local.format = 2;
    for (dark, width, height) in [(false, 1240, 780), (true, 900, 575)] {
        let mut target = cpui::Offscreen::new(width as f32, height as f32, 1.)?;
        for tab in 0..=13 {
            app.nav.screen = if tab == 10 {
                Screen::Settings
            } else {
                Screen::Knowledge
            };
            app.nav.tab = 3;
            let mut ctx = cpui::Context::new(theme(dark));
            app.kb.tab = if tab >= 7 { 1 } else { tab.min(5) };
            if tab >= 11 {
                app.kb.tab = 6;
                app.report.url = "http://localhost:8080/v1/chat/completions".into();
                app.report.model = "local".into();
                app.report.deepseek = false;
                app.kb.qa.example(&app.db, &app.report, tab)?;
            }
            app.kb.review.history = None;
            if (8..=9).contains(&tab) {
                app.kb.open_history(&app.db)?;
                let h = app.kb.review.history.as_mut().unwrap();
                assert_eq!(h.data.chosen(), 2);
                h.confirming = tab == 9;
            }
            app.kb.bulk.test_preview(&app.kb.docs, tab == 7);
            app.kb.personas.test_edit(tab == 6);
            for _ in 0..3 {
                ctx.frame(&mut target, &mut app);
            }
            let snap = target.snapshot();
            assert_eq!(snap.pixels.len(), (width * height) as usize);
            if let Some(out) = std::env::var_os("KB_RENDER") {
                let pixels: Vec<u8> = snap
                    .pixels
                    .iter()
                    .flat_map(|p| {
                        let [_, r, g, b] = p.to_be_bytes();
                        [r, g, b]
                    })
                    .collect();
                image::save_buffer(
                    PathBuf::from(out).join(format!("kb-{tab}-{width}.png")),
                    &pixels,
                    width,
                    height,
                    image::ColorType::Rgb8,
                )?;
            }
        }
    }
    Ok(())
}

#[test]
fn knowledge_search_discards_stale_results_and_expands_duplicates() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let d = Document::note(
        "检索测试",
        "",
        "安柏送来礼物。\n安柏送来礼物！\n旅行者抵达。",
    );
    db.stage_docs("guest", std::slice::from_ref(&d))?;
    db.review(
        "guest",
        &d.key(),
        1,
        &Policy {
            active: true,
            ..Default::default()
        },
    )?;
    let mut ws = Workspace::default();
    ws.init(&db, "guest")?;
    ws.lookup.query = "旅行者".into();
    ws.find(&db);
    ws.stop_search();
    ws.lookup.poll();
    assert!(ws.lookup.hits.is_empty());
    ws.lookup.query = "安柏".into();
    ws.find(&db);
    ws.lookup.poll();
    assert_eq!(ws.lookup.visible().count(), 1);
    ws.lookup.show_repeats = true;
    assert_eq!(ws.lookup.visible().count(), 2);
    ws.lookup.focus = Some(ws.lookup.hits[0].hit.clone());
    ws.lookup.query = "词".repeat(257);
    ws.find(&db);
    ws.lookup.poll();
    assert!(!ws.lookup.feedback.is_empty() && ws.lookup.visible().next().is_none());
    ws.lookup.query = "安柏".into();
    ws.find(&db);
    ws.init(&db, "22")?;
    ws.lookup.poll();
    assert!(ws.lookup.hits.is_empty() && ws.lookup.query.is_empty());
    Ok(())
}
