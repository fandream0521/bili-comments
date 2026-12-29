use super::*;
use crate::reply::{events::candidate, schedule::Rules};
use rusqlite::OptionalExtension;

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS reply_candidates(
        owner TEXT NOT NULL,bv TEXT NOT NULL,id TEXT NOT NULL,skipped INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(owner,bv,id));
        CREATE INDEX IF NOT EXISTS reply_by_target ON reply_candidates(bv,id);
        CREATE TABLE IF NOT EXISTS reply_scans(owner TEXT PRIMARY KEY,name TEXT,stamp TEXT);
        CREATE TRIGGER IF NOT EXISTS drop_reply_candidate AFTER DELETE ON comments BEGIN
          DELETE FROM reply_candidates WHERE bv=OLD.bv AND id=OLD.id;
        END;
        CREATE TRIGGER IF NOT EXISTS reset_reply_candidate AFTER UPDATE OF body,uid ON comments
        WHEN OLD.body<>NEW.body OR OLD.uid<>NEW.uid BEGIN
          DELETE FROM reply_candidates WHERE bv=OLD.bv AND id=OLD.id;
        END;")?;
    Ok(())
}
pub const PAGE: usize = 15;
pub struct Entry {
    pub target: Row,
    pub parent: Option<Row>,
    pub draft: String,
    pub delivery: Option<(String, String, String)>,
    pub role: Option<roles::Stamp>,
}
impl Store {
    pub fn reply_rules(&self, owner: &str) -> Result<Rules> {
        self.pref(&format!("reply_rules_v1/{owner}"))
    }
    pub fn save_rules(&self, owner: &str, r: &Rules) -> Result<()> {
        r.validate()?;
        self.put(&format!("reply_rules_v1/{owner}"), r)
    }
    pub fn replies_paused(&self) -> Result<bool> {
        self.pref("pause_replies")
    }
    pub fn pause_replies(&self, on: bool) -> Result<()> {
        self.put("pause_replies", &on)
    }
    pub fn last_scan(&self, owner: &str, name: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT stamp FROM reply_scans WHERE owner=? AND name=?",
                params![owner, name],
                |r| r.get(0),
            )
            .optional()?)
    }
    pub fn scan_candidates(&self, owner: &str, name: &str) -> Result<usize> {
        ensure!(
            !owner.is_empty()
                && owner.bytes().all(|c| c.is_ascii_digit())
                && !name.trim().is_empty(),
            "请先登录并核对账号昵称"
        );
        let tx = self.0.unchecked_transaction()?;
        tx.execute("DELETE FROM reply_candidates WHERE owner=?1 AND NOT EXISTS (SELECT 1 FROM reply_scans WHERE owner=?1 AND name=?2)",params![owner,name])?;
        let mut added = 0;
        {
            let mut query =
                tx.prepare("SELECT bv,id,body FROM comments WHERE uid<>? AND instr(body,?)>0")?;
            let mut rows = query.query(params![owner, format!("@{name}")])?;
            let mut add =
                tx.prepare("INSERT OR IGNORE INTO reply_candidates(owner,bv,id) VALUES(?,?,?)")?;
            while let Some(row) = rows.next()? {
                if candidate(row.get_ref(2)?.as_str()?, name) {
                    added += add.execute(params![
                        owner,
                        row.get_ref(0)?.as_str()?,
                        row.get_ref(1)?.as_str()?
                    ])?;
                }
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO reply_scans VALUES(?,?,datetime('now','+8 hours'))",
            params![owner, name],
        )?;
        tx.commit()?;
        Ok(added)
    }
    pub fn skip_candidate(&self, owner: &str, row: &Row, skip: bool) -> Result<()> {
        ensure!(
            self.0.execute(
                "UPDATE reply_candidates SET skipped=? WHERE owner=? AND bv=? AND id=?",
                params![skip, owner, row.bv, row.item.id]
            )? == 1,
            "原评论已变更，请重新扫描"
        );
        Ok(())
    }
    pub fn inbox(
        &self,
        owner: &str,
        name: &str,
        tab: u8,
        page: usize,
    ) -> Result<(usize, Vec<Entry>)> {
        let drafts = matches!(tab, 1 | 4);
        let from = if tab == 4 {
            "FROM reply_drafts d JOIN comments c ON c.bv=d.bv AND c.id=d.id JOIN videos v ON v.bv=c.bv JOIN reply_guard g ON g.owner=d.owner AND g.bv=d.bv AND g.id=d.id WHERE d.owner=?1"
        } else if tab == 1 {
            "FROM reply_drafts d JOIN comments c ON c.bv=d.bv AND c.id=d.id JOIN videos v ON v.bv=c.bv WHERE d.owner=?1 AND trim(d.body)<>'' AND NOT EXISTS(SELECT 1 FROM reply_guard g WHERE g.owner=d.owner AND g.bv=d.bv AND g.id=d.id)"
        } else {
            "FROM reply_candidates x JOIN comments c ON c.bv=x.bv AND c.id=x.id JOIN videos v ON v.bv=c.bv
            JOIN reply_scans s ON s.owner=x.owner LEFT JOIN reply_drafts d ON d.owner=x.owner AND d.bv=x.bv AND d.id=x.id
            WHERE x.owner=?1 AND s.name=?2 AND x.skipped=?3 AND trim(coalesce(d.body,''))='' AND NOT EXISTS(SELECT 1 FROM reply_guard g WHERE g.owner=x.owner AND g.bv=x.bv AND g.id=x.id)"
        };
        let order = if tab == 4 {
            "g.stamp DESC,d.rowid DESC"
        } else if tab == 1 {
            "d.rowid DESC"
        } else {
            "c.time DESC,c.rowid DESC"
        };
        let mut args: Vec<rusqlite::types::Value> = vec![owner.to_owned().into()];
        if !drafts {
            args.extend([name.to_owned().into(), i64::from(tab == 2).into()]);
        }
        let count = self.0.query_row(
            &format!("SELECT count(*) {from}"),
            rusqlite::params_from_iter(&args),
            |r| r.get(0),
        )?;
        let mut q=self.0.prepare(&format!("SELECT c.bv,v.title,c.id,c.uid,c.name,c.body,c.root,c.parent,c.time,c.likes,NULL,coalesce(d.body,'') {from} ORDER BY {order} LIMIT {PAGE} OFFSET {}",page*PAGE))?;
        let mut rows = q.query(rusqlite::params_from_iter(&args))?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let target = read_row(row)?;
            let role = self.draft_role(owner, &target.bv, &target.item.id)?;
            let parent = self.find(&target.bv, &target.item.parent)?;
            let delivery = if tab == 4 {
                self.0.query_row("SELECT state,receipt,datetime(stamp,'unixepoch','+8 hours') FROM reply_guard WHERE owner=? AND bv=? AND id=?",params![owner,target.bv,target.item.id],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?
            } else {
                None
            };
            entries.push(Entry {
                delivery,
                parent,
                target,
                draft: row.get(11)?,
                role,
            });
        }
        Ok((count, entries))
    }
}

