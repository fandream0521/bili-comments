use crate::ai;
use crate::store::*;

fn sample(bv: &str) -> Page {
    serde_json::from_value(serde_json::json!({
        "bv":bv,"title":"示例","total":11805,"gate":true,"rows":[
        {"id":"11","uid":"23","name":"同名","body":"第一条","root":"","parent":"","time":"今天","likes":1},
        {"id":"12","uid":"24","name":"同名","body":"=公式","root":"11","parent":"99","time":"昨天","likes":2}
    ]})).unwrap()
}
#[test]
fn attempt_history_keeps_failed_queue_and_finishes_only_its_own_account() {
    let mut db = Store::open(":memory:").unwrap();
    let mut p = sample("BV1pjmDznE1N");
    let hit = crate::search::Hit {
        bv: p.bv.clone(),
        ..Default::default()
    };
    let uid = Some("12");
    for who in [None, uid] {
        db.enqueue(who, std::slice::from_ref(&hit)).unwrap();
    }
    let fail = db.begin_attempt(uid, &hit).unwrap();
    db.end_attempt(fail, "失败", "离线").unwrap();
    assert_eq!(db.queue(uid).unwrap().len(), 1);
    assert!(db.history(None).unwrap().is_empty());
    p.checkpoint.attempt = db.begin_attempt(uid, &hit).unwrap();
    db.save(&p).unwrap();
    let info = &db.video_info().unwrap()[&p.bv];
    assert_eq!(info.count, 2);
    assert!(!info.last.is_empty());
    db.end_attempt(p.checkpoint.attempt, "已完成", "成功")
        .unwrap();
    assert!(db.queue(uid).unwrap().is_empty());
    assert_eq!(db.queue(None).unwrap().len(), 1);
    let h = db.history(uid).unwrap();
    assert_eq!(
        (h[0].state.as_str(), h[1].state.as_str()),
        ("已完成", "失败")
    );
    assert_eq!(h[0].title, p.title);
}
#[test]
fn inputs() {
    assert_eq!(
        parse_bv(" https://www.bilibili.com/video/BV1tQmXzNE1k/?p=1 ").unwrap(),
        "BV1tQmXzNE1k"
    );
    assert!(parse_bv("BV123").is_err());
    assert!(parse_bv("https://other.example/video/BV1tQmXzNE1k").is_err());
}
#[test]
fn zero_or_login() {
    let mut p = sample("BV1tQmXzNE1k");
    assert!(p.status().contains("登录"));
    p.rows.clear();
    p.gate = false;
    assert!(p.status().contains("未读到"));
    p.total = Some(0);
    assert!(p.status().contains("统计为 0"));
}
#[test]
fn persistence() {
    let mut db = Store::open(":memory:").unwrap();
    let one = sample("BV1tQmXzNE1k");
    db.save(&one).unwrap();
    db.save(&one).unwrap();
    db.save(&sample("BV1GJ411x7h7")).unwrap();
    assert_eq!(db.list("", "", "").unwrap().len(), 4);
    assert_eq!(db.list("", "23", "").unwrap().len(), 2);
    let rows = db.list(&one.bv, "", "公式").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].item.parent, "99");
    assert_eq!(rows[0].item.root, "11");
    assert!(csv(&rows).contains("'=公式"));
    assert!(csv(&rows).contains("https://www.bilibili.com/video/"));
}
#[test]
fn users_group_by_uid_across_videos_and_resyncs() {
    let mut db = Store::open(":memory:").unwrap();
    assert!(db.users().unwrap().is_empty());
    let mut first = sample("BV1tQmXzNE1k");
    first.rows[0].time = "2026-01-01 12:00:00".into();
    let mut second = sample("BV1pjmDznE1N");
    second.rows[0].uid.clear();
    second.rows[1].uid = "23".into();
    second.rows[1].name = "新昵称".into();
    second.rows[1].time = "2026-01-03 11:00:00".into();
    db.save(&second).unwrap();
    db.save(&first).unwrap();
    first.rows[0].likes = 6;
    db.save(&first).unwrap();
    let users = db.users().unwrap();
    assert_eq!(users.len(), 2);
    let user = users.iter().find(|u| u.uid == "23").unwrap();
    assert_eq!(user.name, "新昵称");
    assert_eq!(
        (
            user.total,
            user.videos,
            user.roots,
            user.replies(),
            user.likes
        ),
        (2, 2, 1, 1, 8)
    );
    assert_eq!(user.first, first.rows[0].time);
    assert_eq!(user.last, second.rows[1].time);
    let rows = db.list("", &user.uid, "").unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.item.uid == "23"));
    assert_eq!(users.iter().find(|u| u.uid == "24").unwrap().total, 1);
}
#[test]
fn ai_scope() {
    let mut db = Store::open(":memory:").unwrap();
    db.save(&sample("BV1tQmXzNE1k")).unwrap();
    let input = ai::input(&db.list("", "", "").unwrap());
    assert!(!input.contains("同名") && !input.contains("23") && !input.contains("BV1"));
    assert!(input.contains("第一条"));
}
#[test]
fn browser_profile_is_separate_from_database() {
    let db = std::path::Path::new("BiliComments/comments.db");
    let storage = crate::services::storage::Storage::under(db.parent().unwrap());
    assert_eq!(db, storage.database());
    let profile = storage.profiles();
    assert_eq!(profile.parent(), db.parent());
    assert_ne!(profile, db);
}
#[test]
fn duplicate_preview_keeps_counts() {
    let mut db = Store::open(":memory:").unwrap();
    let p = sample("BV1pjmDznE1N");
    assert_eq!(db.save(&p).unwrap(), 2);
    assert_eq!(db.save(&p).unwrap(), 0);
    assert_eq!(db.counts(&p.bv).unwrap(), (1, 1));
}
#[test]
fn resync_keeps_unseen_rows_updates_media_and_deduplicates() {
    let mut db = Store::open(":memory:").unwrap();
    let mut page = sample("BV1pjmDznE1N");
    db.save(&page).unwrap();
    let mut changes = Changes::default();
    page.rows.remove(0);
    page.rows[0].likes = 27;
    page.rows[0].body = "更新后的回复".into();
    page.rows[0].media.tags.push("热评".into());
    let mut fresh = page.rows[0].clone();
    fresh.id = "13".into();
    fresh.parent = "12".into();
    fresh.body = "新楼中楼".into();
    page.rows.push(fresh);
    assert!(db.merge(&page, &mut changes).unwrap());
    assert!(!db.merge(&page, &mut changes).unwrap());
    page.rows[0].likes += 1;
    page.rows[1].likes += 1;
    db.merge(&page, &mut changes).unwrap();
    assert_eq!((changes.added(), changes.updated()), (1, 1));
    assert_eq!(db.counts(&page.bv).unwrap(), (1, 2));
    let item = db.find(&page.bv, "12").unwrap().unwrap().item;
    assert_eq!(item.body, "更新后的回复");
    assert_eq!(item.likes, 28);
    assert_eq!(item.media.tags, ["热评"]);
    assert_eq!(db.find(&page.bv, "13").unwrap().unwrap().item.parent, "12");
    let mut again = Changes::default();
    page.rows[0].media.tags.clear();
    db.merge(&page, &mut again).unwrap();
    assert_eq!((again.added(), again.updated()), (0, 1));
    page.rows.clear();
    page.title.clear();
    db.merge(&page, &mut again).unwrap();
    assert_eq!(db.videos().unwrap()[0].title, "示例");
    assert_eq!(db.counts(&page.bv).unwrap(), (1, 2));
}
#[test]
fn overview_links_reply() {
    let mut db = Store::open(":memory:").unwrap();
    let page = sample("BV1pjmDznE1N");
    db.save(&page).unwrap();
    let videos = db.videos().unwrap();
    assert_eq!(videos[0].bv, page.bv);
    assert_eq!((videos[0].total, videos[0].gate), (Some(11805), true));
    assert_eq!(
        db.find(&page.bv, "11").unwrap().unwrap().item.body,
        "第一条"
    );
    assert!(db.find(&page.bv, "99").unwrap().is_none());
}
#[test]
#[ignore = "需要连接 B 站并安装 WebView2"]
fn background_video() {
    let dir = std::env::temp_dir().join(format!("bili-test-{}", std::process::id()));
    let job = crate::capture::start("BV1pjmDznE1N".into(), dir, None);
    let mut db = Store::open(":memory:").unwrap();
    while let Ok(msg) = job.rx.recv_timeout(std::time::Duration::from_secs(50)) {
        match msg.unwrap() {
            crate::capture::Update::Page(p) => {
                assert_eq!(p.bv, "BV1pjmDznE1N");
                db.save(&p).unwrap();
                println!(
                    "total={:?} guest={} counts={:?}",
                    p.total,
                    p.gate,
                    db.counts(&p.bv).unwrap()
                );
            }
            crate::capture::Update::Done(_) => break,
        }
    }
    assert!(db.counts("BV1pjmDznE1N").unwrap().0 > 0);
}
#[test]
#[ignore = "需要连接 B 站并安装 WebView2"]
fn signed_out_profile_is_not_a_login() {
    let dir = std::env::temp_dir().join(format!("bili-login-test-{}", std::process::id()));
    assert!(crate::login::check_guest(&dir).unwrap().is_none());
}
#[test]
fn account_restart_restores_selection_and_respects_guest() {
    use crate::accounts::*;
    let root = std::env::temp_dir().join(format!(
        "bili-accounts-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut a = Accounts::open(root.clone()).unwrap();
    let guest = a.profile();
    let first = a.reserve().unwrap();
    a.save(
        first,
        Identity {
            uid: "100".into(),
            name: "甲".into(),
        },
    )
    .unwrap();
    let first_path = a.profile();
    let second = a.reserve().unwrap();
    a.save(
        second,
        Identity {
            uid: "200".into(),
            name: "乙".into(),
        },
    )
    .unwrap();
    assert_ne!(a.profile(), first_path);
    assert_ne!(guest, first_path);
    a.select(Some(first)).unwrap();
    assert_eq!(a.profile(), first_path);
    drop(a);
    let mut a = Accounts::open(root.clone()).unwrap();
    assert_eq!(a.profile(), first_path);
    assert_eq!(a.current().unwrap().identity.uid, "100");
    a.select(None).unwrap();
    drop(a);
    let mut a = Accounts::open(root.clone()).unwrap();
    assert_eq!(a.profile(), guest);
    assert_eq!(a.saved.len(), 2);
    let renewed = a.reserve().unwrap();
    a.save(
        renewed,
        Identity {
            uid: "100".into(),
            name: "甲二".into(),
        },
    )
    .unwrap();
    assert_eq!(a.saved.len(), 2);
    assert!(a.select(Some(first)).is_err());
    let cancelled = a.reserve().unwrap();
    a.remove(cancelled).unwrap();
    drop(a);
    let mut a = Accounts::open(root.clone()).unwrap();
    assert_eq!(a.current().unwrap().id, renewed);
    assert_eq!(a.current().unwrap().identity.name, "甲二");
    a.remove(renewed).unwrap();
    drop(a);
    let a = Accounts::open(root).unwrap();
    assert_eq!(a.profile(), guest);
    assert_eq!(a.saved.len(), 1);
}

#[test]
fn threads_group_by_video_and_keep_nested_targets() {
    use crate::threads::*;
    let mut db = Store::open(":memory:").unwrap();
    let mut page = sample("BV1pjmDznE1N");
    page.rows[1].name = "路人".into();
    page.rows[1].time = "2026-01-01 10:00".into();
    let mut nested = page.rows[1].clone();
    nested.id = "13".into();
    nested.parent = "12".into();
    nested.time = "2026-01-01 10:01".into();
    page.rows.push(nested);
    db.save(&page).unwrap();
    db.save(&sample("BV1GJ411x7h7")).unwrap();
    let rows = db.list("", "", "").unwrap();
    let mut feed = Feed::default();
    feed.rebuild(&rows, &db).unwrap();
    assert_eq!(feed.groups.len(), 2);
    assert_eq!(feed.fold_controls(), (false, true));
    feed.folds.all(false);
    assert_eq!(feed.fold_controls(), (true, false));
    feed.folds.set(&feed.groups[0].key, true);
    assert_eq!(feed.fold_controls(), (true, true));
    let t = &feed.groups[0];
    assert_eq!(t.replies.len(), 2);
    assert_eq!(rows[t.main.unwrap()].item.id, "11");
    assert_eq!(rows[t.replies[0]].item.id, "12");
    assert_eq!(feed.targets[&t.replies[1]], "路人");
    assert!(!feed.targets.contains_key(&t.replies[0]));
    let hits = db.list(&page.bv, "", "13").unwrap();
    feed.rebuild(&hits, &db).unwrap();
    assert_eq!(feed.fold_controls(), (false, false));
    assert!(feed.groups[0].main.is_none());
    assert_eq!(feed.groups[0].replies.len(), 1);
    assert_eq!(feed.targets[&0], "路人");
}

#[test]
fn reply_preview_and_independent_folding() {
    use crate::threads::*;
    let mut fold = Folds::default();
    let a = ("a".into(), "11".into());
    let b = ("b".into(), "11".into());
    assert_eq!(fold.visible(&a, 19), 2);
    fold.set(&a, true);
    assert_eq!(fold.visible(&a, 19), 19);
    assert_eq!(fold.visible(&b, 19), 2);
    fold.set(&a, false);
    assert_eq!(fold.visible(&a, 19), 0);
    fold.all(true);
    assert_eq!(fold.visible(&a, 19), 19);
    assert_eq!(fold.visible(&b, 1), 1);
    fold.all(false);
    assert_eq!(fold.visible(&a, 19), 0);
    assert_eq!(fold.visible(&b, 19), 0);
}

#[test]
fn theme_preference_does_not_affect_comments() {
    let mut db = Store::open(":memory:").unwrap();
    assert!(!db.dark_mode().unwrap());
    db.save(&sample("BV1pjmDznE1N")).unwrap();
    for dark in [true, false, true] {
        db.set_dark_mode(dark).unwrap();
        assert_eq!(db.dark_mode().unwrap(), dark);
        assert_eq!(db.counts("").unwrap(), (1, 1));
    }
}

#[test]
fn media_backfill_keeps_text_and_comment_identity() {
    let mut db = Store::open(":memory:").unwrap();
    let mut page = sample("BV1pjmDznE1N");
    db.save(&page).unwrap();
    let m = Media {
        pictures: vec![
            "https://i0.hdslb.com/bfs/one.jpg".into(),
            "https://i1.hdslb.com/bfs/two.webp".into(),
        ],
        emotes: vec![Emote {
            name: "[doge]".into(),
            url: "https://i2.hdslb.com/bfs/emote/doge.png".into(),
        }],
        tags: vec!["置顶".into(), "#话题#".into()],
    };
    page.rows[0].media = m.clone();
    page.rows[1].media = m.clone();
    assert_eq!(db.save(&page).unwrap(), 0);
    assert_eq!(db.save(&page).unwrap(), 0);
    assert_eq!(db.counts("").unwrap(), (1, 1));
    let rows = db.list("", "", "").unwrap();
    assert!(rows.iter().all(|r| r.item.media == m));
    assert!(!ai::input(&rows).contains("hdslb"));
    assert_eq!(
        db.find(&page.bv, "11").unwrap().unwrap().item.body,
        "第一条"
    );
    page.rows[0].media = Media::default();
    db.save(&page).unwrap();
    assert_eq!(
        db.find(&page.bv, "11").unwrap().unwrap().item.media,
        Media::default()
    );
    assert_eq!(db.find(&page.bv, "12").unwrap().unwrap().item.media, m);
}

#[test]
#[ignore = "使用临时访客目录读取未入库视频，不写入正式评论库"]
fn uid_in_unsaved_video() {
    let bv = "BV1tQmXzNE1k";
    let target = std::env::var("BILI_TEST_UID").unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("bili-discovery-{}", std::process::id()));
    let db = Store::open(":memory:").unwrap();
    assert!(db.list("", &target, "").unwrap().is_empty());
    let job = crate::capture::start(bv.into(), dir, None);
    let mut seen = std::collections::HashSet::new();
    let mut matches = std::collections::HashMap::new();
    while let Ok(msg) = job.rx.recv_timeout(std::time::Duration::from_secs(50)) {
        match msg.unwrap() {
            crate::capture::Update::Page(page) => {
                assert_eq!(page.bv, bv);
                for c in page.rows {
                    seen.insert(c.id.clone());
                    if c.uid == target {
                        matches.insert(c.id, (page.title.clone(), c.body, c.root));
                    }
                }
                if page.gate && !seen.is_empty() {
                    println!("guest preview only, site total={:?}", page.total);
                }
            }
            crate::capture::Update::Done(_) => break,
        }
    }
    assert!(!seen.is_empty());
    assert!(db.videos().unwrap().is_empty());
    println!(
        "BV={bv} visible={} matches={} main={} replies={}",
        seen.len(),
        matches.len(),
        matches.values().filter(|c| c.2.is_empty()).count(),
        matches.values().filter(|c| !c.2.is_empty()).count()
    );
    if !target.is_empty() {
        assert!(!matches.is_empty(), "指定 UID 未出现在当前预览");
        assert!(matches.values().all(|c| !c.0.is_empty() && !c.1.is_empty()));
    }
}

#[test]
fn statistics_respect_scope_threads_and_distinct_people() {
    let mut db = Store::open(":memory:").unwrap();
    let now = crate::calendar::Date::new(2026, 12, 22).unwrap();
    assert_eq!(db.stats("", 0, now).unwrap().counts.posts, 0);
    let mut a = sample("BV1pjmDznE1N");
    a.rows[0].time = "2026-12-15 23:59:59".into();
    a.rows[1].time = "2026-12-16 00:00:00".into();
    db.save(&a).unwrap();
    let mut b = sample("BV1tQmXzNE1k");
    b.rows[0].time = "2026-12-22 19:00:00".into();
    b.rows[1].time = "2026-12-22 19:35:00".into();
    b.rows[1].uid.clear();
    b.rows[1].root = "900".into();
    db.save(&b).unwrap();
    let all = db.stats("", 0, now).unwrap();
    assert_eq!(
        (all.counts.posts, all.counts.replies, all.counts.likes),
        (4, 2, 6)
    );
    assert_eq!((all.counts.users, all.cross_video, all.unknown), (2, 1, 1));
    assert_eq!(all.frequency[1].posts, 2);
    assert_eq!(all.depth, [1, 1, 0, 0]);
    assert_eq!(all.heat[1][19], 2);
    assert_eq!(all.peak, Some((now, 2)));
    assert_eq!(all.videos[&a.bv].users, 2);
    assert_eq!(all.videos[&b.bv].users, 1);
    let week = db.stats("", 7, now).unwrap();
    assert_eq!(week.trend.len(), 7);
    assert_eq!(week.trend[0].counts.replies, 1);
    assert_eq!(week.trend[1].counts.posts, 0);
    assert_eq!(week.counts.posts, 3);
    assert_eq!(week.depth, [1, 0, 0, 0]);
    let one = db.stats(&a.bv, 0, now).unwrap();
    assert_eq!(one.threads, vec![("11".into(), "第一条".into(), 1)]);
    assert_eq!(one.cross_video, 0);
    assert_eq!(one.counts.posts, 2);
    let extended = db.stats(&a.bv, 90, now).unwrap();
    assert_eq!(extended.trend.len(), 30);
    assert_eq!(
        extended.trend.iter().map(|b| b.counts.posts).sum::<usize>(),
        2
    );
    assert_eq!(extended.trend.last().unwrap().end, now);
}

#[test]
fn statistics_count_busy_threads_without_inflating_root_denominator() {
    let mut db = Store::open(":memory:").unwrap();
    let now = crate::calendar::Date::new(2026, 12, 22).unwrap();
    let mut page = sample("BV1pjmDznE1N");
    page.rows[0].time = "2026-10-01 11:00:00".into();
    page.rows[1].time = "2026-12-22 11:00:00".into();
    for id in 13..22 {
        let mut reply = page.rows[1].clone();
        reply.id = id.to_string();
        page.rows.push(reply);
    }
    db.save(&page).unwrap();
    let week = db.stats("", 7, now).unwrap();
    assert_eq!((week.busy_threads, week.busy_replies), (1, 10));
    assert_eq!(week.depth, [0; 4]);
    assert_eq!(week.frequency[3].posts, 10);
    let all = db.stats("", 0, now).unwrap();
    assert_eq!(all.depth, [0, 0, 0, 1]);
}

#[test]
fn statistics_include_undated_records_only_in_all_time_totals() {
    let mut db = Store::open(":memory:").unwrap();
    let now = crate::calendar::Date::new(2026, 12, 22).unwrap();
    db.save(&sample("BV1pjmDznE1N")).unwrap();
    let all = db.stats("", 0, now).unwrap();
    assert!(all.trend.is_empty());
    assert_eq!(all.undated, 2);
    assert_eq!(all.counts.posts, 2);
    assert_eq!(db.stats("", 30, now).unwrap().counts.posts, 0);
}

#[test]
fn audit_versions_sources_and_atomicity() {
    let mut db = Store::open(":memory:").unwrap();
    let mut p = sample("BV1pjmDznE1N");
    db.save(&p).unwrap();
    let attempt = db
        .begin_attempt(
            Some("123"),
            &crate::search::Hit {
                bv: p.bv.clone(),
                ..Default::default()
            },
        )
        .unwrap();
    p.checkpoint.attempt = attempt;
    db.save(&p).unwrap();
    assert_eq!(db.sources(&p.bv, "11").unwrap().len(), 2);
    assert_eq!(db.revisions(&p.bv, "11", 0, 0).unwrap().len(), 1);
    p.rows[0].body = "新版".into();
    p.rows[0].likes += 2;
    p.rows[0].media.tags.push("热评".into());
    db.save(&p).unwrap();
    db.save(&sample("BV1tQmXzNE1k")).unwrap();
    let versions = db.revisions(&p.bv, "", attempt, 0).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].kind, "正文、点赞、媒体或标签");
    p.rows[0].likes = 6;
    p.rows[1].id = "bad".into();
    assert!(db.save(&p).is_err());
    let versions = db.revisions(&p.bv, "11", 0, 0).unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].likes, 3);
    db.snapshot_metrics(
        attempt,
        &audit::Metrics {
            gaps: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        db.quality(Some("123"))
            .unwrap()
            .iter()
            .find(|q| q.bv == p.bv)
            .unwrap()
            .state,
        "楼中楼未齐"
    );
    assert_eq!(db.quality(None).unwrap()[0].state, "游客预览");
}

