use super::*;

impl Chat {
    pub(in crate::ui::knowledge) fn example(
        &mut self,
        db: &Store,
        model: &Analysis,
        page: u8,
    ) -> Result<()> {
        *self = Self::default();
        let h = db.lookup("guest", "", "安柏", "", false)?.remove(0);
        self.turns.push(Turn {
            question: "安柏送了什么？".into(),
            claims: vec![qa::Claim {
                text: "安柏送的是风之翼。".into(),
                quote: "安柏赠送风之翼".into(),
                source: 1,
                hit: h.clone(),
            }],
        });
        self.lookup.query = "她送的风之翼有什么用？".into();
        self.search(db, "guest");
        self.poll(db, "guest", model)?;
        assert!(self.choices[0].allowed);
        assert!(!self.selected.is_empty());
        match page {
            12 => self.prepare(db, "guest", model)?,
            13 => self.stage = Stage::Source(h),
            _ => {}
        }
        Ok(())
    }
}

#[test]
fn qa_leaving_and_switching_accounts_discards_pending_data() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let d = Document::note("礼物", "", "安柏赠送风之翼。");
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
    let mut ws = Workspace::default();
    ws.init(&db, "guest")?;
    let model = Analysis {
        url: "http://localhost:1/chat".into(),
        model: "local".into(),
        ..Default::default()
    };
    ws.qa.example(&db, &model, 12)?;
    assert!(matches!(ws.qa.stage, Stage::Review(_)));
    ws.leave();
    assert!(matches!(ws.qa.stage, Stage::Select));
    assert!(ws.qa.selected.is_empty() && ws.qa.choices.is_empty());
    ws.qa.search(&db, "guest");
    assert!(ws.busy());
    ws.leave();
    ws.qa.poll(&db, "guest", &model)?;
    assert!(!ws.busy() && ws.qa.choices.is_empty());
    assert_eq!(ws.qa.turns.len(), 1);
    ws.init(&db, "42")?;
    assert!(ws.qa.turns.is_empty() && ws.qa.lookup.query.is_empty());
    Ok(())
}

#[test]
fn auto_pick_waits_for_stable_input_and_preserves_manual_changes() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let d = Document::note("礼物", "", "安柏赠送风之翼。\n丽莎管理图书馆。");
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
    let model = Analysis {
        url: "http://localhost:1/chat".into(),
        model: "local".into(),
        ..Default::default()
    };
    let mut chat = Chat::default();
    let now = Instant::now();
    chat.lookup.query = "安柏".into();
    chat.edited(now);
    chat.run_due(&db, "guest", now);
    assert!(!chat.busy());
    chat.lookup.query = "丽莎".into();
    chat.edited(now + QUIET);
    chat.run_due(&db, "guest", now + QUIET);
    assert!(!chat.busy());
    chat.run_due(&db, "guest", now + QUIET * 2);
    assert!(chat.busy());
    chat.poll(&db, "guest", &model)?;
    assert_eq!(chat.selected, vec![0]);
    assert_eq!(chat.choices[0].hit.line.id, 2);
    chat.selected.clear();
    chat.run_due(&db, "guest", now + QUIET * 3);
    chat.poll(&db, "guest", &model)?;
    assert!(chat.selected.is_empty());
    chat.select_recommended();
    chat.prepare(&db, "guest", &model)?;
    let Stage::Review(preview) = &chat.stage else {
        panic!()
    };
    assert!(preview.input().contains("丽莎") && !preview.input().contains("安柏"));
    chat.lookup.query = "安柏".into();
    chat.edited(now);
    assert!(matches!(chat.stage, Stage::Select) && chat.selected.is_empty());
    chat.run_due(&db, "guest", now + QUIET);
    chat.lookup.query = "丽莎".into();
    chat.edited(now);
    chat.poll(&db, "guest", &model)?;
    assert!(chat.choices.is_empty());
    chat.leave();
    chat.run_due(&db, "guest", now + QUIET);
    assert!(!chat.busy());
    chat.set_auto(false, now);
    chat.edited(now);
    assert!(chat.due.is_none());
    chat.search(&db, "guest");
    chat.poll(&db, "guest", &model)?;
    assert!(chat.selected.is_empty() && chat.choices[0].recommended);
    chat.set_auto(true, now);
    assert_eq!(chat.selected, vec![0]);
    chat.set_auto(false, now);
    assert!(chat.selected.is_empty());
    Ok(())
}
