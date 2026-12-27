use super::*;
use crate::search::Hit;
use rusqlite::OptionalExtension;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Policy {
    pub limit: usize,
    pub minutes: u64,
    pub full: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            limit: 500,
            minutes: 10,
            full: false,
        }
    }
}
impl Policy {
    pub fn validate(self) -> Result<Self> {
        ensure!(
            (1..=50000).contains(&self.limit),
            "新增条数请输入 1 到 50000 的整数"
        );
        ensure!(
            (1..=120).contains(&self.minutes),
            "分钟数请输入 1 到 120 的整数"
        );
        Ok(self)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    pub bv: String,
    pub reason: String,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Cursor {
    pub count: usize,
    pub number: usize,
    pub first: Vec<String>,
    pub last: Vec<String>,
}
pub type Cursors = std::collections::HashMap<String, Cursor>;

#[derive(Default)]
pub struct Snapshot {
    pub marks: Threads,
    pub cursors: Cursors,
    pub incremental: bool,
    pub existing: std::collections::HashSet<String>,
}
impl Store {
    pub(super) fn pref<T: serde::de::DeserializeOwned + Default>(&self, key: &str) -> Result<T> {
        let raw: Option<String> = self
            .0
            .query_row("SELECT value FROM preferences WHERE key=?", [key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(match raw {
            Some(s) => serde_json::from_str(&s)?,
            None => T::default(),
        })
    }
    pub(super) fn put(&self, key: &str, v: &impl Serialize) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO preferences VALUES(?,?)",
            params![key, serde_json::to_string(v)?],
        )?;
        Ok(())
    }
    pub fn policy(&self) -> Result<Policy> {
        self.pref::<Policy>("capture_policy")?.validate()
    }
    pub fn set_policy(&self, policy: Policy) -> Result<()> {
        self.put("capture_policy", &policy.validate()?)
    }
    pub fn blocked(&self) -> Result<Option<Block>> {
        self.pref("capture_block")
    }
    pub fn set_block(&self, block: Option<&Block>) -> Result<()> {
        self.put("capture_block", &block)
    }

    // Enqueuing before navigation also covers videos with no saved rows yet.
    pub fn enqueue(&self, account: Option<&str>, videos: &[Hit]) -> Result<()> {
        self.in_queue_transaction(|| self.insert_queue(account, videos))
    }

    pub(crate) fn in_queue_transaction<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let tx = self.0.unchecked_transaction()?;
        let result = work()?;
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn insert_queue(&self, account: Option<&str>, videos: &[Hit]) -> Result<()> {
        let mut insert = self
            .0
            .prepare_cached("INSERT OR IGNORE INTO sync_queue(account,bv,title) VALUES(?,?,?)")?;
        for video in videos {
            parse_bv(&video.bv)?;
            insert.execute(params![account.unwrap_or_default(), video.bv, video.title])?;
        }
        Ok(())
    }
    pub fn dequeue(&self, account: Option<&str>, bv: &str) -> Result<()> {
        self.0.execute(
            "DELETE FROM sync_queue WHERE account=? AND bv=?",
            [account.unwrap_or_default(), bv],
        )?;
        Ok(())
    }
    pub fn queue(&self, account: Option<&str>) -> Result<Vec<Hit>> {
        let mut q = self.0.prepare_cached(
            "SELECT q.bv,coalesce(nullif(v.title,''),nullif(q.title,''),q.bv)
            FROM sync_queue q LEFT JOIN videos v ON q.bv=v.bv WHERE q.account=? ORDER BY q.rowid",
        )?;
        Ok(q.query_map([account.unwrap_or_default()], |r| {
            Ok(Hit {
                bv: r.get(0)?,
                title: r.get(1)?,
                ..Default::default()
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn snapshot(&self, bv: &str, account: Option<&str>, full: bool) -> Result<Snapshot> {
        let mut s = self.resume_state(bv, account, full)?;
        let mut q = self
            .0
            .prepare_cached("SELECT id FROM comments WHERE bv=?")?;
        s.existing = q
            .query_map([bv], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(s)
    }
    pub(crate) fn capture_snapshot(
        &self,
        bv: &str,
        account: Option<&str>,
        full: bool,
    ) -> Result<(Snapshot, Option<std::path::PathBuf>)> {
        match self.database_path() {
            Some(path) => Ok((self.resume_state(bv, account, full)?, Some(path))),
            None => Ok((self.snapshot(bv, account, full)?, None)),
        }
    }
    pub(crate) fn known_on_page(&self, bv: &str, ids: &[&str]) -> Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut q = self.0.prepare_cached(
            "SELECT id FROM comments WHERE bv=?1 AND id IN (SELECT value FROM json_each(?2))",
        )?;
        Ok(
            q.query_map(params![bv, serde_json::to_string(ids)?], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?,
        )
    }
    fn resume_state(&self, bv: &str, account: Option<&str>, full: bool) -> Result<Snapshot> {
        let mut s = Snapshot::default();
        if let Some(uid) = account {
            let key = [uid, bv];
            let state: Option<i64> = self
                .0
                .query_row(
                    "SELECT qty FROM sync_progress WHERE account=? AND bv=? AND root=''",
                    key,
                    |r| r.get(0),
                )
                .optional()?;
            s.incremental = !full && state == Some(-1);
            if full && state != Some(1) {
                // A new full pass ignores previously verified threads. A paused one keeps its own marks.
                let tx = self.0.unchecked_transaction()?;
                tx.execute("DELETE FROM sync_progress WHERE account=? AND bv=?", key)?;
                tx.execute("DELETE FROM reply_cursors WHERE account=? AND bv=?", key)?;
                tx.execute("INSERT INTO sync_progress VALUES(?,?,'',1)", key)?;
                tx.commit()?;
            } else {
                s.marks = self.resume(bv, account)?;
                let mut q = self.0.prepare_cached(
                    "SELECT root,cursor FROM reply_cursors WHERE account=? AND bv=?",
                )?;
                let mut rows = q.query(key)?;
                while let Some(r) = rows.next()? {
                    s.cursors
                        .insert(r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?)?);
                }
            }
        }
        Ok(s)
    }
}

// Store only anchors whose reply IDs were actually committed, even on a truncated page.
pub(super) fn checkpoint(tx: &rusqlite::Transaction<'_>, p: &Page) -> Result<bool> {
    let mark = &p.checkpoint;
    if mark.account.is_empty() {
        return Ok(false);
    }
    let key = [mark.account.as_str(), p.bv.as_str()];
    let state = if mark.finished {
        -1
    } else {
        i32::from(mark.full)
    };
    let changed = tx.execute(
        "INSERT INTO sync_progress VALUES(?,?,'',?)
        ON CONFLICT(account,bv,root) DO UPDATE SET qty=excluded.qty WHERE qty<>excluded.qty",
        params![mark.account, p.bv, state],
    )? > 0;
    for (root, n) in &mark.changes {
        let args = [key[0], key[1], root];
        if *n == 0 {
            tx.execute(
                "DELETE FROM sync_progress WHERE account=? AND bv=? AND root=?",
                args,
            )?;
        } else {
            tx.execute(
                "INSERT OR REPLACE INTO sync_progress VALUES(?,?,?,?)",
                params![mark.account, p.bv, root, n],
            )?;
        }
        tx.execute(
            "DELETE FROM reply_cursors WHERE account=? AND bv=? AND root=?",
            args,
        )?;
    }
    for (root, c) in &p.cursors {
        if mark.changes.get(root).is_some_and(|n| *n > 0) {
            continue;
        }
        if c.number == 0 {
            tx.execute(
                "DELETE FROM reply_cursors WHERE account=? AND bv=? AND root=?",
                params![mark.account, p.bv, root],
            )?;
            continue;
        }
        let mut check = tx.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM comments WHERE bv=? AND root=? AND id=?)",
        )?;
        let mut valid = !c.first.is_empty()
            && c.first.len() == c.last.len()
            && c.number.saturating_mul(c.first.len()) <= c.count;
        for id in c.first.iter().chain(&c.last) {
            valid &= check.query_row([&p.bv, root, id], |r| r.get::<_, bool>(0))?;
        }
        if valid {
            let total: usize = tx.query_row(
                "SELECT count(*) FROM comments WHERE bv=? AND root=?",
                params![p.bv, root],
                |r| r.get(0),
            )?;
            valid = total >= c.number * c.first.len();
        }
        if valid {
            tx.execute(
                "INSERT OR REPLACE INTO reply_cursors VALUES(?,?,?,?)",
                params![mark.account, p.bv, root, serde_json::to_string(c)?],
            )?;
        }
    }
    Ok(changed)
}
