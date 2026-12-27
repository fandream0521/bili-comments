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
