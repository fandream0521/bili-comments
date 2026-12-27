use super::*;
use anyhow::Result;
use std::time::Instant;

fn settle(app: &mut Library) -> Result<()> {
    let begin = Instant::now();
    while app.comments_view.pending.is_some() {
        app.poll_comments()?;
        anyhow::ensure!(begin.elapsed().as_secs() < 10, "评论加载超时");
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

#[test]
fn paged_feed_navigation_and_cancelled_filters() -> Result<()> {
    let root = std::env::temp_dir().join(format!(
        "feed-ui-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&root)?;
    let mut db = Store::open(root.join("comments.db"))?;
    let bv = "BV0000000001";
    let mut rows = vec![];
    for i in 1..=51 {
        let id = (i * 10).to_string();
        for j in 0..3 {
            let parent = if j == 0 {
                String::new()
            } else {
                (i * 10 + j - 1).to_string()
            };
            let name = ["望远镜", "夜行者", "星图"][j];
            let body = [
                "这段画面在哪里拍的？",
                "看起来像是山顶的观景台。",
                "视频简介里有路线。",
            ][j];
            rows.push(serde_json::json!({
                "id": (i*10+j).to_string(), "name": name, "uid": (42+j).to_string(),
                "body": format!("{body} 第 {i} 组"), "root": if j==0 {""} else {&id},
                "parent":parent,"time":"2026-12-25 11:20","likes":i
            }));
        }
    }
    let page: store::Page = serde_json::from_value(
        serde_json::json!({"bv":bv,"title":"在城市边缘看星空","total":153,"gate":false,"rows":rows}),
    )?;
    db.merge(&page, &mut Default::default())?;
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../assets/icon.png"))?;
    let mut app = Library::new(db, Storage::under(&root), icon)?;
    for uid in ["42", "43", "44", ""] {
        app.comments_view.filters.uid = uid.into();
        app.apply();
    }
    settle(&mut app)?;
    assert_eq!(app.comments_view.rows.len(), 60);
    assert_eq!(app.comments_view.sample.len(), 100);
    assert_eq!(app.comments_view.total, 153);
    app.comments_view.feed.folds.all(false);
    app.change_page(1);
    settle(&mut app)?;
    let key = app.comments_view.feed.groups[0].key.clone();
    assert_eq!(app.comments_view.feed.folds.visible(&key, 2), 0);
    app.comments_view.feed.folds.all(true);
    app.comments_view.selected = Some(app.comments_view.feed.groups[0].replies[1]);
    app.comments_view.show_detail = true;
    let focus = app.comments_view.selected_key();
    app.follow(Link::Evidence(bv.into(), "112".into(), "110".into()))?;
    settle(&mut app)?;
    assert_eq!(app.comments_view.rows.len(), 3);
    assert_eq!(app.comments_view.selected_key().unwrap().1, "112");
    assert_eq!(app.comments_view.parent.as_ref().unwrap().item.id, "111");
    app.back()?;
    settle(&mut app)?;
    assert_eq!(app.comments_view.feed.page, 1);
    assert_eq!(app.comments_view.selected_key(), focus);
    assert!(app.comments_view.show_detail);
    app.comments_view.show_detail = false;
    let hit = backend::search::Hit {
        bv: bv.into(),
        title: page.title.clone(),
        ..Default::default()
    };
    app.db.enqueue(None, std::slice::from_ref(&hit))?;
    app.db
        .end_attempt(app.db.begin_attempt(None, &hit)?, "失败", "加载超时")?;
    app.reload_queue()?;
    let attempt = app.db.begin_attempt(None, &hit)?;
    app.db.snapshot_metrics(
        attempt,
        &store::audit::Metrics {
            read: 153,
            added: 23,
            elapsed: 3200,
            ..Default::default()
        },
    )?;
    app.db.end_attempt(attempt, "已完成", "已收录")?;
    for (screen, tab) in [
        (Screen::Comments, 0),
        (Screen::Tasks, 0),
        (Screen::Tasks, 5),
        (Screen::Users, 0),
        (Screen::Users, 1),
        (Screen::Users, 2),
        (Screen::Settings, 0),
        (Screen::Settings, 1),
        (Screen::Settings, 2),
        (Screen::Settings, 5),
        (Screen::Settings, 4),
        (Screen::Settings, 3),
    ] {
        app.nav.tab = tab;
        app.tasks.tab = tab;
        app.data.reset();
        app.switch_screen(screen);
        if screen == Screen::Settings && tab == 0 {
            for name in ["星图", "夜行者", "山顶观景台的望远镜"] {
                let id = app.session.accounts.reserve()?;
                app.session.accounts.save(
                    id,
                    backend::accounts::Identity {
                        name: name.into(),
                        uid: (10000 + id).to_string(),
                    },
                )?;
            }
            for (index, (title, state, note)) in [
                ("山顶的日出", "已完成", "读取 120 条，新增 36 条"),
                ("城市夜景", "已暂停", "已保存进度"),
                ("夜间的山路", "已完成", "读取 83 条，新增 22 条"),
                ("在城市边缘看星空", "已完成", "读取 153 条，新增 12 条"),
            ]
            .into_iter()
            .enumerate()
            {
                let item = backend::search::Hit {
                    bv: format!("BV{:010}", index + 3),
                    title: title.into(),
                    ..Default::default()
                };
                let uid = app
                    .session
                    .accounts
                    .current()
                    .unwrap()
                    .identity
                    .uid
                    .as_str();
                app.db
                    .end_attempt(app.db.begin_attempt(Some(uid), &item)?, state, note)?;
            }
            app.identity_changed()?;
            settle(&mut app)?;
        }
        if screen == Screen::Users && tab == 1 {
            let mut extra: store::Page = serde_json::from_value(serde_json::json!({
                "bv":"BV0000000002","title":"另一段观景台记录","gate":false,"rows":[]
            }))?;
            extra.rows = page.rows.clone();
            app.db.merge(&extra, &mut Default::default())?;
            app.follow(Link::Profile("43".into()))?;
            app.users.test_profile_page(false);
        } else if screen == Screen::Users && tab == 2 {
            app.follow(Link::Author("43".into(), bv.into(), 0))?;
            app.users.test_profile_page(true);
        }
        for (dark, w, h) in [
            (true, 900, 575),
            (false, 1240, 780),
            (true, 1240, 780),
            (false, 900, 575),
            (false, 1920, 1080),
            (true, 1360, 768),
            (true, 1920, 1080),
        ] {
            if w >= 1360 && screen != Screen::Settings {
                continue;
            }
            let mut target = cpui::Offscreen::new(w as f32, h as f32, 1.)?;
            let mut ctx = cpui::Context::new(theme(dark));
            let start = Instant::now();
            for frame in 0.. {
                std::thread::sleep(Duration::from_millis(3));
                ctx.frame(&mut target, &mut app);
                if frame >= 4 && (screen != Screen::Users || !app.users.waiting_for_profile()) {
                    break;
                }
                anyhow::ensure!(start.elapsed().as_secs() < 10, "个人详情加载超时");
            }
            assert!(app.error.is_empty(), "{}", app.error);
            if screen == Screen::Users && tab > 0 {
                app.users.assert_profile_page(tab == 2);
            }
            if let Some(dir) = std::env::var_os("FEED_RENDER")
                && dark == (w == 900 || w == 1360)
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
                    PathBuf::from(dir).join(format!("{screen:?}-{tab}-{w}.png")),
                    &pixels,
                    w,
                    h,
                    image::ColorType::Rgb8,
                )?;
            }
        }
        if screen == Screen::Users && tab > 0 {
            app.follow(Link::Evidence(bv.into(), "112".into(), "110".into()))?;
            settle(&mut app)?;
            assert_eq!(app.comments_view.selected_key().unwrap().1, "112");
            app.back()?;
            settle(&mut app)?;
            let mut target = cpui::Offscreen::new(900., 575., 1.)?;
            let mut ctx = cpui::Context::new(theme(false));
            let start = Instant::now();
            loop {
                ctx.frame(&mut target, &mut app);
                if !app.users.waiting_for_profile() {
                    break;
                }
                anyhow::ensure!(start.elapsed().as_secs() < 10, "个人详情恢复超时");
                std::thread::sleep(Duration::from_millis(3));
            }
            app.users.assert_profile_page(tab == 2);
        }
    }
    drop(app);
    for _ in 0..100 {
        if std::fs::remove_dir_all(&root).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("临时库未释放")
}
