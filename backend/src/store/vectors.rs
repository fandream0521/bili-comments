//! Rebuildable index stored beside, never in, the source database.
use super::*;
use anyhow::Context;
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub(crate) type Key = [u8; 32];
pub(crate) struct Index(Connection);
pub(crate) fn index_path(db: &Path) -> std::path::PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(".vectors.db");
    name.into()
}
pub(crate) fn clear(path: &Path) -> Result<()> {
    let file = index_path(path);
    if !file.try_exists()? {
        return Ok(());
    }
    let conn = Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.execute_batch("PRAGMA trusted_schema=OFF; DELETE FROM embeddings;")?;
    conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
        .context("向量已清空，但未能回收全部缓存空间")?;
    Ok(())
}
impl Index {
    pub fn open(db: &Store) -> Result<Self> {
        let conn = if let Some(path) = db.database_path() {
            Connection::open(index_path(&path)).context("无法打开本机向量缓存")?
        } else {
            Connection::open_in_memory()?
        };
        conn.execute_batch(
            "PRAGMA trusted_schema=OFF;
            PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            PRAGMA cache_size=-16384;
            CREATE TABLE IF NOT EXISTS embeddings(
              digest BLOB NOT NULL UNIQUE, data BLOB NOT NULL, checksum BLOB NOT NULL
            );",
        )
        .context("向量缓存不可用，请关闭程序后移走 comments.db.vectors.db 及其附属文件")?;
        Ok(Self(conn))
    }
    pub fn load(&mut self, keys: &[Key]) -> Result<HashMap<Key, Vec<f32>>> {
        let tx = self.0.transaction()?;
        let mut out = HashMap::new();
        {
            let mut q=tx.prepare_cached("SELECT data,checksum FROM embeddings WHERE digest=? AND length(data) BETWEEN 2048 AND 22528")?;
            for key in keys {
                if out.contains_key(key) {
                    continue;
                }
                let row = q
                    .query_row([key.as_slice()], |r| {
                        Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
                    })
                    .optional()?;
                if let Some((bytes, checksum)) = row
                    && bytes.len() % 2048 == 0
                    && Sha256::new()
                        .chain_update(key)
                        .chain_update(&bytes)
                        .finalize()[..]
                        == checksum
                {
                    let v: Vec<_> = bytes
                        .chunks_exact(4)
                        .map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
                        .collect();
                    if v.iter().all(|x| x.is_finite()) {
                        out.insert(*key, v);
                    }
                }
            }
        }
        tx.commit()?;
        Ok(out)
    }
    pub fn save(&mut self, batch: &HashMap<Key, Vec<f32>>) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let tx = self.0.transaction()?;
        {
            let mut q = tx.prepare_cached(
                "INSERT INTO embeddings(digest,data,checksum) VALUES(?,?,?)
                ON CONFLICT(digest) DO UPDATE SET data=excluded.data,checksum=excluded.checksum",
            )?;
            for (key, parts) in batch {
                let data: Vec<_> = parts.iter().flat_map(|v| v.to_le_bytes()).collect();
                let checksum = Sha256::new()
                    .chain_update(key)
                    .chain_update(&data)
                    .finalize();
                q.execute(params![key.as_slice(), data, &checksum[..]])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
#[test]
fn damaged_embedding_rebuilt() -> Result<()> {
    let db = Store::open(":memory:")?;
    let mut index = Index::open(&db)?;
    let batch = HashMap::from([([1; 32], vec![0.25; 1024])]);
    index.save(&batch)?;
    index
        .0
        .execute("UPDATE embeddings SET data=zeroblob(4096)", [])?;
    assert!(index.load(&[[1; 32]])?.is_empty());
    index.save(&batch)?;
    assert_eq!(index.load(&[[1; 32]])?, batch);
    Ok(())
}
