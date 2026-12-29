use super::*;

impl Store {
    pub(crate) fn document_revisions(&self, owner: &str, key: &str) -> Result<Vec<Revision>> {
        let mut q = self.0.prepare(
            "SELECT rev,datetime(stamp,'unixepoch','+8 hours') FROM kb_versions
            WHERE owner=?1 AND doc=?2 ORDER BY rev DESC",
        )?;
        Ok(q.query_map(params![owner, key], |r| {
            Ok(Revision {
                number: r.get(0)?,
                saved: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn restore_version(
        &mut self,
        owner: &str,
        key: &str,
        head: i64,
        live: i64,
        source: i64,
        preview: &Document,
    ) -> Result<i64> {
        ensure!(
            !owner.is_empty() && (1..head).contains(&source),
            "请选择历史版本"
        );
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<(i64, i64)> = tx
            .query_row(
                "SELECT head,live FROM kb_docs WHERE owner=? AND doc=?",
                params![owner, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        ensure!(
            current == Some((head, live)),
            "资料版本或审核状态已变化，请重新打开版本历史"
        );
        let load = |rev: i64| -> Result<Document> {
            let raw: String = tx.query_row(
                "SELECT data FROM kb_versions WHERE owner=? AND doc=? AND rev=?",
                params![owner, key, rev],
                |r| r.get(0),
            )?;
            let doc: Document = serde_json::from_str(&raw)?;
            ensure!(
                doc.key() == key && !doc.lines.is_empty() && !doc.title.trim().is_empty(),
                "资料标识或内容异常"
            );
            Ok(doc)
        };
        let doc = load(source)?;
        ensure!(&doc == preview, "历史内容已变化，请重新核对");
        ensure!(load(head)? != doc, "所选版本与最新版相同");
        let next = head
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("版本号已超出范围"))?;
        // The live revision, its index and permissions stay untouched until review.
        append_version(&tx, owner, key, next, &doc, &serde_json::to_string(&doc)?)?;
        tx.commit()?;
        Ok(next)
    }
}

#[test]
fn knowledge_history_failed_append_keeps_head_and_index() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let first = Document::note("笔记", "", "历史内容");
    let new = Document::note("笔记", "", "当前内容");
    db.stage_docs("guest", &[first.clone(), new])?;
    db.review(
        "guest",
        &first.key(),
        2,
        &Policy {
            active: true,
            ..Default::default()
        },
    )?;
    db.0.execute_batch("CREATE TRIGGER stop_append BEFORE UPDATE ON kb_docs BEGIN SELECT RAISE(ABORT,'模拟失败'); END;")?;
    assert!(
        db.restore_version("guest", &first.key(), 2, 2, 1, &first)
            .is_err()
    );
    assert_eq!(db.documents("guest")?[0].head, 2);
    assert_eq!(db.document_revisions("guest", &first.key())?.len(), 2);
    assert_eq!(db.lookup("guest", "", "当前内容", "", false)?.len(), 1);
    Ok(())
}
