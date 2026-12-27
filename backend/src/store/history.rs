use super::*;
use crate::services::users::{
    PAGE,
    history::{Author, Bucket, Insights, Scope, Source, Summary},
};
use std::sync::atomic::AtomicBool;

impl Store {
    pub(crate) fn history_summary(&self, a: &Author) -> Result<Summary> {
        let user = self
            .user_in("", &a.from, &a.to, &a.uid)?
            .ok_or_else(|| anyhow::anyhow!("当前时段没有该用户的本机发言"))?;
        let mut stmt = self.0.prepare_cached(
            "SELECT c.bv,v.title,count(*) AS qty FROM comments c JOIN videos v ON c.bv=v.bv
             WHERE c.uid=?1 AND (?2='' OR (c.time>=?2 AND c.time<?3))
             GROUP BY c.bv ORDER BY qty DESC,c.bv",
        )?;
        let videos = stmt
            .query_map([&a.uid, &a.from, &a.to], |r| {
                Ok(Source {
                    bv: r.get(0)?,
                    title: r.get(1)?,
                    count: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Summary { user, videos })
    }
    // The read-only connection owns this temporary table. Never persist a rowid
    // across a data_version change. The only payload is an ordered list of IDs.
    pub(crate) fn build_history(&self, q: &Scope) -> Result<usize> {
        let a = &q.author;
        ensure!(
            !a.uid.is_empty() && a.uid != "0" && a.uid.bytes().all(|b| b.is_ascii_digit()),
            "UID 无效"
        );
        let order = match q.order {
            1 => "c.time ASC",
            2 => "c.likes DESC,c.time DESC",
            3 => "c.bv,c.time DESC",
            _ => "c.time DESC",
        };
        self.register_fold()?;
        self.0.execute_batch(
            "DROP TABLE IF EXISTS temp.author_rows;
            CREATE TEMP TABLE author_rows(seq INTEGER PRIMARY KEY,rid INTEGER NOT NULL)",
        )?;
        let term = q.term.trim().to_lowercase();
        let sql = format!(
            "INSERT INTO temp.author_rows(rid)
            SELECT c.rowid FROM comments c WHERE c.uid=?1 AND (?2='' OR (c.time>=?2 AND c.time<?3))
            AND (?4='' OR c.bv=?4) AND (?5='' OR instr(fold_text(c.body),?5)>0)
            ORDER BY {order},c.rowid DESC"
        );
        Ok(self
            .0
            .execute(&sql, [&a.uid, &a.from, &a.to, &q.bv, &term])?)
    }
    fn history_select(page: bool) -> String {
        let range = if page {
            "WHERE h.seq BETWEEN ?1 AND ?2"
        } else {
            ""
        };
        format!(
            "SELECT {COMMENT_COLUMNS} FROM temp.author_rows h JOIN comments c ON c.rowid=h.rid
            JOIN videos v ON v.bv=c.bv {MEDIA_JOIN} {range} ORDER BY h.seq"
        )
    }
    pub(crate) fn author_page(&self, page: usize) -> Result<Vec<Row>> {
        let start = page * PAGE;
        let mut stmt = self.0.prepare(&Self::history_select(true))?;
        Ok(stmt
            .query_map([start + 1, start + PAGE], read_row)?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub(crate) fn history_insights(&self) -> Result<Insights> {
        // Keep the first example in the selected order even when it falls on a later page.
        let mut months = std::collections::BTreeMap::<String, Bucket>::new();
        let mut contacts = std::collections::HashMap::<String, Bucket>::new();
        let mut stmt=self.0.prepare("SELECT c.time,c.bv,c.id,c.root,p.uid,p.name
            FROM temp.author_rows h JOIN comments c ON c.rowid=h.rid
            LEFT JOIN comments p ON c.root<>'' AND p.bv=c.bv AND p.id=coalesce(nullif(c.parent,''),c.root)
            AND p.uid<>c.uid AND p.uid NOT IN ('','0') ORDER BY h.seq")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let time = r.get_ref(0)?.as_str()?;
            let month = time
                .get(..7)
                .filter(|s| s.as_bytes()[4] == b'-')
                .unwrap_or("时间未知");
            let bucket = |label: String| -> Result<Bucket> {
                Ok(Bucket {
                    label,
                    count: 1,
                    bv: r.get(1)?,
                    id: r.get(2)?,
                    root: r.get(3)?,
                })
            };
            if let Some(b) = months.get_mut(month) {
                b.count += 1;
            } else {
                months.insert(month.to_owned(), bucket(month.to_owned())?);
            }
            if let Some(uid) = r.get_ref(4)?.as_str_or_null()? {
                if let Some(b) = contacts.get_mut(uid) {
                    b.count += 1;
                } else {
                    let name = r.get_ref(5)?.as_str()?;
                    contacts.insert(uid.to_owned(), bucket(format!("{name}  ·  UID {uid}"))?);
                }
            }
        }
        let mut contacts: Vec<_> = contacts.into_values().collect();
        contacts.sort_unstable_by(|a, b| b.count.cmp(&a.count).then(a.label.cmp(&b.label)));
        contacts.truncate(10);
        Ok(Insights {
            months: months.into_values().rev().collect(),
            contacts,
        })
    }
    pub(crate) fn history_csv(
        &self,
        q: &Scope,
        dir: &Path,
        stop: &AtomicBool,
    ) -> Result<std::path::PathBuf> {
        self.read_snapshot(|db| {
            db.build_history(q)?;
            let mut stmt = db.0.prepare(&Self::history_select(false))?;
            db.write_csv(&format!("UID-{}", q.author.uid), stmt.query([])?, dir, stop)
        })
    }
}
