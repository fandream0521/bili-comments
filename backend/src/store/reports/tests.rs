use super::*;

fn seed(db: &mut Store) -> Result<Report> {
    let video = serde_json::from_value(serde_json::json!({
        "bv":"BV0000000001","title":"标题","gate":false,"rows":[
            {"id":"1","uid":"198765","body":"回复 @甲：内容甲","name":"测试作者","likes":1,"time":"","root":"","parent":""},
            {"id":"2","uid":"2","body":"内容乙","name":"作者乙","likes":0,"time":"","root":"1","parent":"1"}
        ]
    }))?;
    db.save(&video)?;
    let rows = db.list("", "", "")?;
    Ok(Report::new(
        "观点".into(),
        "2 条".into(),
        "结论 [1] [2] [1] [42] [0]".into(),
        &rows,
    ))
}

#[test]
fn report_isolation_search_and_source_drift() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let report = seed(&mut db)?;
    let id = db.save_report("first", &report)?;
    let raw: String =
        db.0.query_row("SELECT sources FROM analysis_reports", [], |r| r.get(0))?;
    for name in ["198765", "测试作者", "回复 @甲", "media", "uid"] {
        assert!(!raw.contains(name));
    }
    assert!(db.report("second", id).is_err());
    assert!(db.delete_report("second", id).is_err());
    let saved = db.report("first", id)?;
    assert_eq!(saved.references(), [1, 2]);
    assert_eq!(saved.checked_references().1, ["42", "0"]);
    assert!(saved.plain_text().contains("内容甲"));
    db.verify_source(&saved.sources[0])?;
    db.0.execute("UPDATE comments SET body='已修改' WHERE id='2'", [])?;
    assert!(db.verify_source(&saved.sources[0]).is_err());
    for _ in 0..PAGE {
        db.save_report("first", &report)?;
    }
    assert_eq!(db.report_list("first", "结论", 1)?.1.len(), 1);
    assert_eq!(db.report_list("second", "", 0)?.0, 0);
    assert_eq!(db.report_list("first", "不匹配", 0)?.0, 0);
    db.delete_report("first", id)?;
    assert!(db.report("first", id).is_err());
    Ok(())
}

#[test]
fn restore_old_and_new_archives_and_remove_related_reports() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "bili-reports-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let mut db = Store::open(":memory:")?;
    let report = seed(&mut db)?;
    let old = db.backup(&dir)?;
    Connection::open(&old)?.execute_batch("DROP TABLE analysis_reports;")?;
    let id = db.save_report("first", &report)?;
    let snapshot = db.backup(&dir)?;
    db.restore_scope(&dir, &old, true)?;
    assert!(db.report("first", id).is_ok());
    db.delete_report("first", id)?;
    db.restore_scope(&dir, &snapshot, false)?;
    assert!(db.report("first", id).is_err());
    db.restore_scope(&dir, &snapshot, true)?;
    assert!(db.report("first", id).is_ok());
    db.save_report("other", &report)?;
    db.remove_local(&dir, false, "198765")?;
    assert_eq!(db.report_list("first", "", 0)?.0, 0);
    assert_eq!(db.report_list("other", "", 0)?.0, 0);
    db.restore_scope(&dir, &snapshot, true)?;
    db.remove_local(&dir, true, "BV0000000001")?;
    assert!(db.report("first", id).is_err());
    db.integrity()?;
    drop(db);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
