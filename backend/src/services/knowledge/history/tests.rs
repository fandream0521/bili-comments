use super::*;
use crate::{knowledge::Policy, materials::Origin};

fn setup(db: &mut Store) -> Result<(Summary, Document)> {
    for (commit, body) in [('a', "旧正文"), ('b', "已审核内容"), ('c', "待审文本")] {
        let mut d = Document::note("示例", "别名", body);
        d.origin = Some(Origin::Ebook {
            path: "books/example.md".into(),
            commit: commit.to_string().repeat(40),
        });
        db.stage_docs("11", std::slice::from_ref(&d))?;
        if commit == 'b' {
            db.review(
                "11",
                &d.key(),
                2,
                &Policy {
                    active: true,
                    reader: "22".into(),
                    publish: true,
                    remote: true,
                    ..Default::default()
                },
            )?;
        }
    }
    let s = db.documents("11")?.remove(0);
    let latest = db.version("11", &s.key, s.head)?;
    Ok((s, latest))
}
#[test]
fn knowledge_history_pending_only_and_account_bound() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let (s, latest) = setup(&mut db)?;
    let mut h = History::open(&db, "11", &s, &latest)?;
    assert_eq!(h.chosen(), 2);
    assert_eq!(h.revisions().len(), 3);
    assert!(History::open(&db, "22", &s, &latest).is_err());
    h.select(&db, &latest, 3)?;
    assert!(!h.restorable());
    assert!(h.restore(&mut db, "11").is_err());
    h.select(&db, &latest, 1)?;
    assert!(h.restore(&mut db, "22").is_err());
    assert_eq!(h.restore(&mut db, "11")?, 4);
    assert!(h.restore(&mut db, "11").is_err());
    let current = db.documents("11")?.remove(0);
    assert_eq!((current.head, current.live), (4, 2));
    assert_eq!(current.policy, s.policy);
    assert_eq!(db.version("11", &s.key, 4)?, db.version("11", &s.key, 1)?);
    assert_eq!(db.version("11", &s.key, 3)?, latest);
    assert!(db.lookup("11", "", "旧正文", "", false)?.is_empty());
    let hit = db.lookup("22", "", "已审核内容", "", true)?.remove(0);
    db.review(
        "11",
        &s.key,
        4,
        &Policy {
            active: true,
            ..Default::default()
        },
    )?;
    assert!(db.resolve("22", "", &hit, hit.line.id, false)?.is_none());
    assert!(db.lookup("22", "", "旧正文", "", false)?.is_empty());
    let restored = db.lookup("11", "", "旧正文", "", false)?.remove(0);
    assert_eq!(restored.rev, 4);
    assert_eq!(restored.origin, h.preview().origin);
    Ok(())
}
#[test]
fn knowledge_history_stale_review_and_duplicate_content() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let (s, d) = setup(&mut db)?;
    let mut h = History::open(&db, "11", &s, &d)?;
    db.review("11", &s.key, 3, &Policy::default())?;
    assert!(h.restore(&mut db, "11").is_err());
    h = History::open(&db, "11", &db.documents("11")?[0], &d)?;
    h.select(&db, &d, 1)?;
    h.restore(&mut db, "11")?;
    let s = db.documents("11")?.remove(0);
    let d = db.version("11", &s.key, s.head)?;
    let mut same = History::open(&db, "11", &s, &d)?;
    same.select(&db, &d, 1)?;
    assert!(!same.restorable());
    assert!(same.restore(&mut db, "11").is_err());
    assert_eq!(db.document_revisions("11", &s.key)?.len(), 4);
    Ok(())
}
#[test]
fn knowledge_history_only_changes() {
    let mut before = Document::note("样本", "旧", "甲\n乙\n丙");
    let mut after = Document::note("样本", "新", "甲\n改\n丁");
    before.quest = Some(24);
    after.quest = Some(24);
    after.lines[2].id = 4;
    let diff = Diff::compare(&before, &after);
    assert!(diff.metadata);
    assert_eq!((diff.added, diff.edited, diff.removed), (1, 1, 1));
    assert_eq!(diff.rows(false).len(), 4);
    assert_eq!(
        diff.rows(true),
        &[Change::Edited(1, 1), Change::Added(2), Change::Removed(2)]
    );
}

#[test]
fn knowledge_history_insertions_do_not_renumber_everything() -> Result<()> {
    for (format, a, b) in [
        (0, "甲\n乙\n乙\n丙", "开头\n甲\n乙\n乙\n丙"),
        (1, "甲\n\n乙", "开头\n\n甲\n\n乙"),
        (2, "名,量\n甲,1\n乙,2", "名,量\n开头,0\n甲,1\n乙,2"),
        (
            3,
            r#"[{"名":"甲"},{"名":"乙"}]"#,
            r#"[{"名":"开头"},{"名":"甲"},{"名":"乙"}]"#,
        ),
    ] {
        let old = crate::materials::local(format, "样本", "", a)?;
        let new = crate::materials::local(format, "样本", "", b)?;
        assert_eq!(Diff::compare(&old, &new).rows(true), &[Change::Added(0)]);
        assert_eq!(Diff::compare(&new, &old).rows(true), &[Change::Removed(0)]);
    }
    Ok(())
}

#[test]
fn knowledge_history_persists_after_reopen() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "knowledge-history-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    {
        let mut db = Store::open(&path)?;
        let (s, d) = setup(&mut db)?;
        let h = History::open(&db, "11", &s, &d)?;
        h.restore(&mut db, "11")?;
    }
    {
        let db = Store::open(&path)?;
        let s = db.documents("11")?.remove(0);
        let d = db.version("11", &s.key, s.head)?;
        let h = History::open(&db, "11", &s, &d)?;
        assert_eq!((s.head, s.live), (4, 2));
        assert_eq!(
            h.revisions().iter().map(|r| r.number).collect::<Vec<_>>(),
            [4, 3, 2, 1]
        );
        assert_eq!(db.lookup("22", "", "已审核内容", "", true)?[0].rev, 2);
        assert_eq!(db.version("11", &s.key, 2)?, d);
    }
    std::fs::remove_file(path)?;
    Ok(())
}
