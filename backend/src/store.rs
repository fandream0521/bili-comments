use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
pub mod audit;
mod delivery;
mod knowledge;
pub mod maintenance;
pub(crate) mod paging;
pub mod policy;
pub mod replies;
pub mod roles;
mod sentiment;
pub mod stats;
pub mod tasks;
#[cfg(test)]
mod volume;

pub use crate::domain::{Comment, Emote, Media, Row, User, Video, parse_bv};
pub struct CommentQuery<'a> {
    pub bv: &'a str,
    pub uid: &'a str,
    pub text: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub source: &'a str,
    pub thread: bool,
}

impl<'a> CommentQuery<'a> {
    fn values(&self) -> [&'a str; 6] {
        [
            self.bv,
            self.uid,
            self.text,
            self.from,
            self.to,
            self.source,
        ]
    }
    fn sql(&self, headers: bool) -> String {
        // Bind every user value. Separate exact matches so SQLite can use
        // (bv,id), (bv,root) and the author index instead of scanning bodies.
        let video = if self.bv.is_empty() {
            "?1=''"
        } else {
            "c.bv=?1"
        };
        let author = if self.uid.is_empty() {
            "?2=''"
        } else {
            "c.uid=?2"
        };
        let search = if self.thread && !self.bv.is_empty() {
            "c.rowid IN (SELECT rowid FROM comments WHERE bv=?1 AND id=?3
              UNION ALL SELECT rowid FROM comments WHERE bv=?1 AND root=?3)"
        } else if self.thread {
            "(c.id=?3 OR c.root=?3)"
        } else if self.text.is_empty() {
            "?3=''"
        } else {
            "(?3='' OR instr(c.body,?3)>0 OR instr(v.title,?3)>0 OR instr(c.name,?3)>0
              OR c.id=?3 OR c.root=?3 OR c.bv=?3)"
        };
        let columns = if headers {
            "c.rowid,c.bv,c.id,c.root,c.time,c.likes"
        } else {
            COMMENT_COLUMNS
        };
        let media = if headers { "" } else { MEDIA_JOIN };
        format!("SELECT {columns} FROM comments c JOIN videos v ON c.bv=v.bv {media}
             WHERE {video} AND {author} AND {search}
               AND (?4='' OR (c.time>=?4 AND c.time<?5))
               AND (?6='' OR (?6='未记录来源' AND NOT EXISTS(
                   SELECT 1 FROM observations o WHERE o.bv=c.bv AND o.id=c.id))
                 OR EXISTS(SELECT 1 FROM observations o WHERE o.bv=c.bv AND o.id=c.id AND o.source=?6))
             ORDER BY c.rowid DESC")
    }
}
const COMMENT_COLUMNS: &str =
    "c.bv,v.title,c.id,c.uid,c.name,c.body,c.root,c.parent,c.time,c.likes,m.media";
const MEDIA_JOIN: &str = "LEFT JOIN comment_media m ON m.bv=c.bv AND m.id=c.id";

pub type Threads = std::collections::HashMap<String, usize>;

#[derive(Default, Debug)]
pub struct Checkpoint {
    pub account: String,
    pub attempt: i64,
    pub metrics: audit::Metrics,
    // Positive values identify verified threads. Zero invalidates a stale count.
    pub changes: Threads,
    pub finished: bool,
    pub full: bool,
}
#[derive(Deserialize, Debug)]
pub struct Page {
    pub bv: String,
    pub title: String,
    pub total: Option<i64>,
    pub gate: bool,
    pub rows: Vec<Comment>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub latest: bool,
    #[serde(default)]
    pub at_end: bool,
    #[serde(default)]
    pub aid: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub expected: Threads,
    #[serde(default)]
    pub skipped: Threads,
    #[serde(default)]
    pub cursors: policy::Cursors,
    #[serde(default)]
    pub resumed: Threads,
    #[serde(skip)]
    pub checkpoint: Checkpoint,
}
impl Page {
    pub fn status(&self) -> &'static str {
        if self.gate {
            "访客预览，更多评论需登录"
        } else if self.rows.is_empty() && self.total == Some(0) {
            "站点统计为 0"
        } else if self.rows.is_empty() {
            "未读到评论，请检查页面是否加载或要求验证"
        } else {
            "已读取页面评论"
        }
    }
}
pub struct Store(Connection);

