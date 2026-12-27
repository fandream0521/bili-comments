use super::*;
use rusqlite::{OptionalExtension, Transaction};

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Metrics {
    pub read: usize,
    pub reused: usize,
    pub gaps: usize,
    pub roots: usize,
    pub stage: String,
    pub result: String,
    pub elapsed: u64,
    pub write_ms: u64,
    pub first_ms: Option<u64>,
    pub startup_ms: Option<u64>,
    pub verify_ms: Option<u64>,
    pub page_ms: Option<u64>,
    pub added: usize,
    pub updated: usize,
    pub saved: i64,
    pub total: Option<i64>,
    pub recent: Vec<String>,
}
impl Metrics {
    pub fn line(&self) -> String {
        let speed = self.read as f64 * 1000. / self.elapsed.max(1) as f64;
        let mut s = format!(
            "读取 {} · 新增 {} · 更新 {} · 复用 {} · {} 楼待核对 · {:.1} 秒",
            self.read,
            self.added,
            self.updated,
            self.reused,
            self.gaps,
            self.elapsed as f64 / 1000.
        );
        if self.elapsed >= 1000 && self.read > 0 {
            s.push_str(&format!(" · {speed:.1} 条/秒"));
        }
        s
    }
    pub fn timings(&self) -> String {
        let ms = |n: Option<u64>| n.map(|v| format!("{v} ms")).unwrap_or_else(|| "—".into());
        format!(
            "初始化 {} · 身份核对 {} · 导航到首批 {} · 首批入库 {} · 累计写入 {} ms",
            ms(self.startup_ms),
            ms(self.verify_ms),
            ms(self.page_ms),
            ms(self.first_ms),
            self.write_ms
        )
    }
    pub fn estimate(&self) -> String {
        if self.elapsed > 5000
            && self.added >= 10
            && let Some(total) = self.total
            && total > self.saved
        {
            let sec =
                ((total - self.saved) as f64 * self.elapsed as f64 / 1000. / self.added as f64)
                    .ceil();
            return format!("按新增速度补齐差额约 {sec:.0} 秒");
        }
        "暂无法估时".into()
    }
}
pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS observations (
      bv TEXT,id TEXT,source TEXT,first TEXT,last TEXT,attempt INTEGER,PRIMARY KEY(bv,id,source)) WITHOUT ROWID;
      CREATE INDEX IF NOT EXISTS obs_source ON observations(source,bv,id);
      CREATE TABLE IF NOT EXISTS revisions(
        seq INTEGER PRIMARY KEY,bv TEXT,id TEXT,attempt INTEGER,stamp TEXT,kind TEXT,body TEXT,likes INTEGER,media TEXT,name TEXT);
      CREATE INDEX IF NOT EXISTS rev_comment ON revisions(bv,id,seq);
      CREATE INDEX IF NOT EXISTS rev_task ON revisions(attempt,seq);
      CREATE TABLE IF NOT EXISTS snapshots(attempt INTEGER PRIMARY KEY, data TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS latest_task ON task_history(account,bv,id);
      CREATE INDEX IF NOT EXISTS task_state ON task_history(account,state,id);
      CREATE INDEX IF NOT EXISTS video_time ON comments(bv,time);
      CREATE INDEX IF NOT EXISTS author_time ON comments(uid,time,bv);
      CREATE INDEX IF NOT EXISTS reply_parent ON comments(bv,parent);
      CREATE TABLE IF NOT EXISTS diagnostics(id INTEGER PRIMARY KEY,stamp TEXT,kind TEXT,note TEXT);")?;
    Ok(())
}

