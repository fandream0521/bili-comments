use crate::{domain::Row, store::Store};
use anyhow::Result;
pub struct Query<'a> {
    pub bv: &'a str,
    pub uid: &'a str,
    pub text: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub source: &'a str,
    pub thread: bool,
}
pub struct Results {
    pub rows: Vec<Row>,
    pub participants: usize,
    pub counts: (i64, i64),
}
impl Query<'_> {
    pub fn load(&self, db: &Store) -> Result<Results> {
        let mut rows = db.list_source(
            self.bv,
            self.uid.trim(),
            self.text.trim(),
            self.from,
            self.to,
            self.source,
        )?;
        if self.thread {
            rows.retain(|r| r.item.root == self.text || r.item.id == self.text);
        }
        Ok(Results {
            rows,
            participants: db.participants(self.bv, self.from, self.to)?,
            counts: db.counts(self.bv)?,
        })
    }
}
pub fn parent(db: &Store, row: &Row) -> Result<Option<Row>> {
    db.find(
        &row.bv,
        if row.item.parent.is_empty() {
            &row.item.root
        } else {
            &row.item.parent
        },
    )
}
