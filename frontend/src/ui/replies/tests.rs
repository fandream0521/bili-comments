use super::*;
#[test]
fn v2_mention_window() -> Result<()> {
    let tmp = std::env::temp_dir().join(format!(
        "mention-render-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut db = Store::open(":memory:")?;
    let p: store::Page = serde_json::from_value(
        serde_json::json!({"bv":"BV1pjmDznE1N","title":"蒙德初遇 · 风之翼的来历","gate":false,"rows":[
        {"id":"11","uid":"42","name":"旅行笔记","body":"@云上旅行者 安柏送的礼物是风之翼吗？","root":"","parent":"","time":"2026-12-25 13:00","likes":1},
        {"id":"12","uid":"43","name":"南风","body":"@云上旅行者 有对应的任务对白吗？","root":"11","parent":"11","time":"2026-12-25 13:03","likes":2},
        {"id":"13","uid":"44","name":"小风","body":"这是哪段任务？","root":"","parent":"","time":"2026-12-25 13:20","likes":1}]}),
    )?;
    db.merge(&p, &mut Default::default())?;
    let uid = "1234567890";
    let name = "云上旅行者";
    db.save_reply(
        uid,
        (&p.bv, "13"),
        "我找到了这段对白。",
        &[],
        &backend::reply::version(&backend::reply::context(&db, &p.bv, "13")?.0),
        Some(&store::roles::Role::presets()[1].stamp()),
    )?;
    db.scan_candidates(uid, name)?;
    db.save_rules(
        uid,
        &Rules {
            simulate: true,
            ..Default::default()
        },
    )?;
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../assets/icon.png"))?;
    let mut app = Library::new(db, backend::services::storage::Storage::under(&tmp), icon)?;
    let id = app.session.accounts.reserve()?;
    app.session.accounts.save(
        id,
        backend::accounts::Identity {
            uid: uid.into(),
            name: name.into(),
        },
    )?;
    for (dark, width, height) in [(false, 1240, 780), (true, 900, 575)] {
        let mut target = cpui::Offscreen::new(width as f32, height as f32, 1.)?;
        for tab in [0, 1, 3, 5, 6, 7] {
            app.nav.screen = if tab == 5 {
                Screen::Settings
            } else {
                Screen::Replies
            };
            app.nav.tab = 5;
            app.replies.tab = match tab {
                5 => 3,
                7 => 1,
                _ => tab,
            };
            app.replies.case = if tab == 5 { 9 } else { 0 };
            app.replies.dirty = true;
            app.replies.load(&app.db, uid, name)?;
            if tab == 6 {
                app.replies.trial = 1;
                app.replies.outcome = Some(send::rehearse(1)?);
            }
            if tab == 7 {
                app.session.editor = Some(Composer::new(
                    &app.db,
                    app.db.check_draft(uid, &p.bv, "13")?,
                    name.to_owned(),
                )?);
            }
            let mut ctx = cpui::Context::new(theme(dark));
            for _ in 0..3 {
                ctx.frame(&mut target, &mut app);
            }
            app.session.editor = None;
            if tab == 0 {
                assert_eq!(app.replies.count, 2);
                assert_eq!(app.replies.rows[0].parent.as_ref().unwrap().item.id, "11");
            }
            if tab == 1 {
                assert_eq!(app.replies.count, 1);
            }
            assert!(app.error.is_empty());
            if let Some(out) = std::env::var_os("REPLY_RENDER") {
                let pixels: Vec<u8> = target
                    .snapshot()
                    .pixels
                    .iter()
                    .flat_map(|p| {
                        let [_, r, g, b] = p.to_be_bytes();
                        [r, g, b]
                    })
                    .collect();
                image::save_buffer(
                    PathBuf::from(out).join(format!("reply-{tab}-{width}.png")),
                    &pixels,
                    width,
                    height,
                    image::ColorType::Rgb8,
                )?;
            }
        }
    }
    app.replies.load(&app.db, "guest", "")?;
    assert!(!app.replies.form.data.simulate && app.replies.rows.is_empty());
    Ok(())
}