pub fn previous(
    tx: &Transaction<'_>,
    bv: &str,
    id: &str,
) -> Result<Option<(String, i64, String, String)>> {
    Ok(tx.prepare_cached("SELECT c.body,c.likes,coalesce(m.media,''),c.name FROM comments c LEFT JOIN comment_media m ON m.bv=c.bv AND m.id=c.id WHERE c.bv=? AND c.id=?")?
      .query_row([bv,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?)
}

pub fn observe(
    tx: &Transaction<'_>,
    bv: &str,
    attempt: i64,
    c: &Comment,
    old: Option<(String, i64, String, String)>,
    source: &str,
) -> Result<()> {
    let media = if c.media == Media::default() {
        String::new()
    } else {
        serde_json::to_string(&c.media)?
    };
    let mut insert=tx.prepare_cached("INSERT INTO revisions(bv,id,attempt,stamp,kind,body,likes,media,name) VALUES(?,?,?,datetime('now','+8 hours'),?,?,?,?,?)")?;
    let kind = if let Some((body, likes, m, name)) = old {
        let mut diff = Vec::new();
        if body != c.body {
            diff.push("正文")
        }
        if likes != c.likes {
            diff.push("点赞")
        }
        if m != media {
            diff.push("媒体或标签")
        }
        if name != c.name {
            diff.push("昵称")
        }
        if !diff.is_empty()
            && !tx
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM revisions WHERE bv=? AND id=?)")?
                .query_row([bv, c.id.as_str()], |r| r.get::<_, bool>(0))?
        {
            insert.execute(params![
                bv,
                c.id,
                0,
                "旧版基线 · 记录时刻",
                body,
                likes,
                m,
                name
            ])?;
        }
        diff.join("、")
    } else {
        "新增".to_string()
    };
    if !kind.is_empty() {
        insert.execute(params![
            bv, c.id, attempt, kind, c.body, c.likes, media, c.name
        ])?;
    }
    tx.prepare_cached("INSERT INTO observations VALUES(?,?,?,datetime('now','+8 hours'),datetime('now','+8 hours'),?)
      ON CONFLICT(bv,id,source) DO UPDATE SET last=excluded.last,attempt=excluded.attempt")?.execute(params![bv,c.id,source,attempt])?;
    Ok(())
}

pub struct Revision {
    pub seq: i64,
    pub stamp: String,
    pub id: String,
    pub body: String,
    pub kind: String,
    pub likes: i64,
    pub name: String,
    pub media: Media,
}
pub struct Quality {
    pub title: String,
    pub bv: String,
    pub saved: i64,
    pub total: Option<i64>,
    pub state: String,
    pub detail: String,
    pub pending_threads: usize,
    pub queued: bool,
    pub needs_login: bool,
    pub restricted: bool,
}
impl Store {
    pub fn snapshot_metrics(&self, id: i64, m: &Metrics) -> Result<()> {
        if id > 0 {
            self.0.execute(
                "INSERT OR REPLACE INTO snapshots VALUES(?,?)",
                params![id, serde_json::to_string(m)?],
            )?;
        }
        Ok(())
    }
    pub fn metrics(&self, id: i64) -> Result<Option<Metrics>> {
        let raw = self
            .0
            .query_row("SELECT data FROM snapshots WHERE attempt=?", [id], |r| {
                r.get::<_, String>(0)
            })
            .optional()?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }
    pub fn quality(&self, account: Option<&str>) -> Result<Vec<Quality>> {
        let mut q=self.0.prepare("SELECT v.bv,v.title,v.total,v.gate,(SELECT count(*) FROM comments WHERE bv=v.bv),
          h.state,h.note,s.data,EXISTS(SELECT 1 FROM sync_queue WHERE account=?1 AND bv=v.bv)
          FROM videos v LEFT JOIN task_history h ON h.id=(SELECT max(id) FROM task_history WHERE account=?1 AND bv=v.bv) LEFT JOIN snapshots s ON s.attempt=h.id ORDER BY v.rowid DESC")?;
        let mut result = vec![];
        let mut rows = q.query([account.unwrap_or_default()])?;
        let block = self.blocked()?;
        while let Some(r) = rows.next()? {
            let bv: String = r.get(0)?;
            let total: Option<i64> = r.get(2)?;
            let saved = r.get(4)?;
            let m: Metrics = r
                .get::<_, Option<String>>(7)?
                .map(|s| serde_json::from_str(&s))
                .transpose()?
                .unwrap_or_default();
            let note = r.get::<_, Option<String>>(6)?.unwrap_or_default();
            let queued = r.get::<_, bool>(8)?;
            let preview = r.get::<_, bool>(3)?;
            let expired = note.contains("登录已失效");
            let state = if block.as_ref().is_some_and(|b| b.bv == bv) {
                "访问受限"
            } else if expired {
                "登录失效"
            } else if m.gaps > 0 {
                "楼中楼未齐"
            } else if queued {
                "待继续"
            } else if preview {
                "游客预览"
            } else if total.is_some_and(|n| saved < n) {
                "部分收录"
            } else if m.result == "末尾已核对" {
                "已核对"
            } else if m.result == "增量结束" {
                "增量结束"
            } else {
                "待核实"
            };
            let mut detail = if m.result.is_empty() {
                "当前身份暂无核对数据".to_owned()
            } else {
                format!("{} · {} 个讨论 · {} 楼待核对", m.result, m.roots, m.gaps)
            };
            if !note.is_empty() {
                detail.push_str(" · ");
                detail.push_str(&note);
            }
            result.push(Quality {
                bv,
                title: r.get(1)?,
                saved,
                total,
                state: state.into(),
                detail,
                pending_threads: m.gaps,
                queued,
                needs_login: expired || (preview && account.is_none()),
                restricted: block.is_some(),
            });
        }
        Ok(result)
    }
    pub fn revisions(&self, bv: &str, id: &str, task: i64, page: usize) -> Result<Vec<Revision>> {
        let field = if task > 0 { "attempt=?2" } else { "id=?2" };
        let mut q=self.0.prepare(&format!("SELECT stamp,id,kind,body,likes,media,name,seq FROM revisions WHERE bv=?1 AND {field} ORDER BY seq DESC LIMIT 21 OFFSET ?3"))?;
        let key = if task > 0 {
            task.to_string()
        } else {
            id.into()
        };
        Ok(q.query_map(params![bv, key, page * 20], |r| {
            Ok(Revision {
                seq: r.get(7)?,
                stamp: r.get(0)?,
                id: r.get(1)?,
                kind: r.get(2)?,
                body: r.get(3)?,
                likes: r.get(4)?,
                media: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default(),
                name: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn sources(&self, bv: &str, id: &str) -> Result<Vec<String>> {
        let mut q = self.0.prepare(
            "SELECT source,first,last FROM observations WHERE bv=? AND id=? ORDER BY last DESC",
        )?;
        Ok(q.query_map([bv, id], |r| {
            Ok(format!(
                "{} · 首见 {} · 最近 {}",
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?
            ))
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn diagnostic(&self, kind: &str, note: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO diagnostics(stamp,kind,note) VALUES(datetime('now','+8 hours'),?,?)",
            [kind, note],
        )?;
        self.0.execute(
            "DELETE FROM diagnostics WHERE id<=(SELECT max(id)-100 FROM diagnostics)",
            [],
        )?;
        Ok(())
    }
}

impl Store {
    pub fn latest_metrics(&self, account: Option<&str>) -> Result<Option<Metrics>> {
        let id=self.0.query_row("SELECT h.id FROM task_history h JOIN snapshots s ON h.id=s.attempt WHERE h.account=? ORDER BY h.id DESC LIMIT 1",[account.unwrap_or_default()],|r|r.get(0)).optional()?;
        match id {
            Some(id) => self.metrics(id),
            None => Ok(None),
        }
    }
}

#[test]
fn audit_upgraded_database_uses_unknown_origin_and_baseline() {
    let mut db = Store::open(":memory:").unwrap();
    let bv = "BV1pjmDznE1N";
    db.0.execute("INSERT INTO videos VALUES(?,'示例',1,0)", [bv])
        .unwrap();
    db.0.execute(
        "INSERT INTO comments VALUES(?,'11','42','昵称','旧正文','','','',0)",
        [bv],
    )
    .unwrap();
    assert_eq!(
        db.list_source(bv, "", "", "", "", "未记录来源")
            .unwrap()
            .len(),
        1
    );
    let p:Page=serde_json::from_value(serde_json::json!({"bv":bv,"gate":false,"title":"示例","rows":[{"uid":"42","id":"11","name":"昵称","body":"新正文","root":"","parent":"","likes":0,"time":""}]})).unwrap();
    db.save(&p).unwrap();
    let versions = db.revisions(bv, "11", 0, 0).unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[1].body, "旧正文");
    assert!(versions[1].kind.contains("旧版基线"));
    assert_eq!(versions[0].body, "新正文");
    assert!(
        db.list_source(bv, "", "", "", "", "未记录来源")
            .unwrap()
            .is_empty()
    );
}