#[test]
fn v2_mention_inbox() -> Result<()> {
    let db = Store::open(":memory:")?;
    db.0.execute_batch(
        "INSERT INTO videos VALUES('v','标题',4,0);
    INSERT INTO comments VALUES('v','1','42','作者','@小王 看看','','','今天',0),
    ('v','2','23','小王','@小王 自己','','','今天',0),
    ('v','3','42','作者','回复 @小王：谢谢','2','2','今天',0),
    ('v','4','42','作者','@小王子 你好','','','今天',0);",
    )?;
    assert!(db.scan_candidates("guest", "小王").is_err());
    assert_eq!(db.scan_candidates("23", "小王")?, 1);
    assert_eq!(db.scan_candidates("23", "小王")?, 0);
    let (n, list) = db.inbox("23", "小王", 0, 0)?;
    assert_eq!(n, 1);
    assert_eq!(db.inbox("23", "新名字", 0, 0)?.0, 0);
    assert_eq!(db.inbox("24", "小王", 0, 0)?.0, 0);
    db.skip_candidate("23", &list[0].target, true)?;
    db.scan_candidates("23", "小王")?;
    assert_eq!(db.inbox("23", "小王", 2, 0)?.0, 1);
    db.skip_candidate("23", &list[0].target, false)?;
    db.save_reply("23", ("v", "1"), "回答", &[], "x", None)?;
    assert_eq!(db.inbox("23", "小王", 0, 0)?.0, 0);
    assert_eq!(db.inbox("23", "小王", 1, 0)?.0, 1);
    assert_eq!(db.inbox("24", "小王", 1, 0)?.0, 0);
    db.0.execute("UPDATE comments SET body='已编辑' WHERE id='1'", [])?;
    db.save_reply("23", ("v", "1"), "", &[], "x", None)?;
    assert_eq!(db.inbox("23", "小王", 0, 0)?.0, 0);
    let rules = Rules {
        simulate: true,
        ..Default::default()
    };
    db.save_rules("23", &rules)?;
    db.pause_replies(true)?;
    assert!(db.replies_paused()?);
    assert_eq!(db.reply_rules("23")?, rules);
    assert!(!db.reply_rules("24")?.simulate);
    Ok(())
}

#[test]
#[ignore = "40 万条本机候选扫描"]
fn v2_mention_volume() -> Result<()> {
    let db = Store::open(":memory:")?;
    db.0.execute_batch("INSERT INTO videos VALUES('BV1pjmDznE1N','模拟视频',400000,0);
        WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<400000)
        INSERT INTO comments SELECT 'BV1pjmDznE1N',CAST(i AS TEXT),'42','样本',
        CASE WHEN i%1000=0 THEN '@旅行者 这是什么任务？' ELSE '谢谢你的解释。' END,'','','2026-12-20 12:00',0 FROM n;")?;
    let now = std::time::Instant::now();
    assert_eq!(db.scan_candidates("23", "旅行者")?, 400);
    let duration = now.elapsed();
    let (count, rows) = db.inbox("23", "旅行者", 0, 0)?;
    assert_eq!((count, rows.len()), (400, PAGE));
    eprintln!(
        "400000 条扫描 {duration:?}，首次分页 {:?}",
        now.elapsed() - duration
    );
    assert_eq!(db.scan_candidates("23", "旅行者")?, 0);
    Ok(())
}
