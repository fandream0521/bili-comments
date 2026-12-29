#[test]
fn v2_restore_never_replays() -> anyhow::Result<()> {
    let mut db = super::Store::open(":memory:")?;
    let dir = std::env::temp_dir().join(format!("bili-v23-restore-{}", std::process::id()));
    let old = db.backup(&dir)?;
    db.mark_handled("23", "BV1pjmDznE1N", "11", true)?;
    db.restore(&dir, &old)?;
    assert!(db.delivery_blocked("23", "BV1pjmDznE1N", "11")?);
    assert!(!db.delivery_blocked("24", "BV1pjmDznE1N", "11")?);
    assert!(db.replies_paused()?);
    Ok(())
}

use super::*;
use crate::reply::{
    self,
    schedule::Record,
    send::{Delivery, Proof},
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS reply_guard(
        owner TEXT NOT NULL,bv TEXT NOT NULL,id TEXT NOT NULL,state TEXT NOT NULL,
        stamp INTEGER NOT NULL,receipt TEXT NOT NULL DEFAULT '',PRIMARY KEY(owner,bv,id));
        CREATE TABLE IF NOT EXISTS reply_attempts(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,owner TEXT NOT NULL,bv TEXT NOT NULL,id TEXT NOT NULL,
        root TEXT NOT NULL,author TEXT NOT NULL,state TEXT NOT NULL,stamp INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS reply_history ON reply_attempts(owner,stamp);
        CREATE INDEX IF NOT EXISTS reply_parent ON comments(bv,parent,uid);
        UPDATE reply_guard SET state='unknown' WHERE state='sending';
        UPDATE reply_attempts SET state='unknown' WHERE state='sending';",
    )?;
    Ok(())
}
impl Store {
    pub fn delivery_blocked(&self, owner: &str, bv: &str, id: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM reply_guard WHERE owner=? AND bv=? AND id=?)",
            params![owner, bv, id],
            |r| r.get(0),
        )?)
    }
    pub fn mark_handled(&self, owner: &str, bv: &str, id: &str, handled: bool) -> Result<()> {
        ensure!(
            !owner.is_empty()
                && parse_bv(bv)? == bv
                && !id.is_empty()
                && id.bytes().all(|c| c.is_ascii_digit()),
            "回复目标无效"
        );
        if handled {
            ensure!(self.0.execute("INSERT OR IGNORE INTO reply_guard(owner,bv,id,state,stamp) VALUES(?,?,?,'handled',unixepoch())",params![owner,bv,id])?==1,"已有处理记录，请刷新");
        } else {
            ensure!(
                self.0.execute(
                    "DELETE FROM reply_guard WHERE owner=? AND bv=? AND id=? AND state='handled'",
                    params![owner, bv, id]
                )? == 1,
                "只能撤销本机手动标记"
            );
        }
        Ok(())
    }

    pub fn revise_manual(&self, p: &Proof, body: &str) -> Result<Proof> {
        let tx = Transaction::new_unchecked(&self.0, TransactionBehavior::Immediate)?;
        ensure!(
            self.check_draft(&p.owner, &p.bv, &p.id)? == *p,
            "草稿已变化，请刷新"
        );
        ensure!(!body.trim().is_empty(), "回复内容不能为空");
        tx.execute(
            "UPDATE reply_drafts SET body=? WHERE owner=? AND bv=? AND id=?",
            params![body, &p.owner, &p.bv, &p.id],
        )?;
        let proof = self.check_draft(&p.owner, &p.bv, &p.id)?;
        tx.commit()?;
        Ok(proof)
    }

    pub fn check_draft(&self, owner: &str, bv: &str, id: &str) -> Result<Proof> {
        let (path, complete) = reply::context(self, bv, id)?;
        ensure!(complete, "上文不完整，请补齐后再核对");
        let context = reply::version(&path);
        let (body, refs, stale) = self.read_reply(owner, bv, id, &context)?;
        ensure!(!body.trim().is_empty(), "没有已保存的正文");
        ensure!(!stale, "上文或引用已变化，请重新查证并保存");
        let target = &path.last().unwrap().item;
        ensure!(
            parse_bv(bv)? == bv
                && [id, target.uid.as_str(), path[0].item.id.as_str()]
                    .iter()
                    .all(|s| !s.is_empty()
                        && !s.starts_with('0')
                        && s.bytes().all(|c| c.is_ascii_digit())),
            "目标标识无效"
        );
        ensure!(owner != target.uid, "这是当前账号自己的评论");
        ensure!(
            !self.delivery_blocked(owner, bv, id)?,
            "已有处理记录或结果未明，请勿重复回复"
        );
        let exists:bool=self.0.query_row("SELECT EXISTS(SELECT 1 FROM comments WHERE bv=?1 AND (parent=?2 OR (parent='' AND root=?2)) AND uid=?3)",params![bv,id,owner],|r|r.get(0))?;
        ensure!(!exists, "本机已收录当前账号对该评论的回复，请先核对原讨论");
        for h in &refs {
            let public:bool=self.0.query_row("SELECT EXISTS(SELECT 1 FROM kb_docs WHERE owner=? AND doc=? AND live=? AND publish=1)",params![h.owner,h.key,h.rev],|r|r.get(0))?;
            ensure!(public, "引用资料未允许公开回复，请核对资料权限");
        }
        ensure!(
            body.chars().count() as i64 <= self.reply_rules(owner)?.max_len,
            "草稿超过账号规则设定的最长回复字数"
        );
        Ok(Proof {
            owner: owner.into(),
            bv: bv.into(),
            id: id.into(),
            author: target.uid.clone(),
            root: path[0].item.id.clone(),
            context,
            body,
            refs,
        })
    }

    // Shared by explicit manual confirmation and the isolated rehearsal database.
    pub(crate) fn claim(
        &self,
        p: &Proof,
        now: i64,
        verify: impl FnOnce(&[Record]) -> Result<()>,
    ) -> Result<i64> {
        let tx = Transaction::new_unchecked(&self.0, TransactionBehavior::Immediate)?;
        ensure!(
            !self.replies_paused()? && self.blocked()?.is_none(),
            "已暂停"
        );
        ensure!(
            self.check_draft(&p.owner, &p.bv, &p.id)? == *p,
            "确认后正文、上文或引用已变化"
        );
        let history = {
            let mut q=tx.prepare("SELECT stamp,author,bv,root FROM reply_attempts WHERE owner=? AND stamp>=? AND state IN ('sent','unknown','sending')")?;
            q.query_map(params![p.owner, now - 7 * 86400], |r| {
                Ok(Record {
                    at: r.get(0)?,
                    author: r.get(1)?,
                    bv: r.get(2)?,
                    root: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        verify(&history)?;
        tx.execute("INSERT INTO reply_attempts(owner,bv,id,root,author,state,stamp) VALUES(?,?,?,?,?,'planned',?)",params![p.owner,p.bv,p.id,p.root,p.author,now])?;
        let seq = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO reply_guard(owner,bv,id,state,stamp) VALUES(?,?,?,'sending',?)",
            params![p.owner, p.bv, p.id, now],
        )?;
        ensure!(
            tx.execute(
                "UPDATE reply_attempts SET state='sending' WHERE seq=? AND state='planned'",
                [seq]
            )? == 1,
            "目标已被占用"
        );
        tx.commit()?;
        Ok(seq)
    }
    pub(crate) fn finish_attempt(&self, seq: i64, result: &Delivery) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.0, TransactionBehavior::Immediate)?;
        let (state, receipt) = match result {
            Delivery::Sent(id) if !id.is_empty() => ("sent", id.as_str()),
            Delivery::Restricted => ("restricted", ""),
            Delivery::Rejected => ("rejected", ""),
            _ => ("unknown", ""),
        };
        let bv: String = tx
            .query_row(
                "SELECT bv FROM reply_attempts WHERE seq=? AND state='sending'",
                [seq],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| anyhow::anyhow!("发送状态不明，请人工核实"))?;
        let target = "WHERE (owner,bv,id)=(SELECT owner,bv,id FROM reply_attempts WHERE seq=?1) AND state='sending'";
        let n = if matches!(state, "sent" | "unknown") {
            tx.execute(
                &format!("UPDATE reply_guard SET state=?2,receipt=?3 {target}"),
                params![seq, state, receipt],
            )?
        } else {
            tx.execute(&format!("DELETE FROM reply_guard {target}"), [seq])?
        };
        ensure!(n == 1, "发送保护状态已变化");
        tx.execute(
            "UPDATE reply_attempts SET state=? WHERE seq=?",
            params![state, seq],
        )?;
        if state == "restricted" {
            self.set_block(Some(&policy::Block {
                bv,
                reason: "评论发布受限".into(),
            }))?;
            self.pause_replies(true)?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[test]
fn v2_restore_scope_and_reapproval() -> Result<()> {
    use crate::knowledge::{Document, Policy};
    let dir = std::env::temp_dir().join(format!("bili-v23-scope-{}", std::process::id()));
    let mut db = Store::open(":memory:")?;
    db.0.execute_batch("INSERT INTO videos VALUES('BV1pjmDznE1N','演示',1,0);
        INSERT INTO comments VALUES('BV1pjmDznE1N','12','42','用户','任务是什么？','','','今天',0);")?;
    let job = db.new_sentiment(&crate::sentiment::Scope::new("任务", false, "", "", "", 0))?;
    let d = Document::note("旅行笔记", "蒙德", "安柏赠送风之翼。");
    db.stage_docs("23", std::slice::from_ref(&d))?;
    db.review(
        "23",
        &d.key(),
        1,
        &Policy {
            active: true,
            publish: true,
            remote: true,
            auto: true,
            reader: "24".into(),
            ..Default::default()
        },
    )?;
    let role = roles::Role::presets()[1].clone();
    db.select_role("23", &role)?;
    db.save_reply(
        "23",
        ("BV1pjmDznE1N", "12"),
        "草稿",
        &[],
        "hash",
        Some(&role.stamp()),
    )?;
    let old = db.backup(&dir)?;
    db.0.execute_batch("DELETE FROM sentiment_items;DELETE FROM sentiment_jobs;")?;
    db.disable_doc("23", &d.key())?;
    db.0.execute("DELETE FROM reply_drafts", [])?;
    db.mark_handled("23", "BV1pjmDznE1N", "12", true)?;
    db.restore_scope(&dir, &old, true)?;
    assert_eq!(db.sentiment_metrics(job)?.counts.total(), 1);
    assert_eq!(db.inbox("23", "", 4, 0)?.0, 1);
    assert_eq!(db.inbox("23", "", 1, 0)?.0, 0);
    db.mark_handled("23", "BV1pjmDznE1N", "12", false)?;
    assert_eq!(db.inbox("23", "", 1, 0)?.0, 1);
    db.mark_handled("23", "BV1pjmDznE1N", "12", true)?;
    assert!(db.delivery_blocked("23", "BV1pjmDznE1N", "12")?);
    assert_eq!(db.lookup("23", "", "风之翼", "", false)?.len(), 1);
    assert!(db.lookup("23", "", "风之翼", "", true)?.is_empty());
    assert!(db.lookup("24", "", "风之翼", "", false)?.is_empty());
    assert_eq!(
        db.draft_role("23", "BV1pjmDznE1N", "12")?,
        Some(role.stamp())
    );
    assert_eq!(db.read_reply("23", "BV1pjmDznE1N", "12", "hash")?.0, "草稿");
    let legacy = Connection::open(&old)?;
    legacy.execute_batch("DROP TABLE reply_roles; DROP TABLE reply_guard;")?;
    drop(legacy);
    assert!(db.restore_scope(&dir, &old, true).is_err());
    db.restore(&dir, &old)?;
    assert!(db.delivery_blocked("23", "BV1pjmDznE1N", "12")?);
    db.integrity()?;
    Ok(())
}

#[test]
fn native_reply_archive_and_guard() -> Result<()> {
    let db = Store::open(":memory:")?;
    let bv = "BV0000000001";
    db.0.execute_batch(
        "INSERT INTO videos VALUES('BV0000000001','样例',1,0);
        INSERT INTO comments VALUES('BV0000000001','10','42','测试','原文','','','今天',0);",
    )?;
    let version = reply::version(&reply::context(&db, bv, "10")?.0);
    db.save_reply("23", (bv, "10"), "第一版", &[], &version, None)?;
    let original = db.check_draft("23", bv, "10")?;
    let revised = db.revise_manual(&original, "第二版")?;
    assert!(db.revise_manual(&original, "旧窗口").is_err());
    assert!(db.revise_manual(&revised, "").is_err());
    assert!(db.claim(&original, 100, |_| Ok(())).is_err());
    let seq = db.claim(&revised, 100, |_| Ok(()))?;
    assert!(db.claim(&revised, 101, |_| Ok(())).is_err());
    assert!(
        db.save_reply("23", (bv, "10"), "覆盖", &[], &version, None)
            .is_err()
    );
    db.finish_attempt(seq, &Delivery::Sent("102".into()))?;
    assert_eq!(db.inbox("23", "", 1, 0)?.0, 0);
    assert_eq!(db.inbox("24", "", 4, 0)?.0, 0);
    let (_, archive) = db.inbox("23", "", 4, 0)?;
    assert_eq!(archive[0].draft, "第二版");
    assert_eq!(archive[0].delivery.as_ref().unwrap().1, "102");
    assert!(db.mark_handled("23", bv, "10", false).is_err());
    assert!(db.check_draft("23", bv, "10").is_err());
    Ok(())
}
