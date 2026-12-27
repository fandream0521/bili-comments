use super::*;
use crate::search::Hit;

#[derive(Default, Clone)]
pub struct VideoInfo {
    pub count: usize,
    pub last: String,
}

#[derive(Debug)]
pub struct Record {
    pub id: i64,
    pub bv: String,
    pub title: String,
    pub time: String,
    pub state: String,
    pub note: String,
}

impl Record {
    pub fn retryable(&self) -> bool {
        self.state == "失败" && !self.note.contains("登录") && !self.note.contains("身份核验")
    }
}
impl Store {
    pub fn video_info(&self) -> Result<std::collections::HashMap<String, VideoInfo>> {
        let mut q = self.0.prepare_cached(
            "SELECT bv,(SELECT count(*) FROM comments c WHERE c.bv=v.bv),
            coalesce((SELECT max(synced) FROM task_history h WHERE h.bv=v.bv),'')
            FROM videos v",
        )?;
        Ok(q.query_map([], |r| {
            Ok((
                r.get(0)?,
                VideoInfo {
                    count: r.get(1)?,
                    last: r.get(2)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    // Unfinished attempts remain resumable even if the app exits outside the normal stop path.
    pub fn begin_attempt(&self, uid: Option<&str>, hit: &Hit) -> Result<i64> {
        self.0.execute(
            "INSERT INTO task_history(account,bv,title,state,note,stamp)
          VALUES(?,?,?,'已暂停','任务中断，已保存的评论保留',datetime('now','+8 hours'))",
            params![uid.unwrap_or_default(), hit.bv, hit.title],
        )?;
        Ok(self.0.last_insert_rowid())
    }
    pub fn end_attempt(&self, id: i64, state: &str, note: &str) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        if state == "已完成" {
            tx.execute("DELETE FROM sync_queue WHERE (account,bv) IN (SELECT account,bv FROM task_history WHERE id=?)",[id])?;
        }
        tx.execute(
            "UPDATE task_history SET stamp=datetime('now','+8 hours'),state=?,note=?,
            synced=CASE WHEN ?='已完成' THEN datetime('now','+8 hours') ELSE synced END WHERE id=?",
            params![state, note, state, id],
        )?;
        tx.commit()?;
        Ok(())
    }
    #[cfg(test)]
    pub fn history(&self, uid: Option<&str>) -> Result<Vec<Record>> {
        Ok(self.history_page(uid, 3, 0, 0)?.1)
    }
    pub fn history_page(
        &self,
        uid: Option<&str>,
        tab: u8,
        page: usize,
        active: i64,
    ) -> Result<(usize, Vec<Record>)> {
        let account = uid.unwrap_or_default();
        let condition = match tab {
            0 => {
                "h.id IN (SELECT (SELECT max(id) FROM task_history t WHERE t.account=q.account AND t.bv=q.bv) FROM sync_queue q WHERE q.account=?1)"
            }
            1 => "h.state='已完成'",
            2 => "h.state='失败'",
            _ => "1",
        };
        let filter = format!("WHERE h.account=?1 AND h.id<>?2 AND {condition}");
        let count = if tab == 0 {
            0
        } else {
            self.0.query_row(
                &format!("SELECT count(*) FROM task_history h {filter}"),
                params![account, active],
                |r| r.get::<_, usize>(0),
            )?
        };
        let limit = if tab == 0 { -1 } else { 30 };
        let offset = page.min(count.saturating_sub(1) / 30) * 30;
        let mut q=self.0.prepare_cached(&format!("SELECT h.id,h.bv,coalesce(nullif(v.title,''),nullif(h.title,''),h.bv),h.stamp,h.state,h.note
            FROM task_history h LEFT JOIN videos v ON h.bv=v.bv {filter} ORDER BY h.id DESC LIMIT ?3 OFFSET ?4"))?;
        let records = q
            .query_map(params![account, active, limit, offset], |r| {
                Ok(Record {
                    id: r.get(0)?,
                    bv: r.get(1)?,
                    title: r.get(2)?,
                    time: r.get(3)?,
                    state: r.get(4)?,
                    note: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok((count, records))
    }
}
