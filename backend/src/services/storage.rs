//! One place owns desktop file names and allowed import locations.
use crate::store::Store;
use anyhow::{Result, ensure};
use std::path::{Path, PathBuf};

pub struct Storage(PathBuf);
impl Storage {
    pub fn local() -> Self {
        Self(
            PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into()))
                .join("BiliComments"),
        )
    }
    pub fn under(root: &Path) -> Self {
        Self(root.to_owned())
    }
    pub fn open(&self) -> Result<Store> {
        std::fs::create_dir_all(&self.0)?;
        Store::open(self.database())
    }
    pub fn database(&self) -> PathBuf {
        self.0.join("comments.db")
    }
    pub fn embedding_model(&self) -> PathBuf {
        self.0.join("Models").join("bge-small-zh-v1.5")
    }
    pub fn profiles(&self) -> PathBuf {
        self.0.join("Profiles")
    }
    pub fn images(&self) -> PathBuf {
        self.0.join("images.db")
    }
    pub fn exports(&self) -> PathBuf {
        self.0.join("Exports")
    }
    fn backups(&self) -> PathBuf {
        self.0.join("Backups")
    }
    fn exchange(&self) -> PathBuf {
        self.0.join("Exchange")
    }
    pub fn backup_files(&self) -> Result<Vec<String>> {
        options(&self.backups(), "db")
    }
    pub fn exchange_files(&self) -> Result<Vec<String>> {
        options(&self.exchange(), "jsonl")
    }
    pub fn backup(&self, db: &Store) -> Result<PathBuf> {
        db.backup(&self.backups())
    }
    pub fn export(&self, db: &Store) -> Result<PathBuf> {
        db.exchange_export(&self.exchange())
    }
    pub fn restore(&self, db: &mut Store, name: &str, full: bool) -> Result<PathBuf> {
        let dir = self.backups();
        db.restore_scope(&dir, &dir.join(name), full)
    }
    pub fn import(&self, db: &mut Store, name: &str) -> Result<usize> {
        let files = self.exchange();
        let path = files.join(name);
        ensure!(
            path.canonicalize()?.parent() == Some(files.canonicalize()?.as_path())
                && path.extension().is_some_and(|x| x == "jsonl"),
            "导入路径无效"
        );
        db.exchange_import(&path)
    }
    pub fn remove(&self, db: &mut Store, video: bool, target: &str) -> Result<(usize, PathBuf)> {
        db.remove_local(&self.backups(), video, target)
    }
}
fn options(dir: &Path, extension: &str) -> Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    let mut names = vec![];
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|e| e == extension)
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            names.push(name);
        }
    }
    names.sort_unstable_by(|a, b| b.cmp(a));
    Ok(names)
}

use super::tasks::Task;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Usage {
    pub main: u64,
    pub wal: u64,
    pub pages: u64,
    pub free: u64,
    pub images: u64,
    pub vectors: u64,
    pub backups: u64,
    pub exports: u64,
    pub exchange: u64,
}
pub struct Compaction {
    stop: Arc<AtomicBool>,
    task: Task<()>,
}
impl Compaction {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn poll(&self) -> Option<Result<()>> {
        self.task.poll()
    }
}
impl Drop for Compaction {
    fn drop(&mut self) {
        self.cancel();
    }
}
fn bytes(path: impl AsRef<Path>) -> Result<u64> {
    match std::fs::metadata(path) {
        Ok(m) => Ok(m.len()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e.into()),
    }
}
fn folder(path: PathBuf) -> Result<u64> {
    let mut size = 0;
    if path.try_exists()? {
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                size += entry.metadata()?.len();
            }
        }
    }
    Ok(size)
}
impl Storage {
    pub fn usage(&self, db: &Store) -> Result<Usage> {
        let (pages, free) = db.page_usage()?;
        let vectors = crate::store::vectors::index_path(&self.database());
        Ok(Usage {
            main: bytes(self.database())?,
            wal: bytes(self.database().with_extension("db-wal"))?,
            pages,
            free,
            images: bytes(self.images())?,
            vectors: bytes(&vectors)? + bytes(vectors.with_extension("db-wal"))?,
            backups: folder(self.backups())?,
            exports: folder(self.exports())?,
            exchange: folder(self.exchange())?,
        })
    }
    pub fn clear_vectors(&self) -> Task<()> {
        let path = self.database();
        Task::run(move || crate::store::vectors::clear(&path))
    }
    pub fn compact(&self) -> Compaction {
        let path = self.database();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let task = Task::run(move || Store::compact(&path, flag));
        Compaction { task, stop }
    }
}
#[test]
fn compaction_keeps_documents_and_reports_reclaimed_pages() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "bili-space-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let storage = Storage::under(&dir);
    let db = storage.open()?;
    let conn = rusqlite::Connection::open(storage.database())?;
    conn.execute_batch("INSERT INTO videos VALUES('BV0000000001','测试',1,0);
        INSERT INTO comments VALUES('BV0000000001','1','42','作者','保留正文','','','',0);
        CREATE TABLE sample(data BLOB); INSERT INTO sample VALUES(zeroblob(2000000)); DROP TABLE sample;")?;
    drop(conn);
    std::fs::create_dir(storage.exports())?;
    std::fs::write(storage.exports().join("test.csv"), "sample")?;
    let before = storage.usage(&db)?;
    assert!(before.free > 1000000);
    assert_eq!(before.exports, 6);
    let job = storage.compact();
    let start = std::time::Instant::now();
    loop {
        if let Some(r) = job.poll() {
            r?;
            break;
        }
        ensure!(start.elapsed().as_secs() < 30, "压缩超时");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let after = storage.usage(&db)?;
    assert!(after.pages < before.pages);
    assert_eq!(after.free, 0);
    assert_eq!(after.exports, 6);
    assert_eq!(db.list("", "42", "")?[0].item.body, "保留正文");
    db.integrity()?;
    drop(db);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
