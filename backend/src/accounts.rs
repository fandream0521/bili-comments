use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use std::path::PathBuf;

#[derive(serde::Deserialize, Debug, Clone)]
pub struct Identity {
    pub uid: String,
    pub name: String,
}
pub struct Account {
    pub id: i64,
    pub identity: Identity,
}
pub struct Accounts {
    root: PathBuf,
    db: Connection,
    pub saved: Vec<Account>,
    active: Option<i64>,
}
impl Accounts {
    pub fn open(root: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&root)?;
        let db = Connection::open(root.join("accounts.db"))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS profiles(
            id INTEGER PRIMARY KEY AUTOINCREMENT, uid TEXT UNIQUE, name TEXT, state TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS startup(
            slot INTEGER PRIMARY KEY CHECK(slot=1), profile_id INTEGER
        );",
        )?;
        let active = db.query_row(
            "SELECT (SELECT profile_id FROM startup WHERE slot=1)",
            [],
            |row| row.get(0),
        )?;
        let mut a = Self {
            root,
            db,
            saved: vec![],
            active,
        };
        a.reload()?;
        a.cleanup()?;
        Ok(a)
    }
    fn reload(&mut self) -> Result<()> {
        let mut q = self
            .db
            .prepare("SELECT id,uid,name FROM profiles WHERE state='saved' ORDER BY id DESC")?;
        self.saved = q
            .query_map([], |r| {
                Ok(Account {
                    id: r.get(0)?,
                    identity: Identity {
                        uid: r.get(1)?,
                        name: r.get(2)?,
                    },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        if self.current().is_none() {
            self.active = None;
        }
        Ok(())
    }
    pub fn current(&self) -> Option<&Account> {
        self.saved.iter().find(|a| Some(a.id) == self.active)
    }
    fn remember(db: &Connection, id: Option<i64>) -> Result<()> {
        db.execute(
            "INSERT OR REPLACE INTO startup(slot,profile_id) VALUES(1,?)",
            [id],
        )?;
        Ok(())
    }
    pub fn select(&mut self, id: Option<i64>) -> Result<()> {
        ensure!(
            id.is_none() || self.saved.iter().any(|a| Some(a.id) == id),
            "该账号已移除"
        );
        Self::remember(&self.db, id)?;
        self.active = id;
        Ok(())
    }
    pub fn profile(&self) -> PathBuf {
        self.current()
            .map(|a| self.dir(a.id))
            .unwrap_or_else(|| self.root.join("guest"))
    }
    pub fn dir(&self, id: i64) -> PathBuf {
        self.root.join(format!("profile-{id}"))
    }
    pub fn reserve(&self) -> Result<i64> {
        loop {
            self.db
                .execute("INSERT INTO profiles(state) VALUES('pending')", [])?;
            let id = self.db.last_insert_rowid();
            match std::fs::create_dir(self.dir(id)) {
                Ok(()) => return Ok(id),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
    pub fn save(&mut self, id: i64, who: Identity) -> Result<()> {
        ensure!(
            who.uid.parse::<u64>().is_ok_and(|n| n > 0) && !who.name.trim().is_empty(),
            "未识别到有效的 B 站账号"
        );
        let tx = self.db.transaction()?;
        tx.execute(
            "UPDATE profiles SET state='retired',uid=NULL,name=NULL WHERE uid=?",
            [&who.uid],
        )?;
        ensure!(
            tx.execute(
                "UPDATE profiles SET state='saved',uid=?,name=? WHERE id=? AND state='pending'",
                params![who.uid, who.name, id]
            )? == 1,
            "登录请求已结束"
        );
        Self::remember(&tx, Some(id))?;
        tx.commit()?;
        self.active = Some(id);
        self.reload()?;
        self.cleanup()
    }
    pub fn remove(&mut self, id: i64) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute(
            "UPDATE profiles SET state='retired',uid=NULL,name=NULL WHERE id=?",
            [id],
        )?;
        tx.execute("DELETE FROM startup WHERE profile_id=?", [id])?;
        tx.commit()?;
        self.reload()?;
        self.cleanup()
    }
    // Retain the tombstone while WebView2 still has files open. Retry on next launch.
    fn cleanup(&self) -> Result<()> {
        let ids = self
            .db
            .prepare("SELECT id FROM profiles WHERE state='retired'")?
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            let dir = self.dir(id);
            if !dir.exists()
                || (dir.canonicalize()?.parent() == Some(self.root.canonicalize()?.as_path())
                    && std::fs::remove_dir_all(&dir).is_ok())
            {
                self.db
                    .execute("DELETE FROM profiles WHERE id=? AND state='retired'", [id])?;
            }
        }
        Ok(())
    }
}
