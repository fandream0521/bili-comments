//! Bounded downloads and thumbnail storage, independent of GUI bitmaps.
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use std::{
    io::Cursor,
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender, sync_channel},
    time::Duration,
};
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

// Only accept public Bilibili image hosts. Never attach the WebView profile.
fn image_url(raw: &str) -> Result<String> {
    let path = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .or_else(|| raw.strip_prefix("//"))
        .ok_or_else(|| anyhow::anyhow!("无效地址"))?;
    let url = format!("https://{path}");
    let uri: ureq::http::Uri = url.parse()?;
    ensure!(
        url.len() <= 2048
            && matches!(
                uri.authority().map(|a| a.as_str()),
                Some("i0.hdslb.com" | "i1.hdslb.com" | "i2.hdslb.com" | "i3.hdslb.com")
            )
            && uri.path().starts_with("/bfs/"),
        "非站内配图"
    );
    Ok(url)
}

fn decode(bytes: &[u8]) -> Result<Thumbnail> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(10000);
    limits.max_image_height = Some(10000);
    limits.max_alloc = Some(96 << 20);
    reader.limits(limits);
    let img = reader.decode()?;
    let img = if img.width().max(img.height()) > 512 {
        img.thumbnail(512, 512)
    } else {
        img
    };
    Ok(Thumbnail {
        width: img.width(),
        height: img.height(),
        rgba: img.into_rgba8().into_raw(),
    })
}

fn cache(path: PathBuf) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS images(url TEXT UNIQUE, data BLOB NOT NULL)")?;
    Ok(db)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .max_redirects(0)
        .build()
        .new_agent()
}

fn load(agent: &ureq::Agent, db: Option<&Connection>, raw: &str) -> Result<Thumbnail> {
    let url = image_url(raw)?;
    if let Some(db) = db
        && let Ok(bytes) = db.query_row("SELECT data FROM images WHERE url=?", [&url], |r| {
            r.get::<_, Vec<u8>>(0)
        })
        && let Ok(bitmap) = decode(&bytes)
    {
        return Ok(bitmap);
    }
    let mut response = agent
        .get(&url)
        .header("Referer", "https://www.bilibili.com/")
        .call()?;
    ensure!(response.status().is_success(), "图片请求失败");
    let bytes = response
        .body_mut()
        .with_config()
        .limit(10 << 20)
        .read_to_vec()?;
    let bitmap = decode(&bytes)?;
    if let Some(db) = db {
        let _ = db.execute(
            "INSERT OR REPLACE INTO images(url,data) VALUES(?,?)",
            params![url, bytes],
        );
        // Keep the newest 128 MiB of downloaded files.
        let _ = trim(db, 128 << 20);
    }
    Ok(bitmap)
}

fn trim(db: &Connection, limit: i64) -> Result<()> {
    db.execute("DELETE FROM images WHERE rowid IN (
        SELECT rowid FROM (SELECT rowid,SUM(length(data)) OVER (ORDER BY rowid DESC) AS bytes FROM images)
        WHERE bytes>?1)",[limit])?;
    Ok(())
}
#[test]
fn keep_newest_cache_entries() -> Result<()> {
    let db = cache(":memory:".into())?;
    for url in ["a", "b", "c"] {
        db.execute("INSERT INTO images VALUES(?1,zeroblob(10))", [url])?;
    }
    trim(&db, 15)?;
    assert_eq!(
        db.query_row("SELECT group_concat(url) FROM images", [], |r| r
            .get::<_, String>(0))?,
        "c"
    );
    trim(&db, 0)?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM images", [], |r| r.get::<_, usize>(0))?,
        0
    );
    Ok(())
}
pub struct Loader {
    tx: SyncSender<String>,
    rx: Receiver<(String, Option<Thumbnail>)>,
    path: PathBuf,
}
impl Loader {
    pub fn new(path: PathBuf) -> Self {
        let file = path.clone();
        let (tx, jobs) = sync_channel::<String>(12);
        let (results, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let db = cache(file).ok();
            let agent = agent();
            while let Ok(url) = jobs.recv() {
                let image = load(&agent, db.as_ref(), &url).ok();
                if results.send((url, image)).is_err() {
                    break;
                }
            }
        });
        Self { tx, rx, path }
    }
    pub fn enqueue(&self, url: &str) -> bool {
        self.tx.try_send(url.to_owned()).is_ok()
    }
    pub fn next_ready(&self) -> Option<(String, Option<Thumbnail>)> {
        self.rx.try_recv().ok()
    }
    pub fn clear(&self) -> Result<()> {
        self.reduce(0)
    }
    pub fn reduce(&self, limit: i64) -> Result<()> {
        let db = cache(self.path.clone())?;
        trim(&db, limit)?;
        db.execute_batch("VACUUM;")?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allow_only_site_images() {
        assert_eq!(
            image_url("//i0.hdslb.com/bfs/a.jpg").unwrap(),
            "https://i0.hdslb.com/bfs/a.jpg"
        );
        assert!(
            image_url("http://i2.hdslb.com/bfs/emote/test.png")
                .unwrap()
                .starts_with("https://")
        );
        for url in [
            "https://other.com/bfs/a",
            "https://i0.hdslb.com.xyz/bfs/a",
            "https://i0.hdslb.com@other.com/bfs/a",
            "file:///bfs/a",
            "https://i0.hdslb.com/a",
        ] {
            assert!(image_url(url).is_err());
        }
    }

    fn sample_png() -> Vec<u8> {
        let mut dst = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(128, 128)
            .write_to(&mut dst, image::ImageFormat::Png)
            .unwrap();
        dst.into_inner()
    }
    #[test]
    fn cached_image_preview() {
        let db = cache(":memory:".into()).unwrap();
        let url = "https://i1.hdslb.com/bfs/test.png";
        let sample = &sample_png()[..];
        db.execute(
            "INSERT INTO images(url,data) VALUES(?,?)",
            params![url, sample],
        )
        .unwrap();
        let image = load(&agent(), Some(&db), url).unwrap();
        assert_eq!((image.width, image.height), (128, 128));
        assert_eq!(image.rgba.len(), 128 * 128 * 4);
        assert!(decode(b"bad image").is_err());
    }

    #[test]
    #[ignore = "需要连接 B 站图片服务"]
    fn public_emote_download() {
        let db = cache(":memory:".into()).unwrap();
        let url = "https://i0.hdslb.com/bfs/emote/ed04066ea7124106d17ffcaf75600700e5442f5c.png";
        let bitmap = load(&agent(), Some(&db), url).unwrap();
        assert!(bitmap.width > 0);
        assert_eq!(
            db.query_row("SELECT count(*) FROM images", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
}