// One accumulator per video per run. A comment can appear on many overlapping pages.
#[derive(Default)]
pub struct Changes {
    added: std::collections::HashSet<String>,
    updated: std::collections::HashSet<String>,
}
impl Changes {
    pub fn added(&self) -> usize {
        self.added.len()
    }
    pub fn updated(&self) -> usize {
        self.updated.len()
    }
}
impl Store {
    #[cfg(test)]
    pub fn users(&self) -> Result<Vec<User>> {
        self.users_in("", "", "")
    }
    pub fn users_in(&self, bv: &str, from: &str, to: &str) -> Result<Vec<User>> {
        // A single-video ranking still reports all videos in the period.
        let videos = if bv.is_empty() {
            "count(DISTINCT c.bv)"
        } else {
            "(SELECT count(DISTINCT b.bv) FROM comments b WHERE b.uid=c.uid
                      AND (?2='' OR (b.time>=?2 AND b.time<?3)))"
        };
        let scope = if bv.is_empty() { "?1=''" } else { "c.bv=?1" };
        let mut stmt = self.0.prepare_cached(&format!(
            "SELECT c.uid,
                    coalesce((SELECT name FROM comments
                              WHERE uid=c.uid AND trim(name)<>''
                              ORDER BY time DESC, rowid DESC LIMIT 1), '未命名用户'),
                    count(*), {videos}, count(*) FILTER(WHERE root=''),
                    sum(likes), coalesce(min(nullif(time,'')),''), max(time)
             FROM comments c
             WHERE uid<>'' AND uid<>'0' AND uid NOT GLOB '*[^0-9]*'
               AND {scope} AND (?2='' OR (c.time>=?2 AND c.time<?3))
             GROUP BY uid",
        ))?;
        let users = stmt.query_map([bv, from, to], |r| {
            Ok(User {
                uid: r.get(0)?,
                name: r.get(1)?,
                total: r.get(2)?,
                videos: r.get(3)?,
                roots: r.get(4)?,
                likes: r.get(5)?,
                first: r.get(6)?,
                last: r.get(7)?,
            })
        })?;
        Ok(users.collect::<rusqlite::Result<_>>()?)
    }
    pub fn author(&self, bv: &str, id: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .0
            .prepare_cached("SELECT name FROM comments WHERE bv=? AND id=?")?
            .query_row([bv, id], |row| row.get(0))
            .optional()?)
    }
    pub fn videos(&self) -> Result<Vec<Video>> {
        let mut q = self
            .0
            .prepare("SELECT bv,title,total,gate FROM videos ORDER BY rowid DESC")?;
        Ok(q.query_map([], |r| {
            Ok(Video {
                bv: r.get(0)?,
                title: r.get(1)?,
                total: r.get(2)?,
                gate: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn find(&self, bv: &str, id: &str) -> Result<Option<Row>> {
        if id.is_empty() {
            return Ok(None);
        }
        use rusqlite::OptionalExtension;
        Ok(self.0.prepare_cached("SELECT c.bv,v.title,c.id,c.uid,c.name,c.body,c.root,c.parent,c.time,c.likes,m.media FROM comments c JOIN videos v ON c.bv=v.bv LEFT JOIN comment_media m ON m.bv=c.bv AND m.id=c.id WHERE c.bv=?1 AND c.id=?2")?.query_row([bv,id],read_row).optional()?)
    }
    pub(crate) fn database_path(&self) -> Option<std::path::PathBuf> {
        self.0
            .path()
            .filter(|path| !path.is_empty())
            .map(Into::into)
    }
    pub(crate) fn reader(path: &Path) -> Result<Self> {
        Ok(Self(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?))
    }
    pub(crate) fn read_snapshot<T>(&self, read: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        let tx = self.0.unchecked_transaction()?;
        let value = read(self)?;
        tx.commit()?;
        Ok(value)
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS preferences(key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS videos(bv TEXT PRIMARY KEY,title TEXT NOT NULL,total INTEGER,gate INTEGER);
        CREATE TABLE IF NOT EXISTS comments(bv TEXT,id TEXT,uid TEXT,name TEXT,body TEXT,root TEXT,parent TEXT,time TEXT,likes INTEGER,PRIMARY KEY(bv,id));
        CREATE TABLE IF NOT EXISTS comment_media(bv TEXT,id TEXT,media TEXT NOT NULL,PRIMARY KEY(bv,id));
        CREATE INDEX IF NOT EXISTS author ON comments(uid);
        CREATE INDEX IF NOT EXISTS thread_count ON comments(bv,root);
        CREATE TABLE IF NOT EXISTS task_history(id INTEGER PRIMARY KEY,account TEXT NOT NULL,bv TEXT NOT NULL,
          title TEXT NOT NULL,state TEXT NOT NULL,note TEXT NOT NULL,stamp TEXT NOT NULL,synced TEXT);
        CREATE INDEX IF NOT EXISTS task_bv ON task_history(bv,synced);
        CREATE INDEX IF NOT EXISTS task_owner ON task_history(account,id);
        CREATE TABLE IF NOT EXISTS sync_queue(account TEXT,bv TEXT,title TEXT,UNIQUE(account,bv));
        CREATE TABLE IF NOT EXISTS reply_cursors(account TEXT,bv TEXT,root TEXT,cursor TEXT,PRIMARY KEY(account,bv,root));
        CREATE TABLE IF NOT EXISTS sync_progress(
          account TEXT NOT NULL,bv TEXT NOT NULL,root TEXT NOT NULL,qty INTEGER NOT NULL,
          PRIMARY KEY(account,bv,root)) WITHOUT ROWID;")?;
        // Import unfinished videos from builds that only saved thread progress once.
        db.execute_batch("BEGIN;
          INSERT OR IGNORE INTO sync_queue(account,bv,title)
          SELECT p.account,p.bv,v.title FROM sync_progress p JOIN videos v ON v.bv=p.bv
          WHERE p.root='' AND p.qty>=0 AND NOT EXISTS(SELECT 1 FROM preferences WHERE key='queue_v1');
          INSERT OR IGNORE INTO preferences VALUES('queue_v1','1');
          COMMIT;")?;
        audit::init(&db)?;
        knowledge::init(&db)?;
        roles::init(&db)?;
        replies::init(&db)?;
        delivery::init(&db)?;
        sentiment::init(&db)?;
        Ok(Self(db))
    }
    pub fn dark_mode(&self) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM preferences WHERE key='theme' AND value='dark')",
            [],
            |row| row.get(0),
        )?)
    }
    pub fn set_dark_mode(&self, dark: bool) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO preferences(key,value) VALUES('theme',?)",
            [if dark { "dark" } else { "light" }],
        )?;
        Ok(())
    }
    #[cfg(test)]
    pub fn save(&mut self, p: &Page) -> Result<usize> {
        let mut changes = Changes::default();
        self.merge(p, &mut changes)?;
        Ok(changes.added())
    }
    pub fn resume(&self, bv: &str, account: Option<&str>) -> Result<Threads> {
        let Some(uid) = account else {
            return Ok(Threads::new());
        };
        let mut q = self.0.prepare_cached(
            "SELECT root,qty FROM sync_progress WHERE account=? AND bv=? AND root<>''",
        )?;
        Ok(q.query_map([uid, bv], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn pending_videos(
        &self,
        account: Option<&str>,
    ) -> Result<std::collections::HashSet<String>> {
        let Some(uid) = account else {
            return Ok(Default::default());
        };
        let mut q = self.0.prepare_cached(
            "SELECT bv FROM sync_progress WHERE account=? AND root='' AND qty>=0",
        )?;
        Ok(q.query_map([uid], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn merge(&mut self, p: &Page, changes: &mut Changes) -> Result<bool> {
        parse_bv(&p.bv)?;
        let tx = self.0.transaction()?;
        let metadata = tx.execute(
            "INSERT INTO videos VALUES(?,?,?,?) ON CONFLICT(bv) DO UPDATE SET
             title=coalesce(nullif(excluded.title,''),title),
             total=coalesce(excluded.total,total),gate=excluded.gate
             WHERE (excluded.title<>'' AND title<>excluded.title)
             OR (excluded.total IS NOT NULL AND total IS NOT excluded.total) OR gate<>excluded.gate",
            params![p.bv,p.title,p.total,p.gate])?;
        let source = if p.checkpoint.attempt > 0 {
            tx.query_row("SELECT CASE WHEN account='' THEN '游客' ELSE 'UID '||account END FROM task_history WHERE id=? AND bv=?",params![p.checkpoint.attempt,p.bv],|r|r.get::<_,String>(0))?
        } else {
            "本地".into()
        };
        let mut changed = Vec::new();
        {
            let mut insert =
                tx.prepare_cached("INSERT OR IGNORE INTO comments VALUES(?,?,?,?,?,?,?,?,?)")?;
            // A later page can fill gaps in a preview, but must never overwrite
            // an established identity or move a reply to another discussion.
            let mut update = tx.prepare_cached(
                "UPDATE comments SET name=?1,body=?2,likes=?3,
                    uid=CASE WHEN uid IN ('','0') AND ?6 NOT IN ('','0') THEN ?6 ELSE uid END,
                    time=CASE WHEN time='' THEN ?7 ELSE time END,
                    parent=CASE WHEN parent='' AND root<>'' AND root=?9 THEN ?8 ELSE parent END
                 WHERE bv=?4 AND id=?5 AND (name<>?1 OR body<>?2 OR likes<>?3
                    OR (uid IN ('','0') AND ?6 NOT IN ('','0'))
                    OR (time='' AND ?7<>'')
                    OR (parent='' AND root<>'' AND root=?9 AND ?8<>''))",
            )?;
            let mut save_media = tx.prepare_cached(
                "INSERT INTO comment_media VALUES(?,?,?) ON CONFLICT(bv,id)
                 DO UPDATE SET media=excluded.media WHERE media<>excluded.media",
            )?;
            let mut clear_media =
                tx.prepare_cached("DELETE FROM comment_media WHERE bv=? AND id=?")?;
            for c in &p.rows {
                ensure!(
                    !c.id.is_empty() && c.id.bytes().all(|v| v.is_ascii_digit()),
                    "评论标识无效"
                );
                audit::observe(
                    &tx,
                    &p.bv,
                    p.checkpoint.attempt,
                    c,
                    audit::previous(&tx, &p.bv, &c.id)?,
                    &source,
                )?;
                let media = if c.media == Media::default() {
                    clear_media.execute(params![p.bv, c.id])?
                } else {
                    save_media.execute(params![p.bv, c.id, serde_json::to_string(&c.media)?])?
                };
                if insert.execute(params![
                    p.bv, c.id, c.uid, c.name, c.body, c.root, c.parent, c.time, c.likes
                ])? == 0
                {
                    if update.execute(params![
                        c.name, c.body, c.likes, p.bv, c.id, c.uid, c.time, c.parent, c.root
                    ])? + media
                        > 0
                    {
                        changed.push((&c.id, false));
                    }
                } else {
                    changed.push((&c.id, true));
                }
            }
        }
        // Commit the resume markers with the rows. A cancelled job may still have
        // unsaved pages queued, so the background worker never writes markers.
        let mark = &p.checkpoint;
        let started = policy::checkpoint(&tx, p)?;
        if mark.attempt > 0 && !p.rows.is_empty() {
            tx.execute("UPDATE task_history SET synced=datetime('now','+8 hours'),stamp=datetime('now','+8 hours') WHERE id=?",[mark.attempt])?;
        }
        tx.commit()?;
        let dirty = started || mark.finished || metadata != 0 || !changed.is_empty();
        for (id, new) in changed {
            if new {
                changes.added.insert(id.clone());
            } else if !changes.added.contains(id) {
                changes.updated.insert(id.clone());
            }
        }
        Ok(dirty)
    }
    #[cfg(test)]
    pub fn list(&self, bv: &str, uid: &str, q: &str) -> Result<Vec<Row>> {
        self.list_in(bv, uid, q, "", "")
    }
    pub fn list_in(&self, bv: &str, uid: &str, q: &str, from: &str, to: &str) -> Result<Vec<Row>> {
        self.list_source(bv, uid, q, from, to, "")
    }
    pub fn list_source(
        &self,
        bv: &str,
        uid: &str,
        q: &str,
        from: &str,
        to: &str,
        source: &str,
    ) -> Result<Vec<Row>> {
        self.matching_comments(&CommentQuery {
            bv,
            uid,
            text: q,
            from,
            to,
            source,
            thread: false,
        })
    }

    pub(crate) fn matching_comments(&self, q: &CommentQuery<'_>) -> Result<Vec<Row>> {
        let mut stmt = self.0.prepare_cached(&q.sql(false))?;
        let rows = stmt.query_map(q.values(), read_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn participants(&self, bv: &str, from: &str, to: &str) -> Result<usize> {
        let video = if bv.is_empty() { "?1=''" } else { "bv=?1" };
        // Validate each distinct UID once. LIMIT -1 keeps the outer predicate
        // from being pushed down to every single input row.
        let period = if from.is_empty() {
            ""
        } else {
            "AND time>=?2 AND time<?3"
        };
        let sql = format!(
            "SELECT count(*) FROM (SELECT DISTINCT uid FROM comments
            WHERE {video} {period} LIMIT -1)
            WHERE uid<>'' AND uid<>'0' AND uid NOT GLOB '*[^0-9]*'"
        );
        let mut stmt = self.0.prepare_cached(&sql)?;
        if from.is_empty() {
            Ok(stmt.query_row([bv], |r| r.get(0))?)
        } else {
            Ok(stmt.query_row([bv, from, to], |r| r.get(0))?)
        }
    }
    pub fn counts(&self, bv: &str) -> Result<(i64, i64)> {
        let filter = if bv.is_empty() { "?1=''" } else { "bv=?1" };
        Ok(self.0.query_row(&format!("SELECT count(*) FILTER(WHERE root=''),count(*) FILTER(WHERE root<>'') FROM comments WHERE {filter}"),[bv],|r|Ok((r.get(0)?,r.get(1)?)))?)
    }
}
pub fn export(dir: &Path, base: &str, rows: &[Row]) -> Result<std::path::PathBuf> {
    use std::io::Write;
    ensure!(
        base == "全部视频" || parse_bv(base).as_deref().ok() == Some(base),
        "视频编号无效"
    );
    std::fs::create_dir_all(dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    let path = dir.join(format!("{base}-{stamp}.csv"));
    let mut file = std::fs::File::create_new(&path)?;
    file.write_all(csv(rows).as_bytes())?;
    Ok(path)
}
fn csv_field(s: &str) -> String {
    let prefix = if s.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", s.replace('"', "\"\""))
}
pub fn csv(rows: &[Row]) -> String {
    let mut out = String::from(
        "\u{feff}视频标题,视频链接,BV号,昵称,UID,类型,评论ID,主评论ID,直接回复ID,时间,点赞,正文\r\n",
    );
    for r in rows {
        append_csv(&mut out, r);
    }
    out
}
fn append_csv(out: &mut String, r: &Row) {
    let c = &r.item;
    let fields = [
        &r.title,
        r.url().as_str(),
        &r.bv,
        &c.name,
        &c.uid,
        r.kind(),
        &c.id,
        &c.root,
        &c.parent,
        &c.time,
        &c.likes.to_string(),
        &c.body,
    ]
    .map(csv_field);
    out.push_str(&fields.join(","));
    out.push_str("\r\n");
}

fn read_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        bv: r.get(0)?,
        title: r.get(1)?,
        item: Comment {
            id: r.get(2)?,
            uid: r.get(3)?,
            name: r.get(4)?,
            body: r.get(5)?,
            root: r.get(6)?,
            parent: r.get(7)?,
            time: r.get(8)?,
            likes: r.get(9)?,
            media: r
                .get::<_, Option<String>>(10)?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
        },
    })
}
