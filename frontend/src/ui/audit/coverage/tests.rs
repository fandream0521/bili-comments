use super::*;
use anyhow::Result;

#[test]
fn coverage_selection_and_offscreen_layout() -> Result<()> {
    let temp = std::env::temp_dir().join(format!(
        "coverage-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut db = Store::open(":memory:")?;
    for i in 1..=65 {
        let (title, total, gate) = match i {
            65 => ("逐帧看动画里的光影变化", Some(100), false),
            64 => ("怎样读懂一张星图", Some(200), true),
            63 => ("大海深处的声音", None, false),
            62 => ("去公园观察鸟类的周末", Some(1), false),
            _ => ("城市影像日记", Some(50), false),
        };
        let p: store::Page = serde_json::from_value(
            serde_json::json!({"bv":format!("BV{i:010}"),"title":format!("{title} · 第 {i} 期"),"gate":gate,"total":total,
          "rows":[{"id":"1","uid":"1","name":"测试用户","body":"评论","time":"2026-12-25 11:20","parent":"","root":"","likes":3}]}),
        )?;
        db.merge(&p, &mut Default::default())?;
    }
    db.enqueue(
        None,
        &[backend::search::Hit {
            bv: "BV0000000063".into(),
            title: "已在队列".into(),
            ..Default::default()
        }],
    )?;
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../../assets/icon.png"))?;
    let mut app = Library::new(db, Storage::under(&temp), icon)?;
    app.nav.screen = Screen::Tasks;
    app.tasks.tab = 4;
    app.tasks.dirty = true;
    let panel = &mut app.ledger.quality;
    panel.replace(app.db.quality(None)?);
    assert_eq!(panel.available, 62);
    panel.select_all(true);
    panel.page = 2;
    assert_eq!(panel.choice.len(), 62);
    panel.change(Filter::Replies);
    assert!(panel.choice.is_empty() && panel.visible.is_empty());
    assert_eq!(panel.page, 0);
    panel.change(Filter::All);
    panel.select_all(true);
    panel.choice.remove("BV0000000001");
    for (dark, width, height) in [
        (true, 1240, 780),
        (false, 900, 575),
        (false, 1240, 780),
        (true, 900, 575),
    ] {
        let mut target = cpui::Offscreen::new(width as f32, height as f32, 1.)?;
        let mut ctx = cpui::Context::new(theme(dark));
        for _ in 0..3 {
            ctx.frame(&mut target, &mut app);
        }
        assert!(app.error.is_empty(), "{}", app.error);
        assert_eq!(app.ledger.quality.choice.len(), 61);
        if let Some(out) = std::env::var_os("COVERAGE_RENDER")
            && (dark == (width == 900))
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
                PathBuf::from(out).join(format!("coverage-{width}.png")),
                &pixels,
                width,
                height,
                image::ColorType::Rgb8,
            )?;
        }
    }
    app.queue_quality_selection()?;
    assert_eq!(app.collection.queued.len(), 62);
    assert!(!app.ledger.selected.contains("BV0000000063"));
    assert!(!app.ledger.selected.contains("BV0000000001"));
    assert_eq!(app.ledger.selected.len(), 61);
    assert!(!app.batch.running());
    assert!(app.db.queue(Some("42"))?.is_empty());
    let id = app.session.accounts.reserve()?;
    app.session.accounts.save(
        id,
        backend::accounts::Identity {
            uid: "42".into(),
            name: "测试用户".into(),
        },
    )?;
    app.identity_changed()?;
    assert!(app.ledger.quality.choice.is_empty() && app.ledger.selected.is_empty());
    assert!(app.collection.queued.is_empty());
    assert_eq!(app.db.queue(None)?.len(), 62);
    drop(app);
    std::fs::remove_dir_all(temp)?;
    Ok(())
}
