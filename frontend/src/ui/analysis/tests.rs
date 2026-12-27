use super::*;
use anyhow::Result;

#[test]
fn analysis_review_and_identity_reset() -> Result<()> {
    let root = std::env::temp_dir().join(format!(
        "report-ui-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&root)?;
    let mut db = Store::open(root.join("comments.db"))?;
    let bv = "BV0000000001";
    let rows = (1..=15)
        .map(|i| {
            let body = match i {
                15 => "回复 @示例 ：这里的星空很漂亮。",
                14 => "请问怎么预约？",
                13 => "  ",
                _ => "从山脚步行到观景台要多久？",
            };
            serde_json::json!({"id":i.to_string(),"name":"测试昵称","uid":"42567","body":body,
            "time":"2026-01-01","likes":i,"root":"","parent":""})
        })
        .collect::<Vec<_>>();
    let page = serde_json::from_value(
        serde_json::json!({"bv":bv,"title":"夜晚的观景台","total":15,"gate":false,"rows":rows}),
    )?;
    db.merge(&page, &mut Default::default())?;
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../assets/icon.png"))?;
    let mut app = Library::new(db, Storage::under(&root), icon)?;
    app.apply();
    let start = std::time::Instant::now();
    while app.comments_view.pending.is_some() {
        app.poll_comments()?;
        anyhow::ensure!(start.elapsed().as_secs() < 10, "评论加载超时");
        std::thread::sleep(Duration::from_millis(3));
    }
    let v = &app.comments_view;
    let mut preview = Preview::new(&v.sample, caption(v), v.scope());
    assert_eq!(preview.included.len(), 15);
    assert!(!preview.included[2]);
    preview.included[1] = false;
    let selected = preview.selected();
    let input: serde_json::Value = serde_json::from_str(&ai::input(&selected))?;
    assert_eq!(
        input[0],
        serde_json::json!({"编号":1,"正文":"这里的星空很漂亮。"})
    );
    assert_eq!(
        input[1],
        serde_json::json!({"编号":2,"正文":"从山脚步行到观景台要多久？"})
    );
    assert_eq!(input.as_array().unwrap().len(), 13);
    let report = Report::new(
        "观点与分歧 · 测试模型".into(),
        caption(v),
        "观景体验受到好评 [1]，部分访客关心步行时间 [2]。".into(),
        &selected,
    );
    let owner = app.knowledge_owner();
    app.db.save_report(&owner, &report)?;
    app.report = Analysis {
        open: true,
        remote: true,
        deepseek: true,
        url: service::DEEPSEEK_URL.into(),
        model: service::FLASH.into(),
        ..Default::default()
    };
    app.report.work.preview = Some(preview);
    app.report.work.result = Some(report);
    app.report.work.archive.reload(&app.db, &owner);
    for (name, panel) in [
        ("config", Panel::Setup),
        ("setup", Panel::Setup),
        ("review", Panel::Review),
        ("result", Panel::Result),
        ("history", Panel::Saved),
    ] {
        app.nav.screen = if name == "config" {
            Screen::Settings
        } else {
            Screen::Comments
        };
        app.nav.tab = 1;
        app.report.work.panel = panel;
        for (dark, w, h) in [
            (true, 900, 575),
            (false, 1240, 780),
            (true, 1240, 780),
            (false, 900, 575),
        ] {
            let mut target = cpui::Offscreen::new(w as f32, h as f32, 1.)?;
            let mut ctx = cpui::Context::new(theme(dark));
            for _ in 0..5 {
                ctx.frame(&mut target, &mut app);
            }
            assert!(app.error.is_empty(), "{}", app.error);
            assert!(app.report.work.panel == panel);
            if let Some(dir) = std::env::var_os("FEED_RENDER")
                && dark == (w == 900)
            {
                let pixels: Vec<_> = target
                    .snapshot()
                    .pixels
                    .iter()
                    .flat_map(|p| {
                        let [_, r, g, b] = p.to_be_bytes();
                        [r, g, b]
                    })
                    .collect();
                image::save_buffer(
                    PathBuf::from(dir).join(format!("ai-{name}-{w}.png")),
                    &pixels,
                    w,
                    h,
                    image::ColorType::Rgb8,
                )?;
            }
        }
    }
    app.report.work.pending = Some(Report::default());
    app.report.work.panel = Panel::Running;
    app.report.task = Some(Task::ready(Err(anyhow::anyhow!("模拟连接中断"))));
    app.report.poll();
    assert!(app.report.work.panel == Panel::Review);
    let retained = app.report.work.preview.as_ref().unwrap().selected();
    assert_eq!(ai::input(&retained), ai::input(&selected));
    assert!(app.report.task.is_none());
    app.comments_view.filters.uid = "1".into();
    app.apply();
    let mut target = cpui::Offscreen::new(900., 575., 1.)?;
    cpui::Context::new(theme(false)).frame(&mut target, &mut app);
    assert!(app.report.work.preview.is_none());
    app.report.work.pending = app.report.work.result.take();
    app.report.task = Some(Task::ready(Ok("旧账号任务".into())));
    app.report.key = "临时配置".into();
    app.identity_changed()?;
    app.report.poll();
    assert!(
        app.report.key.is_empty()
            && app.report.task.is_none()
            && app.report.work.result.is_none()
            && app.report.work.pending.is_none()
    );
    drop(app);
    for _ in 0..100 {
        if std::fs::remove_dir_all(&root).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("临时库未释放")
}
