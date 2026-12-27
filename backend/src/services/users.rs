pub mod history;
use crate::domain::User;
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Field {
    Name,
    Uid,
    #[default]
    Total,
    Videos,
    Roots,
    Replies,
    Likes,
    Last,
}

use super::tasks::{Task, Worker};
use crate::store::Store;
pub const PAGE: usize = 30;
pub struct FilterPage {
    pub bv: String,
    pub from: String,
    pub to: String,
    pub term: String,
    pub multi: bool,
    pub kind: u8,
    pub limits: Option<[(i64, i64); 3]>,
    pub field: Field,
    pub ascending: bool,
    pub page: usize,
}
impl Default for FilterPage {
    fn default() -> Self {
        Self {
            bv: String::new(),
            from: String::new(),
            to: String::new(),
            term: String::new(),
            multi: false,
            kind: 0,
            limits: Some([(0, i64::MAX); 3]),
            field: Field::Total,
            ascending: false,
            page: 0,
        }
    }
}
#[derive(Default)]
pub struct UserPage {
    pub rows: Vec<User>,
    pub total: usize,
    pub cross: usize,
    pub once: usize,
    pub matched: usize,
    pub page: usize,
}
#[derive(PartialEq)]
struct Key(i64, String, String, String);
#[derive(Default)]
pub struct Pager(Worker<Option<Key>, UserPage>);
impl Pager {
    pub fn cancel(&self) {
        self.0.cancel();
    }
    pub fn request(&mut self, db: &Store, q: FilterPage) -> Task<UserPage> {
        self.0.run(db, move |db, cache| {
            db.read_snapshot(|db| {
                let key = Key(
                    db.data_version()?,
                    q.bv.clone(),
                    q.from.clone(),
                    q.to.clone(),
                );
                let result = db.directory(&q, cache.as_ref() != Some(&key))?;
                *cache = Some(key);
                Ok(result)
            })
        })
    }
}
