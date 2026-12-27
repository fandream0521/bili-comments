pub use crate::store::CommentQuery as Query;
use crate::{domain::Row, store::Store};
use anyhow::Result;
pub struct Results {
    pub rows: Vec<Row>,
    pub participants: usize,
    pub counts: (i64, i64),
}
impl Query<'_> {
    pub fn load(&self, db: &Store) -> Result<Results> {
        let rows = db.matching_comments(&Query {
            uid: self.uid.trim(),
            text: self.text.trim(),
            ..*self
        })?;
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
