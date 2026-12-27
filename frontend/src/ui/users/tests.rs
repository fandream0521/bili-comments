use super::*;

fn sample() -> Store {
    let mut db = Store::open(":memory:").unwrap();
    for (bv, time, likes, other) in [
        ("BV1pjmDznE1N", "2026-03-01", 10, "9"),
        ("BV1tQmXzNE1k", "2026-03-02", 2, "123"),
    ] {
        let page = serde_json::from_value(serde_json::json!({
                "title": bv, "bv":bv, "gate":false,
                "rows":[
                    {"uid":"42","id":"11","name":"Alice","body":"发言","root":"","parent":"","likes":likes,"time":time},
                    {"uid":other,"id":"12","name":"Alice","body":"他人回复","root":"11","parent":"11","likes":1,"time":time}
                ]
            })).unwrap();
        db.merge(&page, &mut Default::default()).unwrap();
    }
    db
}

#[test]
fn scoped_directory_counts_and_number_ranges() {
    let db = sample();
    let bv = "BV1pjmDznE1N";
    let mut d = Directory::default();
    d.scope(bv.into(), 0, 1);
    d.reload(&db).unwrap();
    assert_eq!(d.result.total, 2);
    assert_eq!(d.result.matched, 1);
    let u = &d.result.rows[0];
    assert_eq!(
        (u.uid.as_str(), u.total, u.videos, u.likes),
        ("42", 1, 2, 10)
    );
    d.limits.values = ["1", "2", "2", "", "9", "10"].map(String::from);
    d.reload(&db).unwrap();
    assert_eq!(d.result.matched, 1);
    d.limits.values[5] = "8".into();
    assert!(d.limits.bounds().is_none());
    d.reload(&db).unwrap();
    assert!(d.result.rows.is_empty());
    let one = db.users_in(bv, "2026-03-01", "2026-03-02").unwrap();
    assert!(one.iter().all(|u| u.videos == 1));
    assert_eq!(
        one.len(),
        db.participants(bv, "2026-03-01", "2026-03-02").unwrap()
    );
    assert_eq!(
        db.list_in("", "42", "", "2026-03-01", "2026-03-02")
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn preserve_user_list_and_profile_after_opening_discussion() {
    let db = sample();
    let mut dir = Directory::default();
    dir.scope(String::new(), 0, 1);
    dir.search = "Ali".into();
    dir.field = Likes;
    dir.reload(&db).unwrap();
    dir.open_profile("42");
    dir.reload(&db).unwrap();
    let p = dir.profile.as_mut().unwrap();
    p.view.search = "发言".into();
    p.view.insight = true;
    p.view.order = 3;
    p.view.bv = "BV1pjmDznE1N".into();
    p.request(&db);
    let view = dir.view();
    dir.scope(String::new(), 7, 0);
    dir.restore(view);
    dir.reload(&db).unwrap();
    let p = dir.profile.as_ref().unwrap();
    assert_eq!(p.view.order, 3);
    assert_eq!(p.view.search, "发言");
    assert!(p.view.insight);
    let h = p.history.as_ref().unwrap();
    let data = h.insights.as_ref().unwrap();
    assert_eq!(data.months.len(), 1);
    assert_eq!(data.months[0].count, 1);
    assert_eq!(h.matched, 1);
    dir.close_profile();
    dir.reload(&db).unwrap();
    assert_eq!(dir.result.matched, 1);
    assert_eq!(dir.search, "Ali");
    assert!(dir.multi && dir.field == Likes);
}
#[test]
fn directory_search_multi_and_numeric_sort() {
    let mut d = Directory::default();
    let db = sample();
    d.reload(&db).unwrap();
    assert_eq!(d.result.rows[0].uid, "42");
    d.field = Uid;
    d.ascending = true;
    d.reload(&db).unwrap();
    assert_eq!(
        d.result
            .rows
            .iter()
            .map(|u| u.uid.as_str())
            .collect::<Vec<_>>(),
        ["9", "42", "123"]
    );
    d.ascending = false;
    d.reload(&db).unwrap();
    assert_eq!(d.result.rows[0].uid, "123");
    d.multi = true;
    d.search = " aLi ".into();
    d.reload(&db).unwrap();
    assert_eq!(d.result.matched, 1);
    assert_eq!(d.result.rows[0].uid, "42");
    d.search = "123".into();
    d.reload(&db).unwrap();
    assert!(d.result.rows.is_empty());
    d.multi = false;
    d.reload(&db).unwrap();
    assert_eq!(d.result.matched, 1);
    assert_eq!(d.result.rows[0].uid, "123");
}

#[test]
fn profile_limits_comments_to_user_then_video() {
    let db = sample();
    let mut p = Profile::new(ProfileView {
        uid: "42".into(),
        ..Default::default()
    });
    p.request(&db);
    assert_eq!(p.history.as_ref().unwrap().summary.videos.len(), 2);
    assert_eq!(p.history.as_ref().unwrap().matched, 2);
    assert_eq!(p.history.as_ref().unwrap().rows[0].item.time, "2026-03-02");
    p.view.order = 2;
    p.request(&db);
    assert_eq!(p.history.as_ref().unwrap().rows[0].item.likes, 10);
    p.view.bv = "BV1tQmXzNE1k".into();
    p.request(&db);
    assert_eq!(p.history.as_ref().unwrap().matched, 1);
    let row = &p.history.as_ref().unwrap().rows[0];
    assert_eq!(row.bv, p.view.bv);
    assert_eq!(row.item.uid, "42");
    assert_eq!(row.item.likes, 2);
}

#[test]
fn jump_and_filter_profile_videos() {
    assert_eq!(target_page("0", 6), None);
    assert_eq!(target_page(" 6 ", 6), Some(5));
    assert_eq!(target_page("7", 6), None);
    assert_eq!(target_page("-1", 6), None);
    let db = sample();
    let mut d = Directory::default();
    d.author("42", "BV1pjmDznE1N".into(), 0);
    d.reload(&db).unwrap();
    let p = d.profile.as_mut().unwrap();
    p.view.video_search = " TQM ".into();
    p.filter_videos();
    assert_eq!(p.video_matches.len(), 1);
    let h = p.history.as_ref().unwrap();
    assert_eq!(h.summary.videos[p.video_matches[0]].bv, "BV1tQmXzNE1k");
    assert_eq!((h.summary.user.total, h.matched), (2, 1));
    assert_eq!(h.rows[0].bv, "BV1pjmDznE1N");
}

#[test]
fn restores_deep_comment_and_video_pages_after_history_navigation() {
    let mut db = Store::open(":memory:").unwrap();
    for n in 0..22 {
        let rows=(0..3).map(|i|serde_json::json!({
            "uid":"42","name":"作者","id":(11+i).to_string(),"body":"发言","root":"","parent":"","time":"2026-03-02","likes":n
        })).collect::<Vec<_>>();
        let page = serde_json::from_value(serde_json::json!({
            "bv":format!("BV{n:010}"),"title":format!("旅行 {n}"),"gate":false,"rows":rows
        }))
        .unwrap();
        db.merge(&page, &mut Default::default()).unwrap();
    }
    let mut d = Directory::default();
    d.author("42", String::new(), 0);
    let p = d.profile.as_mut().unwrap();
    p.view.page = 2;
    p.view.order = 2;
    p.view.search = "发言".into();
    p.view.video_search = "旅行".into();
    p.view.video_page = 1;
    d.reload(&db).unwrap();
    let view = d.view();
    d.close_profile();
    d.restore(view);
    d.reload(&db).unwrap();
    let p = d.profile.as_ref().unwrap();
    let h = p.history.as_ref().unwrap();
    assert_eq!((p.view.video_page, p.video_matches.len()), (1, 22));
    assert_eq!((h.matched, h.page, h.rows.len()), (66, 2, 6));
    assert_eq!(h.rows[0].item.likes, 1);
    assert_eq!(
        (p.view.page, p.view.order, p.view.search.as_str()),
        (2, 2, "发言")
    );
}

impl Directory {
    pub(in crate::ui) fn test_profile_page(&mut self, insight: bool) {
        let p = self.profile.as_mut().unwrap();
        p.view.insight = insight;
        p.view.page = 1;
        p.view.search = "观景台".into();
        p.view.order = 2;
        self.dirty = true;
    }
    pub(in crate::ui) fn waiting_for_profile(&self) -> bool {
        self.profile
            .as_ref()
            .is_some_and(|p| self.dirty || p.pending.is_some())
    }
    pub(in crate::ui) fn assert_profile_page(&self, insight: bool) {
        let p = self.profile.as_ref().unwrap();
        assert!(p.error.is_empty(), "{}", p.error);
        let h = p.history.as_ref().unwrap();
        assert_eq!(p.view.insight, insight);
        assert_eq!(p.view.search, "观景台");
        assert_eq!(h.page, 1);
        if insight {
            assert_eq!(h.insights.as_ref().unwrap().contacts[0].count, h.matched);
        } else {
            assert!(!h.rows.is_empty());
        }
    }
}
