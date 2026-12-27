use super::{Query, Result, Row, Store};
use crate::services::tasks::Worker;
use crate::{services::tasks::Task, store::paging::Index, threads::Feed};
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Scope {
    pub bv: String,
    pub uid: String,
    pub text: String,
    pub from: String,
    pub to: String,
    pub source: String,
    pub thread: bool,
}
impl Scope {
    pub(super) fn query(&self) -> Query<'_> {
        Query {
            bv: &self.bv,
            uid: self.uid.trim(),
            text: self.text.trim(),
            from: &self.from,
            to: &self.to,
            source: &self.source,
            thread: self.thread,
        }
    }
}

pub struct Window {
    pub rows: Vec<Row>,
    pub feed: Feed,
    pub total: usize,
    pub discussions: usize,
    pub participants: usize,
    pub counts: (i64, i64),
    pub sample: Vec<Row>,
}
struct Entry {
    scope: Scope,
    index: Index,
}

#[derive(Default)]
struct Cache {
    version: i64,
    entries: Vec<Entry>,
}
struct Request {
    popular: bool,
    scope: Scope,
    order: u8,
    page: usize,
}
impl Request {
    fn read(&self, db: &Store, cache: &mut Cache) -> Result<Window> {
        db.read_snapshot(|db| {
            let version = db.data_version()?;
            if cache.version != version {
                cache.entries.clear();
                cache.version = version;
            }
            let entry = if let Some(i) = cache.entries.iter().position(|c| c.scope == self.scope) {
                cache.entries.remove(i)
            } else {
                let totals = cache
                    .entries
                    .iter()
                    .rev()
                    .find(|c| {
                        c.scope.bv == self.scope.bv
                            && c.scope.from == self.scope.from
                            && c.scope.to == self.scope.to
                    })
                    .map(|c| (c.index.participants, c.index.counts));
                // Keep only small result sets between searches. Never hold two full libraries.
                cache.entries.retain(|c| c.index.total <= 4096);
                let index = Index::build(db, &self.scope.query(), totals)?;
                Entry {
                    scope: self.scope.clone(),
                    index,
                }
            };
            if cache.entries.len() >= 8 {
                cache.entries.remove(0);
            }
            cache.entries.push(entry);
            let index = &mut cache.entries.last_mut().unwrap().index;
            let (page, rows) = index.page(db, self.order, self.page)?;
            let mut feed = Feed {
                order: self.order,
                ..Default::default()
            };
            feed.rebuild(&rows, db)?;
            feed.page = page;
            Ok(Window {
                rows,
                feed,
                total: index.total,
                discussions: index.discussions(),
                participants: index.participants,
                counts: index.counts,
                sample: index.sample(db, self.popular)?,
            })
        })
    }
}

#[derive(Default)]
pub struct Pager(Worker<Cache, Window>);
impl Pager {
    pub fn cancel(&self) {
        self.0.cancel();
    }
    pub fn request(&mut self, db: &Store, scope: Scope, order: u8, page: usize) -> Task<Window> {
        self.request_ranked(db, scope, order, page, false)
    }
    pub fn request_ranked(
        &mut self,
        db: &Store,
        scope: Scope,
        order: u8,
        page: usize,
        popular: bool,
    ) -> Task<Window> {
        self.0.run(db, move |db, cache| {
            Request {
                scope,
                order,
                page,
                popular,
            }
            .read(db, cache)
        })
    }
}
