use super::*;
use std::{
    fs,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::PathBuf,
};

const TABLES: &[&str] = &[
    "videos",
    "comments",
    "comment_media",
    "observations",
    "revisions",
    "snapshots",
    "task_history",
    "sync_progress",
    "sync_queue",
    "reply_cursors",
];
const V2_TABLES: &[&str] = &[
    "kb_docs",
    "kb_versions",
    "kb_origins",
    "sentiment_jobs",
    "sentiment_items",
    "sentiment_overrides",
    "reply_drafts",
    "reply_roles",
    "reply_role_settings",
    "reply_draft_roles",
];
fn fresh(dir: &Path, ext: &str) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    Ok(dir.join(format!("comments-{stamp}.{ext}")))
}
fn check(db: &Connection, source: &str) -> Result<()> {
    let status: String = db.query_row(&format!("PRAGMA {source}.integrity_check"), [], |r| {
        r.get(0)
    })?;
    ensure!(status == "ok", "数据库完整性检查失败");
    for t in TABLES {
        let sql = format!(
            "SELECT sql FROM {source}.sqlite_schema WHERE name=?1 AND type='table' AND sql=(SELECT sql FROM main.sqlite_schema WHERE name=?1 AND type='table')"
        );
        ensure!(
            db.query_row(&sql, [t], |r| r.get::<_, String>(0)).is_ok(),
            "表结构不兼容，无法读取 {t}"
        );
    }
    let invalid:bool=db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {source}.comments c LEFT JOIN {source}.videos v USING(bv) WHERE v.bv IS NULL OR c.id='' OR c.id GLOB '*[^0-9]*')"),[],|r|r.get(0))?;
    ensure!(!invalid, "检测到无效评论");
    Ok(())
}
impl Store {
    pub fn integrity(&self) -> Result<()> {
        check(&self.0, "main")
    }
    pub fn backup(&self, dir: &Path) -> Result<PathBuf> {
        let file = fresh(dir, "db")?;
        self.0.execute(
            "VACUUM INTO ?1",
            [file.to_str().ok_or_else(|| anyhow::anyhow!("路径无效"))?],
        )?;
        let copy = Connection::open_with_flags(&file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        check(&copy, "main")?;
        Ok(file)
    }
    pub fn restore(&mut self, dir: &Path, file: &Path) -> Result<PathBuf> {
        self.restore_scope(dir, file, false)
    }
    pub fn restore_scope(&mut self, dir: &Path, file: &Path, full: bool) -> Result<PathBuf> {
        ensure!(
            file.is_file()
                && file.canonicalize()?.parent() == Some(dir.canonicalize()?.as_path())
                && file.extension().is_some_and(|x| x == "db"),
            "请从备份目录选择数据库"
        );
        self.0.execute_batch("PRAGMA trusted_schema=OFF")?;
        self.0.execute(
            "ATTACH DATABASE ?1 AS archived",
            [file
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("备份路径无效"))?],
        )?;
        let outcome = (|| -> Result<PathBuf> {
            check(&self.0, "archived")?;
            if full {
                for table in V2_TABLES {
                    ensure!(self.0.query_row("SELECT EXISTS(SELECT 1 FROM archived.sqlite_schema a JOIN main.sqlite_schema m ON a.name=m.name AND a.sql=m.sql WHERE a.type='table' AND a.name=?)",[table],|r|r.get::<_,bool>(0))?,
                        "备份缺少兼容的 {table}，请改用仅恢复评论");
                }
            }
            let before = self.backup(dir)?;
            let tx = self.0.transaction()?;
            // A fixed allow-list keeps current preferences, access block and diagnostics.
            check(&tx, "archived")?;
            tx.execute("DELETE FROM reply_scans", [])?;
            tx.execute("DELETE FROM reply_candidates", [])?;
            tx.execute(
                "INSERT OR REPLACE INTO preferences VALUES('pause_replies','true')",
                [],
            )?;
            tx.execute(
                "UPDATE reply_guard SET state='unknown' WHERE state='sending'",
                [],
            )?;
            tx.execute(
                "UPDATE reply_attempts SET state='unknown' WHERE state='sending'",
                [],
            )?;
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM archived.sqlite_schema a JOIN main.sqlite_schema m ON a.name=m.name AND a.sql=m.sql WHERE a.name='reply_guard' AND a.type='table')",[],|r|r.get::<_,bool>(0))?{
                tx.execute("INSERT OR IGNORE INTO reply_guard SELECT owner,bv,id,CASE state WHEN 'sending' THEN 'unknown' ELSE state END,stamp,receipt FROM archived.reply_guard WHERE state IN ('handled','sending','unknown','sent')",[])?;
                tx.execute("UPDATE reply_guard SET state='unknown' WHERE state='handled' AND EXISTS(SELECT 1 FROM archived.reply_guard g WHERE g.owner=reply_guard.owner AND g.bv=reply_guard.bv AND g.id=reply_guard.id AND g.state IN ('sent','unknown','sending'))",[])?;
            }
            for t in TABLES {
                tx.execute(&format!("DELETE FROM main.{t}"), [])?;
                tx.execute(
                    &format!("INSERT INTO main.{t} SELECT * FROM archived.{t}"),
                    [],
                )?;
            }
            if full {
                for t in V2_TABLES {
                    tx.execute(&format!("DELETE FROM main.{t}"), [])?;
                    tx.execute(
                        &format!(
                            "INSERT INTO main.{t} SELECT * FROM archived.{t} ORDER BY {}",
                            if *t == "sentiment_overrides" {
                                "1"
                            } else {
                                "rowid"
                            }
                        ),
                        [],
                    )?;
                }
                // Older backups have no reports. Keep existing reports in that case.
                if tx.query_row("SELECT EXISTS(SELECT 1 FROM archived.sqlite_schema WHERE type='table' AND name='analysis_reports')",[],|r|r.get::<_,bool>(0))?{
                    ensure!(tx.query_row("SELECT EXISTS(SELECT 1 FROM archived.sqlite_schema a JOIN main.sqlite_schema m ON a.name=m.name AND a.sql=m.sql WHERE a.name='analysis_reports' AND a.type='table')",[],|r|r.get::<_,bool>(0))?,"报告表不兼容，请改用仅恢复评论");
                    tx.execute("DELETE FROM main.analysis_reports",[])?;
                    tx.execute("INSERT INTO main.analysis_reports SELECT * FROM archived.analysis_reports",[])?;
                }
                tx.execute("UPDATE kb_docs SET publish=0,remote=0,auto=0,reader=''", [])?;
                super::knowledge::rebuild(&tx)?;
                ensure!(!tx.query_row("SELECT EXISTS(SELECT 1 FROM sentiment_items WHERE state NOT BETWEEN 0 AND 7 UNION ALL SELECT 1 FROM sentiment_overrides WHERE label NOT BETWEEN 0 AND 4)",[],|r|r.get::<_,bool>(0))?,"分类记录无效");
            }
            tx.commit()?;
            Ok(before)
        })();
        self.0.execute_batch("DETACH DATABASE archived")?;
        outcome
    }
    pub fn remove_local(
        &mut self,
        dir: &Path,
        video: bool,
        value: &str,
    ) -> Result<(usize, PathBuf)> {
        if video {
            ensure!(parse_bv(value)? == value, "请输入 BV 号");
        } else {
            ensure!(
                !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()),
                "请输入数字 UID"
            );
        }
        let filter = if video { "bv=?1" } else { "uid=?1" };
        let n: usize = self.0.query_row(
            &format!("SELECT count(*) FROM comments WHERE {filter}"),
            [value],
            |r| r.get(0),
        )?;
        ensure!(
            n > 0
                || video
                    && self.0.query_row(
                        "SELECT EXISTS(SELECT 1 FROM videos WHERE bv=?)",
                        [value],
                        |r| r.get::<_, bool>(0)
                    )?,
            "没有匹配记录"
        );
        let before = self.backup(dir)?;
        let tx = self.0.transaction()?;
        // Reports can quote any sample. Remove the entire report on a match.
        if video {
            tx.execute("DELETE FROM analysis_reports WHERE EXISTS(
                SELECT 1 FROM json_each(analysis_reports.sources) j WHERE json_extract(j.value,'$.bv')=?1)",[value])?;
        } else {
            tx.execute(
                "DELETE FROM analysis_reports WHERE EXISTS(
                SELECT 1 FROM json_each(analysis_reports.sources) j
                WHERE EXISTS (SELECT 1 FROM comments c WHERE c.bv=json_extract(j.value,'$.bv')
                    AND c.id=json_extract(j.value,'$.id') AND c.uid=?1))",
                [value],
            )?;
        }
        tx.execute(&format!("DELETE FROM reply_drafts WHERE (bv,id) IN (SELECT bv,id FROM comments WHERE {filter})"),[value])?;
        tx.execute(&format!("DELETE FROM reply_attempts WHERE (bv,id) IN (SELECT bv,id FROM comments WHERE {filter})"),[value])?;
        for name in ["sentiment_items", "sentiment_overrides"] {
            tx.execute(&format!("DELETE FROM {name} WHERE (bv,id) IN (SELECT bv,id FROM comments WHERE {filter})"),[value])?;
        }
        for name in ["observations", "revisions", "comment_media"] {
            tx.execute(&format!("DELETE FROM {name} WHERE (bv,id) IN (SELECT bv,id FROM comments WHERE {filter})"),[value])?;
        }
        for name in ["sync_progress", "reply_cursors"] {
            let sql = if video {
                "bv=?1"
            } else {
                "bv IN (SELECT bv FROM comments WHERE uid=?1)"
            };
            tx.execute(&format!("DELETE FROM {name} WHERE {sql}"), [value])?;
        }
        tx.execute(&format!("DELETE FROM comments WHERE {filter}"), [value])?;
        if video {
            tx.execute(
                "DELETE FROM snapshots WHERE attempt IN (SELECT id FROM task_history WHERE bv=?)",
                [value],
            )?;
            for name in ["videos", "sync_queue", "task_history"] {
                tx.execute(&format!("DELETE FROM {name} WHERE bv=?"), [value])?;
            }
        }
        tx.commit()?;
        Ok((n, before))
    }
    pub fn exchange_export(&self, dir: &Path) -> Result<PathBuf> {
        let file = fresh(dir, "jsonl")?;
        let temp = file.with_extension("partial");
        let mut out = BufWriter::new(fs::File::create_new(&temp)?);
        let mut q=self.0.prepare("SELECT c.bv,v.title,c.id,c.uid,c.name,c.body,c.root,c.parent,c.time,c.likes,m.media FROM comments c JOIN videos v ON c.bv=v.bv LEFT JOIN comment_media m ON m.bv=c.bv AND m.id=c.id ORDER BY c.rowid")?;
        for row in q.query_map([], read_row)? {
            serde_json::to_writer(&mut out, &row?)?;
            out.write_all(b"\n")?;
        }
        out.flush()?;
        drop(out);
        fs::rename(temp, &file)?;
        Ok(file)
    }
    pub fn exchange_import(&mut self, file: &Path) -> Result<usize> {
        let mut input = BufReader::new(fs::File::open(file)?);
        let tx = self.0.transaction()?;
        let mut count = 0;
        let mut line = String::new();
        loop {
            line.clear();
            let len = input.by_ref().take(4_194_305).read_line(&mut line)?;
            if len == 0 {
                break;
            }
            ensure!(len <= 4_194_304, "单条记录超过 4 MiB");
            let Row { bv, title, item: c } = serde_json::from_str(&line)?;
            ensure!(
                parse_bv(&bv)? == bv
                    && !c.id.is_empty()
                    && [&c.id, &c.uid, &c.parent, &c.root]
                        .into_iter()
                        .all(|s| s.len() <= 32 && s.bytes().all(|b| b.is_ascii_digit()))
                    && c.likes >= 0,
                "无效的视频或评论标识"
            );
            ensure!(
                c.media.emotes.iter().all(|e| !e.name.is_empty()),
                "表情名不能为空"
            );
            tx.prepare_cached("INSERT OR IGNORE INTO videos VALUES(?,?,NULL,0)")?
                .execute(params![bv, title])?;
            if tx
                .prepare_cached("INSERT OR IGNORE INTO comments VALUES(?,?,?,?,?,?,?,?,?)")?
                .execute(params![
                    bv, c.id, c.uid, c.name, c.body, c.root, c.parent, c.time, c.likes
                ])?
                == 0
            {
                continue;
            }
            if c.media != Media::default() {
                tx.prepare_cached("INSERT INTO comment_media VALUES(?,?,?)")?
                    .execute(params![bv, c.id, serde_json::to_string(&c.media)?])?;
            }
            audit::observe(&tx, &bv, 0, &c, None, "导入")?;
            count += 1;
        }
        tx.commit()?;
        Ok(count)
    }
    pub fn source_choices(&self) -> Result<Vec<(String, String)>> {
        let mut q = self
            .0
            .prepare_cached("SELECT DISTINCT source FROM observations ORDER BY source")?;
        let mut out = vec![
            (String::new(), "全部来源".into()),
            ("未记录来源".into(), "未记录来源".into()),
        ];
        for s in q.query_map([], |r| r.get::<_, String>(0))? {
            let s = s?;
            out.push((s.clone(), s));
        }
        Ok(out)
    }
    pub fn diagnostics(&self) -> Result<Vec<String>> {
        let mut q=self.0.prepare_cached("SELECT stamp||'   ·   '||kind||'   ·   '||note FROM diagnostics ORDER BY id DESC LIMIT 30")?;
        Ok(q.query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
}

impl Store {
    pub(crate) fn page_usage(&self) -> Result<(u64, u64)> {
        let (size,pages,free):(u64,u64,u64)=self.0.query_row(
            "SELECT page_size,page_count,freelist_count FROM pragma_page_size(),pragma_page_count(),pragma_freelist_count()",[],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok((pages * size, free * size))
    }
    pub(crate) fn compact(
        path: &Path,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<()> {
        let db = Self(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?);
        db.interrupt_when(move || stop.load(std::sync::atomic::Ordering::Relaxed));
        db.integrity()?;
        db.0.execute_batch("VACUUM")?;
        db.0.progress_handler(0, None::<fn() -> bool>);
        db.0.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        db.integrity()
    }
}
