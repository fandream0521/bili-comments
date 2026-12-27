use super::*;
use crate::sentiment::*;
use std::io::{BufWriter, Write};
pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("
 CREATE TABLE IF NOT EXISTS sentiment_jobs(
    id INTEGER PRIMARY KEY,target TEXT NOT NULL,overall INTEGER NOT NULL,bv TEXT,lo TEXT,hi TEXT,
    cap INTEGER,model TEXT DEFAULT '',prompt INTEGER,stamp TEXT DEFAULT(datetime('now','+8 hours')));
 CREATE TABLE IF NOT EXISTS sentiment_items(
    seq INTEGER PRIMARY KEY, job INTEGER NOT NULL,bv TEXT NOT NULL,id TEXT NOT NULL,
    parent TEXT NOT NULL,version INTEGER NOT NULL,state INTEGER NOT NULL DEFAULT 5,
    reason TEXT NOT NULL DEFAULT '',UNIQUE(job,bv,id));
 CREATE INDEX IF NOT EXISTS sentiment_pending ON sentiment_items(job,state,seq);
 CREATE INDEX IF NOT EXISTS sentiment_content ON sentiment_items(bv,id,version);
 CREATE INDEX IF NOT EXISTS sentiment_context ON sentiment_items(bv,parent);
 CREATE TABLE IF NOT EXISTS sentiment_overrides(
    bv TEXT,id TEXT,target TEXT,overall INTEGER,version INTEGER,label INTEGER,
    stamp INTEGER,PRIMARY KEY(bv,id,target,overall,version)) WITHOUT ROWID;
 CREATE VIEW IF NOT EXISTS sentiment_effective AS
 SELECT i.*,COALESCE(o.label,i.state) AS result, o.label IS NOT NULL AS manual
 FROM sentiment_items i JOIN sentiment_jobs j ON j.id=i.job
 LEFT JOIN sentiment_overrides o ON o.bv=i.bv AND o.id=i.id AND o.target=j.target
 AND o.overall=j.overall AND o.version=i.version;
 ")?;
    // A monotonically increasing revision is shared by all snapshots of a
    // comment. Invalidate its own text and exactly the parent context we sent.
    // Triggers also cover edits made by another version of the desktop app.
    for (event, key, when) in [
        ("INSERT", "NEW", "1"),
        ("DELETE", "OLD", "1"),
        (
            "UPDATE OF body,root,parent",
            "NEW",
            "OLD.body IS NOT NEW.body OR OLD.root IS NOT NEW.root OR OLD.parent IS NOT NEW.parent",
        ),
    ] {
        let name = event.split_whitespace().next().unwrap();
        db.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS sentiment_{name}
    AFTER {event} ON comments WHEN ({when}) AND EXISTS(SELECT 1 FROM sentiment_jobs)
    BEGIN
    UPDATE sentiment_items SET version=version+1,state={STALE},reason='',parent=coalesce(nullif({key}.parent,''),{key}.root,'')
    WHERE bv={key}.bv AND id={key}.id;
    UPDATE sentiment_items SET version=version+1,state={STALE},reason=''
    WHERE bv={key}.bv AND parent={key}.id AND id<>{key}.id;
    END;"))?;
    }
    Ok(())
}
const FIELDS:&str="SELECT i.seq,i.bv,i.id,i.version,c.body,coalesce(p.body,''),v.title,c.time,c.root,i.result,i.reason,i.manual,i.state
 FROM sentiment_effective i JOIN comments c ON c.bv=i.bv AND c.id=i.id JOIN videos v ON v.bv=c.bv
 LEFT JOIN comments p ON p.bv=i.bv AND p.id=i.parent AND p.id<>i.id AND (p.id=c.root OR p.root=c.root)";
const FILTER: &str = " WHERE i.job=?1 AND (?2=8 OR i.result=?2) AND (?3='' OR i.bv=?3)
 AND (?4='' OR coalesce(nullif(substr(c.time,1,10),''),'未注明')=?4) ORDER BY i.seq";
