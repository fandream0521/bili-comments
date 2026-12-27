//! The desktop owns task lifetimes. Dropping a task disconnects producers.
use anyhow::Result;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
pub struct Task<T>(Receiver<Result<T>>);
impl<T: Send + 'static> Task<T> {
    pub fn poll(&self) -> Option<Result<T>> {
        match self.0.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("后台处理意外结束"))),
        }
    }
    pub(crate) fn channel() -> (Sender<Result<T>>, Self) {
        let (tx, rx) = mpsc::channel();
        (tx, Self(rx))
    }
    pub fn ready(value: Result<T>) -> Self {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(value);
        Self(rx)
    }
    pub(crate) fn run(work: impl FnOnce() -> Result<T> + Send + 'static) -> Self {
        Self::stream(move |_| work())
    }
    pub(crate) fn stream(
        work: impl FnOnce(&Sender<Result<T>>) -> Result<T> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = work(&tx);
            let _ = tx.send(result);
        });
        Self(rx)
    }
}
#[test]
fn disconnected_worker_returns_error() {
    let (sender, receiver) = mpsc::channel();
    let task = Task::<u8>(receiver);
    assert!(task.poll().is_none());
    drop(sender);
    assert!(task.poll().unwrap().is_err());
}

use crate::store::Store;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
/// One worker per library. Rapid edits discard obsolete requests, including
/// SQL already in progress. No open transaction is held between page turns.
pub(crate) struct Worker<C, T> {
    worker: Option<mpsc::Sender<Job<C, T>>>,
    path: Option<std::path::PathBuf>,
    generation: Arc<AtomicU64>,
}
impl<C, T> Default for Worker<C, T> {
    fn default() -> Self {
        Self {
            worker: None,
            path: None,
            generation: Default::default(),
        }
    }
}
type Read<C, T> = Box<dyn FnOnce(&Store, &mut C) -> Result<T> + Send>;
struct Job<C, T> {
    read: Read<C, T>,
    serial: u64,
    reply: mpsc::Sender<Result<T>>,
}
impl<C, T> Worker<C, T> {
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}
impl<C: Default + Send + 'static, T: Send + 'static> Worker<C, T> {
    pub fn run(
        &mut self,
        db: &Store,
        read: impl FnOnce(&Store, &mut C) -> Result<T> + Send + 'static,
    ) -> Task<T> {
        self.cancel();
        let serial = self.generation.load(Ordering::Relaxed);
        let (reply, task) = Task::channel();
        let Some(path) = db.database_path() else {
            return Task::ready(read(db, &mut C::default()));
        };
        let job = Job {
            read: Box::new(read),
            serial,
            reply,
        };
        if self.path.as_ref() != Some(&path) {
            self.worker = None;
            self.path = Some(path.clone());
        }
        let tx = self.worker.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Job<C, T>>();
            let generation = self.generation.clone();
            std::thread::spawn(move || {
                let mut cache = C::default();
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
                        (job.read)(db, &mut cache)
                    })();
                    if result.is_err() {
                        reader = None;
                        cache = C::default();
                    }
                    let _ = job.reply.send(result);
                }
            });
            tx
        });
        if tx.send(job).is_err() {
            self.worker = None;
            return Task::ready(Err(anyhow::anyhow!("查询线程已退出，请重试")));
        }
        task
    }
}
impl<C, T> Drop for Worker<C, T> {
    fn drop(&mut self) {
        self.cancel();
    }
}
