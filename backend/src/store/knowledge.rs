use super::*;
use crate::knowledge::*;
use rusqlite::OptionalExtension;
// Keep contiguous bigrams together for phrase lookup, then index distinct
// individual characters so a one-character name like 琴 is searchable too.
fn indexed(s: &str) -> String {
    let mut text = terms(s);
    let mut seen = std::collections::HashSet::new();
    for c in s.chars().filter(|c| !c.is_ascii() && c.is_alphanumeric()) {
        if seen.insert(c) {
            text.push(' ');
            text.push(c);
        }
    }
    text
}
pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS kb_docs(
 owner TEXT,doc TEXT,title TEXT,chapter TEXT,head INTEGER,live INTEGER DEFAULT 0,qty INTEGER,
 active INTEGER DEFAULT 0,publish INTEGER DEFAULT 0,remote INTEGER DEFAULT 0,auto INTEGER DEFAULT 0,
 reader TEXT DEFAULT '',bv TEXT DEFAULT '',expires INTEGER DEFAULT 0,PRIMARY KEY(owner,doc));
 CREATE TABLE IF NOT EXISTS kb_versions(owner TEXT,doc TEXT,rev INTEGER,data TEXT,stamp INTEGER DEFAULT(unixepoch()),PRIMARY KEY(owner,doc,rev));
 CREATE TABLE IF NOT EXISTS kb_origins(owner TEXT,doc TEXT,rev INTEGER,origin TEXT NOT NULL,PRIMARY KEY(owner,doc,rev));
 CREATE TABLE IF NOT EXISTS kb_chunks(owner TEXT,doc TEXT,rev INTEGER,node INTEGER,line TEXT,title TEXT,chapter TEXT,quest INTEGER,UNIQUE(owner,doc,rev,node));
 CREATE VIRTUAL TABLE IF NOT EXISTS kb_fts USING fts5(title_terms,alias_terms,body_terms);
 CREATE TABLE IF NOT EXISTS reply_drafts(owner TEXT,bv TEXT,id TEXT,body TEXT,refs TEXT,context TEXT,PRIMARY KEY(owner,bv,id));")?;
    Ok(())
}
mod versions;
fn append_version(
    tx: &Connection,
    owner: &str,
    key: &str,
    rev: i64,
    d: &Document,
    raw: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO kb_versions(owner,doc,rev,data) VALUES(?,?,?,?)",
        params![owner, key, rev, raw],
    )?;
    if let Some(o) = &d.origin {
        tx.execute(
            "INSERT INTO kb_origins VALUES(?,?,?,?)",
            params![owner, key, rev, serde_json::to_string(o)?],
        )?;
    }
    tx.execute("INSERT INTO kb_docs(owner,doc,title,chapter,head,qty) VALUES(?,?,?,?,?,?) ON CONFLICT(owner,doc) DO UPDATE SET head=excluded.head,title=excluded.title,chapter=excluded.chapter,qty=excluded.qty",params![owner,key,d.title,d.chapter,rev,d.lines.len()])?;
    Ok(())
}