fn item(r: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        seq: r.get(0)?,
        bv: r.get(1)?,
        id: r.get(2)?,
        version: r.get(3)?,
        body: r.get(4)?,
        parent: r.get(5)?,
        title: r.get(6)?,
        time: r.get(7)?,
        root: r.get(8)?,
        state: r.get(9)?,
        reason: r.get(10)?,
        manual: r.get(11)?,
        original: r.get(12)?,
    })
}
impl Store {
    pub fn sentiment_size(&self, s: &Scope) -> Result<usize> {
        Ok(self.0.query_row("SELECT count(*) FROM comments WHERE (?1='' OR bv=?1) AND (?2='' OR (time>=?2 AND time<?3))",params![s.bv,s.from,s.to],|r|r.get(0))?)
    }
    pub fn new_sentiment(&mut self, s: &Scope) -> Result<i64> {
        ensure!(
            !s.target.is_empty() && s.target.chars().count() <= 120,
            "请输入 1 至 120 字的评价对象"
        );
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO sentiment_jobs(target,overall,bv,lo,hi,cap,prompt) VALUES(?,?,?,?,?,?,?)",
            params![
                s.target,
                s.overall,
                s.bv,
                s.from,
                s.to,
                s.limit,
                PROMPT_VERSION
            ],
        )?;
        let id = tx.last_insert_rowid();
        let cap = if s.limit == 0 {
            -1
        } else {
            i64::try_from(s.limit)?
        };
        let order = if s.limit == 0 {
            "c.rowid DESC"
        } else {
            "c.time DESC,c.rowid DESC"
        };
        let count = tx.execute(
            &format!(
                "INSERT INTO sentiment_items(job,bv,id,parent,version)
      SELECT ?1,c.bv,c.id,coalesce(nullif(c.parent,''),c.root,''),
      coalesce((SELECT max(i.version) FROM sentiment_items i WHERE i.bv=c.bv AND i.id=c.id),1)
      FROM comments c WHERE (?2='' OR c.bv=?2) AND (?3='' OR (c.time>=?3 AND c.time<?4))
      ORDER BY {order} LIMIT ?5"
            ),
            params![id, s.bv, s.from, s.to, cap],
        )?;
        ensure!(count > 0, "该范围没有可分类评论");
        tx.commit()?;
        Ok(id)
    }
    pub fn sentiment_jobs(&self) -> Result<Vec<Job>> {
        let mut q=self.0.prepare("SELECT id,target,overall,bv,lo,hi,cap,model,prompt,stamp FROM sentiment_jobs ORDER BY id DESC")?;
        Ok(q.query_map([], |r| {
            Ok(Job {
                id: r.get(0)?,
                scope: Scope {
                    target: r.get(1)?,
                    overall: r.get(2)?,
                    bv: r.get(3)?,
                    from: r.get(4)?,
                    to: r.get(5)?,
                    limit: r.get(6)?,
                },
                model: r.get(7)?,
                prompt: r.get(8)?,
                stamp: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn bind_model(&self, id: i64, model: &str) -> Result<()> {
        ensure!(!model.trim().is_empty(), "请先配置模型");
        let n=self.0.execute("UPDATE sentiment_jobs SET model=?1 WHERE id=?2 AND (model='' OR model=?1) AND prompt=?3",params![model,id,PROMPT_VERSION])?;
        ensure!(n == 1, "模型或提示版本不一致，请另建任务");
        Ok(())
    }
    pub fn sentiment_metrics(&self, id: i64) -> Result<Metrics> {
        let mut q=self.0.prepare_cached("SELECT i.bv,v.title,coalesce(nullif(substr(c.time,1,10),''),'未注明'),i.result,count(*),sum(i.manual),i.state
      FROM sentiment_effective i JOIN comments c ON i.bv=c.bv AND i.id=c.id
      JOIN videos v ON v.bv=i.bv WHERE i.job=? GROUP BY 1,3,4,7")?;
        let mut rows = q.query([id])?;
        let mut m = Metrics::default();
        while let Some(r) = rows.next()? {
            let state: usize = r.get(3)?;
            ensure!(state < ALL, "分类状态无效");
            let n: usize = r.get(4)?;
            m.counts.0[state] += n;
            let manual: usize = r.get(5)?;
            m.manual += manual;
            let raw: usize = r.get(6)?;
            if raw < 5 && state < 5 {
                m.matrix[raw][state] += manual;
            }
            m.days.entry(r.get(2)?).or_default().0[state] += n;
            m.videos
                .entry(r.get(0)?)
                .or_insert((r.get(1)?, Counts::default()))
                .1
                .0[state] += n;
        }
        Ok(m)
    }
    pub fn sentiment_rows(&self, id: i64, f: &Filter, page: usize) -> Result<Vec<Item>> {
        let mut q = self
            .0
            .prepare_cached(&format!("{FIELDS}{FILTER} LIMIT 21 OFFSET ?5"))?;
        let rows = q.query_map(params![id, f.label, f.video, f.day, page * 20], item)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    #[cfg(test)]
    pub fn sentiment_batch(&self, id: i64, state: usize) -> Result<Vec<Item>> {
        self.next_batch(id, state, 0)
    }
    pub fn next_batch(&self, id: i64, state: usize, after: i64) -> Result<Vec<Item>> {
        ensure!((PENDING..=STALE).contains(&state), "无效分类队列");
        let mut q=self.0.prepare_cached(&format!("{FIELDS} WHERE i.job=?1 AND i.state=?2 AND i.manual=0 AND i.seq>?3 ORDER BY i.seq LIMIT ?4"))?;
        let mut items = q
            .query_map(params![id, state, after, BATCH], item)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        fit_batch(&mut items);
        Ok(items)
    }
    pub fn finish_sentiment(
        &mut self,
        id: i64,
        rows: &[Item],
        answers: &[Answer],
    ) -> Result<usize> {
        ensure!(rows.len() == answers.len(), "结果条数与批次不符");
        let mut written = 0;
        let tx = self.0.transaction()?;
        {
            let mut write=tx.prepare("UPDATE sentiment_items SET state=?,reason=? WHERE job=? AND seq=? AND version=? AND state=?")?;
            for (r, a) in rows.iter().zip(answers) {
                ensure!(a.state < PENDING || a.state == FAILED, "结果分类无效");
                written +=
                    write.execute(params![a.state, a.reason, id, r.seq, r.version, r.original])?;
            }
        }
        tx.commit()?;
        Ok(written)
    }
    pub fn correct(&mut self, id: i64, r: &Item, label: Option<Label>) -> Result<()> {
        let tx = self.0.transaction()?;
        let (target,overall):(String,bool)=tx.query_row("SELECT j.target,j.overall FROM sentiment_jobs j JOIN sentiment_items i ON i.job=j.id
      WHERE j.id=? AND i.bv=? AND i.id=? AND i.version=? AND i.seq=?",params![id,r.bv,r.id,r.version,r.seq],|q|Ok((q.get(0)?,q.get(1)?))).map_err(|_|anyhow::anyhow!("正文或上文已更新，请重新查看"))?;
        if let Some(l) = label {
            tx.execute(
                "INSERT OR REPLACE INTO sentiment_overrides VALUES(?,?,?,?,?,?,unixepoch())",
                params![r.bv, r.id, target, overall, r.version, l as usize],
            )?;
        } else {
            tx.execute("DELETE FROM sentiment_overrides WHERE bv=? AND id=? AND target=? AND overall=? AND version=?",params![r.bv,r.id,target,overall,r.version])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn export_sentiment(
        &self,
        dir: &Path,
        job: &Job,
        f: &Filter,
    ) -> Result<std::path::PathBuf> {
        std::fs::create_dir_all(dir)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis();
        let path = dir.join(format!("倾向-{}-{stamp}.csv", job.id));
        let mut q = self.0.prepare(&format!("{FIELDS}{FILTER}"))?;
        let rows = q.query_map(params![job.id, f.label, f.video, f.day], item)?;
        let mut out = BufWriter::new(std::fs::File::create_new(&path)?);
        out.write_all("\u{feff}任务,对象,模式,范围,模型,提示版本,视频,BV号,评论ID,时间,正文,当前分类,人工纠正,原始状态,模型依据或失败原因\r\n".as_bytes())?;
        for r in rows {
            let r = r?;
            let fields = [
                job.id.to_string(),
                job.scope.target.clone(),
                if job.scope.overall {
                    "整体情绪"
                } else {
                    "对对象的态度"
                }
                .to_owned(),
                job.scope.caption(),
                job.model.clone(),
                job.prompt.to_string(),
                r.title,
                r.bv,
                r.id,
                r.time,
                r.body,
                NAMES[r.state].into(),
                if r.manual { "是" } else { "否" }.into(),
                NAMES[r.original].into(),
                r.reason,
            ];
            write!(out, "{}\r\n", fields.map(|x| csv_field(&x)).join(","))?;
        }
        out.flush()?;
        Ok(path)
    }
}

#[test]
#[ignore = "离线大任务性能检查"]
fn v2_sentiment_volume() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    db.0.execute_batch("INSERT INTO videos VALUES('BV1pjmDznE1N','模拟视频',400000,0);
      WITH RECURSIVE cnt(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM cnt WHERE i<400000)
      INSERT INTO comments SELECT 'BV1pjmDznE1N',CAST(i AS TEXT),'1','样本','改版怎么样？','','','2026-12-01 12:00',0 FROM cnt;")?;
    let begin = std::time::Instant::now();
    let id = db.new_sentiment(&Scope::new("改版", false, "", "", "", 0))?;
    let creation = begin.elapsed();
    let mut m = db.sentiment_metrics(id)?;
    let grouping = begin.elapsed() - creation;
    assert_eq!(m.counts.total(), 400000);
    let batch = db.next_batch(id, PENDING, 0)?;
    let answers = vec![Answer::good(Label::Neutral, "询问"); batch.len()];
    let written = db.finish_sentiment(id, &batch, &answers)?;
    assert_eq!(written, BATCH);
    for (item, answer) in batch.iter().zip(&answers) {
        assert!(m.record(item, answer));
    }
    println!(
        "400000 条 · 建立任务 {creation:?} · 初次汇总 {grouping:?} · 首批入库并更新图表 {:?}",
        begin.elapsed() - creation - grouping
    );
    let full = db.sentiment_metrics(id)?;
    assert_eq!(m.counts.0, full.counts.0);
    assert_eq!(m.days["2026-12-01"].0, full.days["2026-12-01"].0);
    assert_eq!(
        m.videos["BV1pjmDznE1N"].1.0,
        full.videos["BV1pjmDznE1N"].1.0
    );
    Ok(())
}

#[test]
#[ignore = "V2.3 离线恢复和图表基准"]
fn v2_restore_volume() -> Result<()> {
    let size: usize = std::env::var("V23_ROWS")
        .unwrap_or_else(|_| "10000".into())
        .parse()?;
    ensure!([10000, 100000].contains(&size), "无效测试规模");
    let dir = std::env::temp_dir().join(format!("v23-scale-{}-{size}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("test.db");
    let mut db = Store::open(&path)?;
    db.0.execute_batch(&format!("INSERT INTO videos VALUES('BV1pjmDznE1N','模拟',{},0);
      WITH RECURSIVE cnt(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM cnt WHERE i<{size})
      INSERT INTO comments SELECT 'BV1pjmDznE1N',CAST(i AS TEXT),'1','样本','改版怎么样？','','','2026-12-01 12:00',0 FROM cnt;",size))?;
    let id = db.new_sentiment(&Scope::new("改版", false, "", "", "", 0))?;
    let items = db.next_batch(id, PENDING, 0)?;
    let now = std::time::Instant::now();
    db.finish_sentiment(
        id,
        &items,
        &vec![Answer::good(Label::Neutral, "询问"); items.len()],
    )?;
    let save = now.elapsed();
    drop(db);
    let now = std::time::Instant::now();
    let db = Store::open(&path)?;
    let next = db.next_batch(id, PENDING, 0)?;
    assert_ne!(items[0].seq, next[0].seq);
    let reopen = now.elapsed();
    let now = std::time::Instant::now();
    assert_eq!(db.sentiment_metrics(id)?.counts.total(), size);
    eprintln!(
        "rows {size} save {save:?} reopen {reopen:?} chart {:?}",
        now.elapsed()
    );
    drop(db);
    std::fs::remove_file(path)?;
    Ok(())
}
