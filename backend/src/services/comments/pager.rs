use super::{Query, Result, Row, Store};
use crate::{services::tasks::Task, store::paging::Index, threads::Feed};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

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
struct Cache {
    scope: Scope,
    version: i64,
    index: Index,
}

struct Request {
    scope: Scope,
    order: u8,
    page: usize,
    serial: u64,
    reply: mpsc::Sender<Result<Window>>,
}
impl Request {
    fn read(&self, db: &Store, cache: &mut Option<Cache>) -> Result<Window> {
        db.read_snapshot(|db| {
            let version = db.data_version()?;
            if cache
                .as_ref()
                .is_none_or(|c| c.version != version || c.scope != self.scope)
            {
                *cache = None;
                let index = Index::build(db, &self.scope.query())?;
                *cache = Some(Cache {
                    scope: self.scope.clone(),
                    version,
                    index,
                });
            }
            let index = &mut cache.as_mut().expect("index constructed").index;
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
                sample: index.sample(db)?,
            })
        })
    }
}

/// One worker per library. Rapid edits discard obsolete requests, including
/// SQL already in progress. No open transaction is held between page turns.
#[derive(Default)]
pub struct Pager {
    worker: Option<mpsc::Sender<Request>>,
    path: Option<std::path::PathBuf>,
    generation: Arc<AtomicU64>,
}
impl Pager {
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
    pub fn request(&mut self, db: &Store, scope: Scope, order: u8, page: usize) -> Task<Window> {
        self.cancel();
        let serial = self.generation.load(Ordering::Relaxed);
        let (reply, task) = Task::channel();
        let job = Request {
            scope,
            order,
            page,
            serial,
            reply,
        };
        let Some(path) = db.database_path() else {
            return Task::ready(job.read(db, &mut None));
        };
        if self.path.as_ref() != Some(&path) {
            self.worker = None;
            self.path = Some(path.clone());
        }
        let tx = self.worker.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Request>();
            let generation = self.generation.clone();
            std::thread::spawn(move || {
                let mut cache = None;
                let mut reader = None;
                for job in rx {
                    let serial = job.serial;
                    if generation.load(Ordering::Relaxed) != serial {
                        continue;
                    }
                    let result = (|| {
                        if reader.is_none() {
                            reader = Some(Store::reader(&path)?);
                        }
                        let db = reader.as_ref().expect("reader opened");
                        let token = generation.clone();
                        db.interrupt_when(move || token.load(Ordering::Relaxed) != serial);
                        job.read(db, &mut cache)
                    })();
                    if result.is_err() {
                        reader = None;
                        cache = None;
                    }
                    let _ = job.reply.send(result);
                }
            });
            tx
        });
        if tx.send(job).is_err() {
            self.worker = None;
            return Task::ready(Err(anyhow::anyhow!("评论查询线程已退出，请重试")));
        }
        task
    }
}
impl Drop for Pager {
    fn drop(&mut self) {
        self.cancel();
    }
}
