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
    dir.open_profile(&db, "42").unwrap();
    let p = dir.profile.as_mut().unwrap();
    p.search = "发言".into();
    p.insight = true;
    p.order = 3;
    p.bv = "BV1pjmDznE1N".into();
    p.filter();
    let view = dir.view();
    dir.scope(String::new(), 7, 0);
    dir.restore(view, &db).unwrap();
    let p = dir.profile.as_ref().unwrap();
    assert_eq!(p.order, 3);
    assert_eq!(p.search, "发言");
    assert!(p.insight);
    assert_eq!(p.history.months.len(), 1);
    assert_eq!(p.history.months[0].1, 1);
    assert_eq!(p.history.visible.len(), 1);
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
    let user = db
        .users_in("", "", "")
        .unwrap()
        .into_iter()
        .find(|u| u.uid == "42")
        .unwrap();
    let mut p = Profile::new(&db, &user).unwrap();
    assert_eq!(p.history.videos.len(), 2);
    assert_eq!(p.history.visible.len(), 2);
    assert_eq!(p.history.rows[p.history.visible[0]].item.time, "2026-03-02");
    p.order = 2;
    p.filter();
    assert_eq!(p.history.rows[p.history.visible[0]].item.likes, 10);
    p.bv = "BV1tQmXzNE1k".into();
    p.filter();
    assert_eq!(p.history.visible.len(), 1);
    let row = &p.history.rows[p.history.visible[0]];
    assert_eq!(row.bv, p.bv);
    assert_eq!(row.item.uid, "42");
    assert_eq!(row.item.likes, 2);
}