impl Store {
    pub fn stage_docs(&mut self, owner: &str, docs: &[Document]) -> Result<usize> {
        ensure!(!owner.is_empty(), "账号未确定");
        let tx = self.0.transaction()?;
        let mut changed = 0;
        for d in docs {
            ensure!(
                !d.title.trim().is_empty() && !d.lines.is_empty(),
                "标题和正文不能为空"
            );
            let key = d.key();
            let raw = serde_json::to_string(d)?;
            let old:Option<(i64,String)>=tx.query_row("SELECT rev,data FROM kb_versions WHERE owner=? AND doc=? ORDER BY rev DESC LIMIT 1",params![owner,key],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            if old.as_ref().is_some_and(|(_, s)| s == &raw) {
                continue;
            }
            if let Some((_, previous)) = &old
                && d.origin.is_some()
            {
                let mut old_doc: Document = serde_json::from_str(previous)?;
                // A new repository commit may have changed only unrelated files.
                if old_doc.origin.as_ref().is_some_and(|o| o.online()) {
                    old_doc.origin = d.origin.clone();
                    if old_doc == *d {
                        continue;
                    }
                }
            }
            let rev = old.map_or(1, |(v, _)| v + 1);
            append_version(&tx, owner, &key, rev, d, &raw)?;
            changed += 1;
        }
        tx.commit()?;
        Ok(changed)
    }
    pub fn documents(&self, owner: &str) -> Result<Vec<Summary>> {
        let mut q=self.0.prepare("SELECT doc,title,chapter,head,live,qty,active,publish,remote,auto,reader,bv,expires FROM kb_docs WHERE owner=? ORDER BY head>live DESC,rowid DESC")?;
        Ok(q.query_map([owner], |r| {
            Ok(Summary {
                key: r.get(0)?,
                title: r.get(1)?,
                chapter: r.get(2)?,
                head: r.get(3)?,
                live: r.get(4)?,
                count: r.get(5)?,
                policy: Policy {
                    active: r.get(6)?,
                    publish: r.get(7)?,
                    remote: r.get(8)?,
                    auto: r.get(9)?,
                    reader: r.get(10)?,
                    bv: r.get(11)?,
                    expires: r.get(12)?,
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn version(&self, owner: &str, key: &str, rev: i64) -> Result<Document> {
        let data: String = self.0.query_row(
            "SELECT data FROM kb_versions WHERE owner=? AND doc=? AND rev=?",
            params![owner, key, rev],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&data)?)
    }
    pub fn review(&mut self, owner: &str, key: &str, rev: i64, p: &Policy) -> Result<()> {
        if !p.reader.is_empty() {
            ensure!(
                p.reader.bytes().all(|b| b.is_ascii_digit()) && p.reader != "0",
                "请输入共享对象的数字 UID"
            );
        }
        if !p.bv.is_empty() {
            ensure!(parse_bv(&p.bv)? == p.bv, "请输入完整 BV 号");
        }
        let tx = self.0.transaction()?;
        apply_review(&tx, owner, key, rev, p)?;
        tx.commit()?;
        Ok(())
    }

    pub fn review_connection(&self) -> Result<Option<Store>> {
        let Some(path) = self.0.path().filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Ok(Some(Store(conn)))
    }

    pub fn review_many(
        &mut self,
        owner: &str,
        selection: &[Summary],
        publish: bool,
        remote: bool,
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<()> {
        ensure!(
            !owner.is_empty() && !selection.is_empty(),
            "请选择待审核资料"
        );
        let tx = rusqlite::Transaction::new_unchecked(
            &self.0,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let now: i64 = tx.query_row("SELECT unixepoch()", [], |r| r.get(0))?;
        let mut current = self
            .documents(owner)?
            .into_iter()
            .map(|d| (d.key.clone(), d))
            .collect::<std::collections::HashMap<_, _>>();
        for d in selection {
            ensure!(
                current.remove(&d.key).as_ref() == Some(d) && d.batch_eligible(now),
                "「{}」版本、权限或状态已变化，请重新选择",
                d.title
            );
        }
        for (i, d) in selection.iter().enumerate() {
            ensure!(progress(i), "已取消整批审核");
            let policy = Policy {
                active: true,
                publish,
                remote,
                bv: d.policy.bv.clone(),
                expires: d.policy.expires,
                ..Default::default()
            };
            apply_review(&tx, owner, &d.key, d.head, &policy)?;
        }
        ensure!(progress(selection.len()), "已取消整批审核");
        tx.commit()?;
        Ok(())
    }
    pub fn disable_doc(&self, owner: &str, key: &str) -> Result<()> {
        self.0.execute("UPDATE kb_docs SET active=0,reader='',publish=0,remote=0,auto=0 WHERE owner=? AND doc=?",params![owner,key])?;
        Ok(())
    }
}

fn apply_review(tx: &Connection, owner: &str, key: &str, rev: i64, p: &Policy) -> Result<()> {
    let data: String = tx.query_row(
        "SELECT data FROM kb_versions WHERE owner=? AND doc=? AND rev=?",
        params![owner, key, rev],
        |r| r.get(0),
    )?;
    let doc: Document = serde_json::from_str(&data)?;
    ensure!(
        doc.key() == key && !doc.lines.is_empty(),
        "资料标识或正文无效，请重新导入"
    );
    let updated=tx.execute("UPDATE kb_docs SET live=?,active=?,publish=?,remote=?,auto=?,reader=?,bv=?,expires=? WHERE owner=? AND doc=? AND head=?",params![rev,p.active,p.publish,p.remote,p.auto,p.reader,p.bv,p.expires,owner,key,rev])?;
    ensure!(updated == 1, "已有更新，请重新审核");
    tx.execute(
        "DELETE FROM kb_fts WHERE rowid IN(SELECT rowid FROM kb_chunks WHERE owner=? AND doc=?)",
        params![owner, key],
    )?;
    tx.execute(
        "DELETE FROM kb_chunks WHERE owner=? AND doc=?",
        params![owner, key],
    )?;
    if p.active {
        index_document(tx, owner, key, rev, &doc)?;
    }
    Ok(())
}

fn index_document(tx: &Connection, owner: &str, key: &str, rev: i64, doc: &Document) -> Result<()> {
    let title = indexed(&format!("{} {}", doc.title, doc.chapter));
    let mut add = tx.prepare("INSERT INTO kb_chunks VALUES(?,?,?,?,?,?,?,?)")?;
    let mut index =
        tx.prepare("INSERT INTO kb_fts(rowid,title_terms,alias_terms,body_terms) VALUES(?,?,?,?)")?;
    for line in &doc.lines {
        add.execute(params![
            owner,
            key,
            rev,
            line.id,
            serde_json::to_string(line)?,
            doc.title,
            doc.chapter,
            doc.quest
        ])?;
        index.execute(params![
            tx.last_insert_rowid(),
            title,
            indexed(&format!("{} {}", doc.tags, line.who)),
            indexed(&line.body)
        ])?;
    }
    Ok(())
}
pub(super) fn rebuild(tx: &Connection) -> Result<()> {
    tx.execute("DELETE FROM kb_fts", [])?;
    tx.execute("DELETE FROM kb_chunks", [])?;
    let mut stmt=tx.prepare("SELECT d.owner,d.doc,d.live,v.data FROM kb_docs d LEFT JOIN kb_versions v ON d.owner=v.owner AND d.doc=v.doc AND d.live=v.rev WHERE d.active=1")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let doc: Document = serde_json::from_str(&row.get::<_, String>(3)?)?;
        let key: String = row.get(1)?;
        ensure!(doc.key() == key, "资料标识与已审核版本不符");
        index_document(tx, &row.get::<_, String>(0)?, &key, row.get(2)?, &doc)?;
    }
    Ok(())
}
mod retrieval;
impl Store {
    pub fn save_reply(
        &self,
        user: &str,
        (bv, id): (&str, &str),
        body: &str,
        refs: &[Hit],
        context: &str,
        role: Option<&roles::Stamp>,
    ) -> Result<()> {
        let keys: Vec<_> = refs
            .iter()
            .map(|h| (&h.owner, &h.key, h.rev, h.line.id))
            .collect();
        let tx = self.0.unchecked_transaction()?;
        ensure!(!tx.query_row("SELECT EXISTS(SELECT 1 FROM reply_guard WHERE owner=? AND bv=? AND id=? AND state IN ('sending','sent','unknown'))",params![user,bv,id],|r|r.get::<_,bool>(0))?,"已提交或待核实的回复不能覆盖");
        tx.execute(
            "INSERT OR REPLACE INTO reply_drafts VALUES(?,?,?,?,?,?)",
            params![user, bv, id, body, serde_json::to_string(&keys)?, context],
        )?;
        if let Some(stamp) = role.filter(|_| !body.trim().is_empty()) {
            tx.execute(
                "INSERT INTO reply_draft_roles(owner,bv,id,stamp) VALUES(?,?,?,?)",
                params![user, bv, id, serde_json::to_string(stamp)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn read_reply(
        &self,
        user: &str,
        bv: &str,
        id: &str,
        context: &str,
    ) -> Result<(String, Vec<Hit>, bool)> {
        let row: Option<(String, String, String)> = self
            .0
            .query_row(
                "SELECT body,refs,context FROM reply_drafts WHERE owner=? AND bv=? AND id=?",
                params![user, bv, id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((body, refs, old)) = row else {
            return Ok(Default::default());
        };
        let keys: Vec<(String, String, i64, u64)> = serde_json::from_str(&refs)?;
        let mut out = Vec::new();
        let mut stale = old != context;
        for (owner, key, rev, id) in keys {
            let h = Hit {
                origin: None,
                owner,
                key,
                rev,
                title: String::new(),
                chapter: String::new(),
                quest: None,
                line: Default::default(),
            };
            if let Some(r) = self.resolve(user, bv, &h, id, false)? {
                out.push(r)
            } else {
                stale = true
            }
        }
        Ok((body, out, stale))
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    fn notes(n: usize) -> Vec<Document> {
        (0..n)
            .map(|i| {
                Document::note(
                    &format!("蒙德任务 {i}"),
                    "对白",
                    &format!("安柏赠送风之翼。第 {i} 份。"),
                )
            })
            .collect()
    }

    #[test]
    fn batch_review_scope_and_updated_permissions() -> Result<()> {
        let mut db = Store::open(":memory:")?;
        let docs = notes(4);
        db.stage_docs("23", &docs)?;
        db.stage_docs("42", &docs)?;
        let bv = "BV1pjmDznE1N";
        let policy = Policy {
            active: true,
            publish: true,
            remote: true,
            auto: true,
            reader: "42".into(),
            bv: bv.into(),
            expires: 4102444800,
        };
        db.review("23", &docs[0].key(), 1, &policy)?;
        db.review("23", &docs[1].key(), 1, &policy)?;
        let mut updated = docs[0].clone();
        updated.lines[0].body = "最新对白".into();
        db.stage_docs("23", &[updated])?;
        let pending = db
            .documents("23")?
            .into_iter()
            .filter(|d| d.head > d.live)
            .collect::<Vec<_>>();
        assert_eq!(pending.len(), 3);
        db.review_many("23", &pending, false, false, |_| true)?;
        let reviewed = db.documents("23")?;
        let d = reviewed.iter().find(|d| d.key == docs[0].key()).unwrap();
        assert_eq!(d.live, 2);
        assert_eq!(
            d.policy,
            Policy {
                active: true,
                bv: bv.into(),
                expires: policy.expires,
                ..Default::default()
            }
        );
        assert_eq!(
            reviewed
                .iter()
                .find(|d| d.key == docs[1].key())
                .unwrap()
                .policy,
            policy
        );
        assert_eq!(db.lookup("23", bv, "最新对白", "", false)?.len(), 1);
        assert!(db.lookup("23", bv, "最新对白", "", true)?.is_empty());
        assert!(db.lookup("23", "", "最新对白", "", false)?.is_empty());
        assert!(db.lookup("42", bv, "最新对白", "", false)?.is_empty());
        assert_eq!(db.lookup("23", bv, "风之翼", "", false)?.len(), 3);
        assert!(db.documents("42")?.iter().all(|d| d.live == 0));
        assert!(
            db.review_many("23", &pending, true, true, |_| true)
                .is_err()
        );
        assert!(
            db.review_many("23", &reviewed, true, true, |_| true)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn batch_review_rollback_and_stale_selection() -> Result<()> {
        let mut db = Store::open(":memory:")?;
        let docs = notes(5);
        db.stage_docs("guest", &docs)?;
        let selected = db.documents("guest")?;
        assert!(
            db.review_many("guest", &[], false, false, |_| true)
                .is_err()
        );
        assert!(
            db.review_many("guest", &selected, false, false, |i| i < 3)
                .is_err()
        );
        assert!(db.lookup("guest", "", "风之翼", "", false)?.is_empty());
        assert_eq!(db.documents("guest")?, selected);
        db.0.execute(
            "UPDATE kb_versions SET data='broken' WHERE doc=?",
            [&selected.last().unwrap().key],
        )?;
        assert!(
            db.review_many("guest", &selected, true, true, |_| true)
                .is_err()
        );
        assert_eq!(db.documents("guest")?, selected);
        assert_eq!(
            db.0.query_row("SELECT count(*) FROM kb_chunks", [], |r| r
                .get::<_, usize>(0))?,
            0
        );
        assert_eq!(
            db.0.query_row("SELECT count(*) FROM kb_fts", [], |r| r.get::<_, usize>(0))?,
            0
        );
        db.stage_docs("guest", &[Document::note(&selected[0].title, "", "新版")])?;
        assert!(
            db.review_many("guest", &selected, false, false, |_| true)
                .is_err()
        );
        assert!(db.documents("guest")?.iter().all(|d| d.live == 0));
        Ok(())
    }

    #[test]
    fn batch_review_file_connection_and_index() -> Result<()> {
        let file = std::env::temp_dir().join(format!(
            "bili-approve-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut db = Store::open(&file)?;
        db.stage_docs("guest", &notes(1250))?;
        let pending = db.documents("guest")?;
        let mut worker = db.review_connection()?.unwrap();
        let start = std::time::Instant::now();
        let mut done = 0;
        worker.review_many("guest", &pending, true, true, |i| {
            done = i;
            true
        })?;
        eprintln!("批量审核 {done} 份耗时 {:?}", start.elapsed());
        assert_eq!(done, 1250);
        assert!(db.documents("guest")?.iter().all(|d| d.live == 1
            && d.policy.active
            && d.policy.publish
            && d.policy.remote
            && !d.policy.auto
            && d.policy.reader.is_empty()));
        assert!(!db.lookup("guest", "", "风之翼", "", true)?.is_empty());
        drop(worker);
        drop(db);
        std::fs::remove_file(file)?;
        Ok(())
    }
}