#[test]
fn stats_previous_depth_overlap_and_targets() {
    let mut db = Store::open(":memory:").unwrap();
    let date = crate::calendar::Date::new(2026, 12, 22).unwrap();
    let mut p = sample("BV1pjmDznE1N");
    p.rows[1].parent.clear();
    p.rows[0].time = "2026-12-15 23:59:59".into();
    p.rows[1].time = "2026-12-16 00:00:00".into();
    db.save(&p).unwrap();
    p.bv = "BV1tQmXzNE1k".into();
    p.rows[0].uid = "56".into();
    p.rows[0].time = "2026-12-22 23:59:59".into();
    db.save(&p).unwrap();
    let s = db.stats("", 7, date).unwrap();
    assert_eq!(s.previous.unwrap().2, 1);
    assert_eq!(s.depth_summary, Some((1., 1.)));
    assert_eq!((s.overlap[0].2, s.overlap[0].3), (1, 2));
    assert_eq!(
        db.targets("24", "2026-12-16", "2026-12-17").unwrap()[&(p.bv.clone(), "12".into())].0,
        "56"
    );
    assert_eq!(
        db.list_in("", "", "", "2026-12-16", "2026-12-17")
            .unwrap()
            .len(),
        2
    );
    assert!(
        db.targets("24", "2026-12-17", "2026-12-18")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn history_pages_and_reply_limit() {
    let db = Store::open(":memory:").unwrap();
    let hit = crate::search::Hit {
        bv: "BV1pjmDznE1N".into(),
        ..Default::default()
    };
    for _ in 0..31 {
        let id = db.begin_attempt(None, &hit).unwrap();
        db.end_attempt(id, "失败", "").unwrap();
    }
    let (n, page) = db.history_page(None, 2, 1, 0).unwrap();
    assert_eq!((n, page.len(), page[0].id), (31, 1, 1));
    assert_eq!(db.history_page(None, 2, 0, 31).unwrap().0, 30);
    assert_eq!(db.history_page(None, 1, 0, 0).unwrap().0, 0);
    db.enqueue(None, &[hit]).unwrap();
    assert_eq!(db.history_page(None, 0, 0, 0).unwrap().1.len(), 1);
    let mut f = crate::threads::Folds::default();
    let k = ("BV".into(), "1".into());
    f.more(&k);
    assert_eq!(f.limit(&k), 100);
    f.all(false);
    assert_eq!(f.limit(&k), 50);
}

#[test]
fn ai_local_groups_with_evidence() {
    let mut db = Store::open(":memory:").unwrap();
    let mut p = sample("BV1pjmDznE1N");
    p.rows[0].body = "画面清晰，音乐很好听".into();
    p.rows[1].body = "画面清晰音乐很好听！".into();
    let mut third = p.rows[1].clone();
    third.body = "画面清晰音乐很好听啊".into();
    third.id = "30".into();
    p.rows.push(third);
    db.save(&p).unwrap();
    let rows = db.list("", "", "").unwrap();
    let result = ai::local(&rows);
    assert!(result.contains("2 条") && result.contains("重合 ") && result.contains("3 条"));
    assert_eq!(ai::citations(&result, 3).len(), 3);
}

#[test]
fn maintenance_backup_restore_delete_import_and_source() {
    let dir = std::env::temp_dir().join(format!(
        "BiliComments-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    {
        let mut db = Store::open(dir.join("test.sqlite")).unwrap();
        let mut p = sample("BV1pjmDznE1N");
        p.rows[0].media.tags.push("标签".into());
        db.save(&p).unwrap();
        db.integrity().unwrap();
        let backup = db.backup(&dir).unwrap();
        let file = db.exchange_export(&dir).unwrap();
        let mut copy = Store::open(":memory:").unwrap();
        assert_eq!(copy.exchange_import(&file).unwrap(), 2);
        assert_eq!(copy.exchange_import(&file).unwrap(), 0);
        assert_eq!(
            copy.list_source("", "", "", "", "", "导入").unwrap().len(),
            2
        );
        assert_eq!(
            copy.list_source("", "", "", "", "", "游客").unwrap().len(),
            0
        );
        assert_eq!(
            copy.find(&p.bv, "11").unwrap().unwrap().item.media.tags,
            ["标签"]
        );
        let bad = dir.join("bad.jsonl");
        let mut s = std::fs::read_to_string(&file).unwrap();
        s.push_str("[]");
        std::fs::write(&bad, s).unwrap();
        let mut other = Store::open(":memory:").unwrap();
        assert!(other.exchange_import(&bad).is_err());
        assert!(other.videos().unwrap().is_empty());
        db.set_block(Some(&policy::Block {
            bv: p.bv.clone(),
            reason: "测试暂停".into(),
        }))
        .unwrap();
        let (n, before) = db.remove_local(&dir, false, "23").unwrap();
        assert_eq!(n, 1);
        assert!(before.exists());
        assert!(db.revisions(&p.bv, "11", 0, 0).unwrap().is_empty());
        assert_eq!(db.list("", "", "").unwrap().len(), 1);
        assert!(db.restore(&dir, &bad).is_err());
        let wrong = dir.join("wrong.db");
        std::fs::write(&wrong, b"invalid").unwrap();
        assert!(db.restore(&dir, &wrong).is_err());
        assert_eq!(db.list("", "", "").unwrap().len(), 1);
        let undo = db.restore(&dir, &backup).unwrap();
        assert!(undo.exists());
        assert_eq!(db.list("", "", "").unwrap().len(), 2);
        assert!(db.blocked().unwrap().is_some());
        assert_eq!(db.revisions(&p.bv, "11", 0, 0).unwrap().len(), 1);
        db.remove_local(&dir, true, &p.bv).unwrap();
        assert!(db.videos().unwrap().is_empty());
        db.integrity().unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn diagnostic_trace_is_bounded_and_only_contains_response_metadata() {
    let trace = crate::browser::responses::Trace::default();
    for i in 0..24 {
        trace.push(i % 2 == 0, 200, i);
    }
    let log = trace.recent();
    assert_eq!(log.len(), 20);
    assert_eq!(log[0], "+4 ms   ·   主评论   ·   HTTP 200");
    assert!(log[19].contains("楼中楼"));
}

#[test]
fn v2_capabilities() {
    use crate::reply::Capabilities;
    assert!(!Capabilities::default().manual());
    let manual = Capabilities {
        read_target: true,
        reply: true,
        ..Default::default()
    };
    assert!(manual.manual() && !manual.automatic());
    let unverified = Capabilities {
        verify_result: true,
        unattended: true,
        ..manual
    };
    assert!(!unverified.automatic());
    assert!(
        Capabilities {
            explicit_mention: true,
            ..unverified
        }
        .automatic()
    );
}
#[test]
fn v2_kb_isolation_and_review() -> anyhow::Result<()> {
    use crate::knowledge::*;
    let mut db = Store::open(":memory:")?;
    let d = Document::note("规则", "报名", "线上截止");
    let id = d.key();
    assert_eq!(db.stage_docs("1", std::slice::from_ref(&d))?, 1);
    assert_eq!(db.stage_docs("1", &[d])?, 0);
    let search = |db: &Store, user: &str| db.lookup(user, "", "截止", "", false);
    assert!(search(&db, "1")?.is_empty());
    let mut policy = Policy {
        active: true,
        ..Default::default()
    };
    db.review("1", &id, 1, &policy)?;
    assert_eq!(search(&db, "1")?.len(), 1);
    assert!(search(&db, "2")?.is_empty());
    assert!(db.lookup("1", "", "截止", "", true)?.is_empty());
    policy.reader = "2".into();
    db.review("1", &id, 1, &policy)?;
    assert_eq!(search(&db, "2")?.len(), 1);
    policy.reader.clear();
    db.review("1", &id, 1, &policy)?;
    assert!(search(&db, "2")?.is_empty());
    db.stage_docs("1", &[Document::note("规则", "报名", "截止时间变更")])?;
    assert_eq!(search(&db, "1")?[0].line.body, "线上截止");
    assert!(db.review("1", &id, 1, &policy).is_err());
    db.review("1", &id, 2, &policy)?;
    assert_eq!(search(&db, "1")?[0].line.body, "截止时间变更");
    Ok(())
}
#[test]
fn v2_draft_ancestry() -> anyhow::Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut p = sample("BV1pjmDznE1N");
    db.save(&p)?;
    let (rows, ok) = crate::reply::context(&db, &p.bv, "12")?;
    assert!(!ok);
    assert_eq!(rows.len(), 2);
    let mut db = Store::open(":memory:")?;
    p.rows[1].parent = "11".into();
    db.save(&p)?;
    assert!(crate::reply::context(&db, &p.bv, "12")?.1);
    let mut db = Store::open(":memory:")?;
    p.rows[1].parent = "12".into();
    db.save(&p)?;
    assert!(!crate::reply::context(&db, &p.bv, "12")?.1);
    Ok(())
}

#[test]
fn v2_draft_lifecycle() -> anyhow::Result<()> {
    use crate::knowledge::*;
    let mut db = Store::open(":memory:")?;
    let bv = "BV1pjmDznE1N";
    let mut p = sample(bv);
    p.rows[1].parent = "11".into();
    p.rows[0].body = "讨论安柏的风之翼".into();
    p.rows[1].body = "回复 @某人：这个是什么？".into();
    db.save(&p)?;
    let d = Document::note("测试", "蒙德", "风之翼的来历");
    let mut policy = Policy {
        active: true,
        reader: "222".into(),
        bv: bv.into(),
        publish: true,
        ..Default::default()
    };
    let key = d.key();
    db.stage_docs("111", &[d])?;
    db.review("111", &key, 1, &policy)?;
    let (rows, complete) = crate::reply::context(&db, bv, "12")?;
    assert!(complete);
    let refs = db.suggest("222", &rows, "")?;
    assert_eq!(db.lookup("222", bv, "翼", "", false)?.len(), 1);
    assert_eq!(refs.len(), 1);
    assert!(
        db.lookup("222", "BV1tQmXzNE1k", "风之翼", "", false)?
            .is_empty()
    );
    assert!(
        db.lookup("222", bv, "风之翼", "其他章节", false)?
            .is_empty()
    );
    assert!(db.resolve("222", bv, &refs[0], 1, true)?.is_none());
    policy.remote = true;
    db.review("111", &key, 1, &policy)?;
    assert!(db.resolve("222", bv, &refs[0], 1, true)?.is_some());
    let payload =
        crate::reply::payload(&rows, &refs, &crate::store::roles::Role::presets()[0].style);
    assert!(!payload.contains("某人") && !payload.contains(bv) && !payload.contains("同名"));
    assert!(payload.contains("风之翼的来历"));
    db.save_reply("222", (bv, "12"), "草稿", &refs, "old", None)?;
    assert!(db.read_reply("111", bv, "12", "old")?.0.is_empty());
    assert_eq!(
        db.read_reply("222", bv, "12", "old")?,
        ("草稿".into(), refs.clone(), false)
    );
    assert!(db.read_reply("222", bv, "12", "new")?.2);
    policy.expires = 1;
    db.review("111", &key, 1, &policy)?;
    assert!(db.suggest("222", &rows, "")?.is_empty());
    assert!(db.read_reply("222", bv, "12", "old")?.2);
    policy.expires = 0;
    db.review("111", &key, 1, &policy)?;
    db.disable_doc("111", &key)?;
    assert!(db.resolve("222", bv, &refs[0], 1, true)?.is_none());
    Ok(())
}
#[test]
fn v2_kb_atomicity() -> anyhow::Result<()> {
    use crate::knowledge::*;
    let mut db = Store::open(":memory:")?;
    let d = Document::note("甲", "正文", "样本");
    assert!(
        db.stage_docs("guest", &[d.clone(), Document::note("乙", "", "")])
            .is_err()
    );
    assert!(db.documents("guest")?.is_empty());
    db.stage_docs("guest", std::slice::from_ref(&d))?;
    let policy = Policy {
        active: true,
        ..Default::default()
    };
    db.review("guest", &d.key(), 1, &policy)?;
    let mut broken = d.clone();
    broken.lines.push(broken.lines[0].clone());
    db.stage_docs("guest", &[broken])?;
    assert!(db.review("guest", &d.key(), 2, &policy).is_err());
    assert_eq!(db.lookup("guest", "", "样本", "", false)?[0].rev, 1);
    Ok(())
}

#[test]
fn v2_ratio_denominator() {
    use crate::sentiment::*;
    assert_eq!(percent(80, 100), Some(80.0));
    assert_eq!(percent(32, 80), Some(40.0));
    assert_eq!(format!("{:.1}", percent(32, 48).unwrap()), "66.7");
    assert_eq!(percent(16, 80), Some(20.0));
    assert_eq!(percent(0, 0), None);
}
#[test]
fn v2_sentiment_scope_and_expiry() -> anyhow::Result<()> {
    use crate::sentiment::*;
    let mut db = Store::open(":memory:")?;
    let mut p = sample("BV1pjmDznE1N");
    p.rows[1].parent = "11".into();
    db.save(&p)?;
    db.save(&p)?;
    db.save(&sample("BV1tQmXzNE1k"))?;
    let s = Scope::new("改版", false, "", "", "", 0);
    let job = db.new_sentiment(&s)?;
    let items = db.sentiment_batch(job, PENDING)?;
    assert_eq!(items.len(), 4);
    let answers = vec![Answer::good(Label::Negative, "反对"); 4];
    db.finish_sentiment(job, &items, &answers)?;
    let line = items.iter().find(|x| x.id == "12" && x.bv == p.bv).unwrap();
    db.correct(job, line, Some(Label::Neutral))?;
    let m = db.sentiment_metrics(job)?;
    assert_eq!(m.counts.0, [0, 3, 1, 0, 0, 0, 0, 0]);
    let other = db.new_sentiment(&Scope::new("视频内容", false, "", "", "", 0))?;
    assert_eq!(db.sentiment_metrics(other)?.counts.done(), 0);
    let same = db.new_sentiment(&s)?;
    assert_eq!(db.sentiment_metrics(same)?.counts.done(), 1);
    p.rows[0].likes += 4;
    db.save(&p)?;
    assert_eq!(db.sentiment_metrics(job)?.counts.done(), 4);
    p.rows[0].body = "上文已变更".into();
    db.save(&p)?;
    db.finish_sentiment(job, &items, &answers)?;
    assert_eq!(
        db.sentiment_metrics(job)?.counts.0,
        [0, 2, 0, 0, 0, 0, 0, 2]
    );
    assert!(db.correct(job, line, Some(Label::Mixed)).is_err());
    Ok(())
}

#[test]
fn v2_sentiment_resume_and_ratio() -> anyhow::Result<()> {
    use crate::sentiment::*;
    let dir = std::env::temp_dir().join(format!(
        "sentiment-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("test.db");
    let mut db = Store::open(&path)?;
    let mut p = sample("BV1pjmDznE1N");
    let mut row = p.rows[0].clone();
    p.rows.clear();
    for i in 0..101 {
        row.id = format!("{}", 10000 + i);
        row.body = format!("=测试{i}");
        row.time = format!("2026-12-{:02} 12:00:00", 1 + i % 10);
        p.rows.push(row.clone());
    }
    db.save(&p)?;
    let s = Scope::new("改版", false, &p.bv, "2026-12-01", "2026-12-11", 0);
    assert_eq!(db.sentiment_size(&s)?, 101);
    let id = db.new_sentiment(&s)?;
    db.bind_model(id, "fake")?;
    assert!(db.bind_model(id, "different").is_err());
    let sample_id = db.new_sentiment(&Scope {
        limit: 100,
        ..s.clone()
    })?;
    let b = db.sentiment_batch(id, PENDING)?;
    assert_eq!(b.len(), 20);
    db.finish_sentiment(id, &b, &vec![Answer::good(Label::Neutral, "提问"); 20])?;
    let in_flight = db.sentiment_batch(id, PENDING)?;
    drop(db);
    let mut db = Store::open(&path)?;
    assert_eq!(db.sentiment_batch(id, PENDING)?[0].seq, in_flight[0].seq);
    let mut n = 20;
    loop {
        let b = db.sentiment_batch(id, PENDING)?;
        if b.is_empty() {
            break;
        }
        let a = vec![Answer::good(Label::Neutral, "提问"); b.len()];
        db.finish_sentiment(id, &b, &a)?;
        n += b.len();
    }
    assert_eq!(n, 101);
    let m = db.sentiment_metrics(id)?;
    assert_eq!(m.counts.done(), 101);
    assert_eq!(m.days.len(), 10);
    assert_eq!(ratio(0, 0), "—");
    for label in [0, 0, 1, 2] {
        let b = db.sentiment_batch(sample_id, PENDING)?;
        let a = (0..20)
            .map(|i| {
                Answer::good(
                    match label {
                        0 if i < 16 => Label::Positive,
                        0 => Label::Mixed,
                        1 if i < 16 => Label::Negative,
                        1 => Label::Unknown,
                        _ => Label::Neutral,
                    },
                    "依据",
                )
            })
            .collect::<Vec<_>>();
        db.finish_sentiment(sample_id, &b, &a)?;
    }
    let c = db.sentiment_metrics(sample_id)?.counts;
    assert_eq!(c.0, [32, 16, 20, 8, 4, 20, 0, 0]);
    assert_eq!(c.net(), "+20.0%");
    let neg = Filter::category(1);
    let rows = db.sentiment_rows(sample_id, &neg, 0)?;
    assert_eq!(rows.len(), 16);
    db.correct(sample_id, &rows[0], Some(Label::Neutral))?;
    assert_eq!(db.sentiment_metrics(sample_id)?.matrix[1][2], 1);
    assert_eq!(db.sentiment_rows(sample_id, &neg, 0)?.len(), 15);
    let job = db.sentiment_jobs()?.remove(0);
    let file = db.export_sentiment(&dir, &job, &neg)?;
    let csv = std::fs::read_to_string(&file)?;
    assert_eq!(csv.lines().count(), 16);
    assert!(csv.contains("'=测试"));
    db.correct(sample_id, &rows[0], None)?;
    assert_eq!(db.sentiment_rows(sample_id, &neg, 0)?.len(), 16);
    let b = db.sentiment_batch(sample_id, PENDING)?;
    db.finish_sentiment(sample_id, &b, &vec![Answer::failed("错误"); 20])?;
    assert_eq!(db.sentiment_batch(sample_id, FAILED)?.len(), 20);
    assert!(db.sentiment_batch(sample_id, PENDING)?.is_empty());
    drop(db);
    std::fs::remove_file(file)?;
    std::fs::remove_file(path)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn resync_fills_missing_metadata_without_reassigning_known_authors() -> anyhow::Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut p = sample("BV1pjmDznE1N");
    p.rows[1].uid.clear();
    p.rows[1].parent.clear();
    p.rows[1].time.clear();
    db.save(&p)?;
    p.rows[1].uid = "24".into();
    p.rows[1].parent = "11".into();
    p.rows[1].time = "2026-12-25 12:00".into();
    let mut changes = Changes::default();
    db.merge(&p, &mut changes)?;
    assert_eq!(changes.updated(), 1);
    let found = db.list(&p.bv, "24", "")?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].item.parent, "11");
    assert_eq!(found[0].item.time, p.rows[1].time);
    p.rows[1].uid = "88".into();
    p.rows[1].parent.clear();
    p.rows[1].time.clear();
    db.save(&p)?;
    let stored = db.find(&p.bv, "12")?.unwrap();
    assert_eq!(stored.item.uid, "24");
    assert_eq!(stored.item.parent, "11");
    assert_eq!(stored.item.time, "2026-12-25 12:00");
    Ok(())
}

#[test]
fn exact_thread_keeps_scope_and_ignores_matching_text() -> anyhow::Result<()> {
    use crate::services::comments::Query;
    let mut db = Store::open(":memory:")?;
    let mut p = sample("BV1pjmDznE1N");
    let mut extra = p.rows[0].clone();
    extra.id = "19".into();
    extra.body = "提到 11".into();
    p.rows.push(extra);
    for r in &mut p.rows {
        r.time = "2026-12-25 12:00".into();
    }
    db.save(&p)?;
    db.save(&sample("BV1GJ411x7h7"))?;
    let query = Query {
        bv: &p.bv,
        uid: "",
        text: "11",
        from: "",
        to: "",
        source: "本地",
        thread: true,
    };
    let result = query.load(&db)?;
    assert_eq!(
        result
            .rows
            .iter()
            .map(|r| r.item.id.as_str())
            .collect::<Vec<_>>(),
        ["12", "11"]
    );
    assert_eq!(result.participants, 2);
    assert_eq!(result.counts, (2, 1));
    assert_eq!(Query { uid: "24", ..query }.load(&db)?.rows.len(), 1);
    assert_eq!(
        Query {
            thread: false,
            ..query
        }
        .load(&db)?
        .rows
        .len(),
        3
    );
    assert!(
        Query {
            source: "导入",
            ..query
        }
        .load(&db)?
        .rows
        .is_empty()
    );
    assert!(
        Query {
            from: "2026-12-26",
            to: "2026-12-27",
            ..query
        }
        .load(&db)?
        .rows
        .is_empty()
    );
    assert_eq!(db.participants(&p.bv, "2026-12-26", "2026-12-27")?, 0);
    assert_eq!(db.participants("", "2026-12-25", "2026-12-26")?, 2);
    Ok(())
}

#[test]
fn retry_only_latest_failed_queue_for_active_account() -> anyhow::Result<()> {
    use crate::search::Hit;
    let db = Store::open(":memory:")?;
    let hits: Vec<_> = (0..38)
        .map(|i| Hit {
            bv: format!("BV{i:010}"),
            ..Default::default()
        })
        .collect();
    db.enqueue(Some("42"), &hits)?;
    for (i, h) in hits.iter().enumerate() {
        for account in [Some("42"), None] {
            let id = db.begin_attempt(account, h)?;
            db.end_attempt(
                id,
                "失败",
                if i == 0 {
                    "登录已失效"
                } else {
                    "加载超时"
                },
            )?;
        }
    }
    let id = db.begin_attempt(Some("42"), &hits[1])?;
    db.end_attempt(id, "已暂停", "已保存进度")?;
    db.dequeue(Some("42"), &hits[2].bv)?;
    let id = db.begin_attempt(Some("42"), &hits[3])?;
    db.end_attempt(id, "已完成", "成功")?;
    let (_, queued) = db.history_page(Some("42"), 0, 0, 0)?;
    assert_eq!(queued.len(), 36);
    assert_eq!(queued.iter().filter(|r| r.retryable()).count(), 34);
    assert!(db.history_page(None, 0, 0, 0)?.1.is_empty());
    Ok(())
}
