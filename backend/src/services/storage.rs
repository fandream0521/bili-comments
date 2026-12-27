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
