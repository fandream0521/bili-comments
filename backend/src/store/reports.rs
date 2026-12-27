//! Explicitly saved reports. Never persist the endpoint, model key, or full Row.
use super::*;
use crate::ai;
use rusqlite::OptionalExtension;

#[derive(Serialize, Deserialize, Clone)]
pub struct Source {
    pub bv: String,
    pub id: String,
    pub root: String,
    pub text: String,
}
impl From<&Row> for Source {
    fn from(r: &Row) -> Self {
        Self {
            bv: r.bv.clone(),
            id: r.item.id.clone(),
            root: r.item.root.clone(),
            text: ai::content(&r.item.body).to_owned(),
        }
    }
}
#[derive(Default)]
pub struct Report {
    pub title: String,
    pub scope: String,
    pub text: String,
    pub sources: Vec<Source>,
}
impl Report {
    pub fn new(title: String, scope: String, text: String, rows: &[Row]) -> Self {
        Self {
            title,
            scope,
            text,
            sources: rows.iter().map(Source::from).collect(),
        }
    }
    pub fn references(&self) -> Vec<usize> {
        ai::citations(&self.text, self.sources.len())
    }
    pub fn checked_references(&self) -> (Vec<usize>, Vec<String>) {
        ai::parse_citations(&self.text, self.sources.len())
    }
    pub fn plain_text(&self) -> String {
        let mut out = format!("{}\n{}\n\n{}", self.title, self.scope, self.text);
        for id in self.references() {
            let source = &self.sources[id - 1];
            out.push_str(&format!(
                "\n\n[{id}] {} · 评论 {}\n{}",
                source.bv, source.id, source.text
            ));
        }
        out
    }
}
pub struct Entry {
    pub id: i64,
    pub title: String,
    pub scope: String,
    pub stamp: String,
}
pub const PAGE: usize = 10;
pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS analysis_reports(
        id INTEGER PRIMARY KEY,owner TEXT NOT NULL,title TEXT NOT NULL,scope TEXT NOT NULL,
        body TEXT NOT NULL,sources TEXT NOT NULL,stamp TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS report_owner ON analysis_reports(owner,id)",
    )?;
    Ok(())
}
impl Store {
    pub fn save_report(&self, owner: &str, r: &Report) -> Result<i64> {
        ensure!(
            !owner.is_empty() && !r.text.trim().is_empty() && (1..=100).contains(&r.sources.len()),
            "报告缺少有效内容"
        );
        let sources = serde_json::to_string(&r.sources)?;
        ensure!(
            sources.len() + r.text.len() <= 2 << 20,
            "报告及样本超过 2 MiB"
        );
        self.0.execute(
            "INSERT INTO analysis_reports(owner,title,scope,body,sources,stamp)
            VALUES(?,?,?,?,?,datetime('now','+8 hours'))",
            params![owner, r.title, r.scope, r.text, sources],
        )?;
        Ok(self.0.last_insert_rowid())
    }
    pub fn report_list(&self, owner: &str, term: &str, page: usize) -> Result<(usize, Vec<Entry>)> {
        let term = term.trim();
        self.read_snapshot(|db|{
            let filter="FROM analysis_reports WHERE owner=?1 AND (?2='' OR instr(title,?2) OR instr(scope,?2) OR instr(body,?2))";
            let count:usize=db.0.query_row(&format!("SELECT count(*) {filter}"),[owner,term],|r|r.get(0))?;
            let offset=page.min(count.saturating_sub(1)/PAGE)*PAGE;
            let mut stmt=db.0.prepare(&format!("SELECT id,title,scope,stamp {filter} ORDER BY id DESC LIMIT {PAGE} OFFSET {offset}"))?;
            let list=stmt.query_map([owner,term],|row| Ok(Entry{id:row.get(0)?,title:row.get(1)?,scope:row.get(2)?,stamp:row.get(3)?}))?.collect::<rusqlite::Result<_>>()?;
            Ok((count,list))
        })
    }
    pub fn report(&self, owner: &str, id: i64) -> Result<Report> {
        let (title, scope, text, sources): (String, String, String, String) = self
            .0
            .query_row(
                "SELECT title,scope,body,sources FROM analysis_reports WHERE owner=? AND id=?",
                params![owner, id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or_else(|| anyhow::anyhow!("当前身份没有这份报告"))?;
        Ok(Report {
            title,
            scope,
            text,
            sources: serde_json::from_str(&sources)?,
        })
    }
    pub fn delete_report(&self, owner: &str, id: i64) -> Result<()> {
        ensure!(
            self.0.execute(
                "DELETE FROM analysis_reports WHERE owner=? AND id=?",
                params![owner, id]
            )? == 1,
            "没有可删除的报告"
        );
        Ok(())
    }
    pub fn verify_source(&self, s: &Source) -> Result<()> {
        let row = self
            .find(&s.bv, &s.id)?
            .ok_or_else(|| anyhow::anyhow!("该评论已不在本机库中"))?;
        ensure!(
            row.item.root == s.root && ai::content(&row.item.body) == s.text,
            "评论内容或所属讨论已改变，请重新分析"
        );
        Ok(())
    }
}

pub type Listing = (usize, Vec<Entry>);
#[derive(Default)]
pub struct Search(crate::services::tasks::Worker<(), Listing>);
impl Search {
    pub fn cancel(&self) {
        self.0.cancel();
    }
    pub fn request(
        &mut self,
        db: &Store,
        owner: String,
        term: String,
        page: usize,
    ) -> crate::services::tasks::Task<Listing> {
        self.0
            .run(db, move |db, _| db.report_list(&owner, &term, page))
    }
}

#[cfg(test)]
mod tests;
