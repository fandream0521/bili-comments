use super::tasks::Task;
use crate::{knowledge::Summary, store::Store};
use anyhow::Result;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

pub enum Review {
    Complete(Result<()>),
    Background(Running),
}
pub struct Running {
    total: usize,
    progress: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    result: Task<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Review {
    pub fn start(
        db: &mut Store,
        owner: &str,
        docs: Vec<Summary>,
        publish: bool,
        remote: bool,
    ) -> Result<Self> {
        let total = docs.len();
        let owner = owner.to_owned();
        let progress = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let count = progress.clone();
        let stop = cancel.clone();
        let review = move |store: &mut Store| {
            store.review_many(&owner, &docs, publish, remote, |done| {
                count.store(done, Ordering::Relaxed);
                !stop.load(Ordering::Acquire)
            })
        };
        let result = match db.review_connection()? {
            Some(mut other) => Task::run(move || review(&mut other)),
            None => return Ok(Self::Complete(review(db))),
        };
        Ok(Self::Background(Running {
            total,
            progress,
            cancel,
            result,
        }))
    }
}
impl Running {
    pub fn total(&self) -> usize {
        self.total
    }
    pub fn progress(&self) -> usize {
        self.progress.load(Ordering::Relaxed)
    }
    pub fn stopping(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub fn poll(&self) -> Option<Result<()>> {
        self.result.poll()
    }
}
