pub use crate::store::CommentQuery as Query;
use crate::{domain::Row, store::Store};
use anyhow::Result;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
mod pager;
pub use pager::{Pager, Scope, Window};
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

pub struct Export {
    task: super::tasks::Task<PathBuf>,
    stop: Arc<AtomicBool>,
}
impl Export {
    pub fn start(db: &Store, scope: Scope, dir: PathBuf) -> Self {
        Self::run(db, move |db, flag| {
            db.stream_csv(&scope.query(), &dir, flag)
        })
    }
    pub fn history(db: &Store, scope: super::users::history::Scope, dir: PathBuf) -> Self {
        Self::run(db, move |db, flag| db.history_csv(&scope, &dir, flag))
    }
    fn run(
        db: &Store,
        write: impl FnOnce(&Store, &AtomicBool) -> Result<PathBuf> + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let task = match db.database_path() {
            Some(path) => super::tasks::Task::run(move || {
                let db = Store::reader(&path)?;
                let check = flag.clone();
                db.interrupt_when(move || check.load(Ordering::Relaxed));
                write(&db, &flag)
            }),
            None => super::tasks::Task::ready(write(db, &flag)),
        };
        Self { task, stop }
    }
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn poll(&self) -> Option<Result<PathBuf>> {
        self.task.poll().map(|r| {
            if r.is_err() && self.stop.load(Ordering::Relaxed) {
                Err(anyhow::anyhow!("已取消导出"))
            } else {
                r
            }
        })
    }
}
impl Drop for Export {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests;
