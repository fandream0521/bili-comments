//! Short read snapshots. Only compact sort keys and SQLite row IDs survive a page turn.
use super::*;
use crate::threads::{PAGE_SIZE, rank};
use std::{cmp::Reverse, collections::HashMap};

#[derive(Default)]
struct Group {
    ids: Vec<i64>,
    main: bool,
    time: String,
    id: String,
    likes: i64,
}
impl Group {
    fn add(&mut self, row: i64, id: &str, root: &str, time: &str, likes: i64) {
        // A filter can hide the root. Feed::rebuild then uses the earliest
        // matching reply as the lead, regardless of insertion order.
        if root.is_empty()
            || (!self.main
                && (self.ids.is_empty() || (time, id) < (self.time.as_str(), self.id.as_str())))
        {
            self.main = root.is_empty();
            self.time.clear();
            self.time.push_str(time);
            self.id.clear();
            self.id.push_str(id);
            self.likes = likes;
        }
        self.ids.push(row);
    }
}

pub(crate) struct Index {
    groups: Vec<Group>,
    order: Option<u8>,
    sample: Vec<i64>,
    popular: Vec<i64>,
    pub total: usize,
    pub participants: usize,
    pub counts: (i64, i64),
}

impl Index {
    pub fn build(
        db: &Store,
        q: &CommentQuery<'_>,
        totals: Option<(usize, (i64, i64))>,
    ) -> Result<Self> {
        let mut lookup = HashMap::<String, HashMap<String, usize>>::new();
        let mut groups = Vec::<Group>::new();
        let mut sample = Vec::new();
        // Keep only the best 100 (likes, rowid) pairs. Include replies even if
        // their root was excluded by the filter.
        let mut top = std::collections::BinaryHeap::new();
        let mut total = 0;
        let mut stmt = db.0.prepare_cached(&q.sql(true))?;
        let mut rows = stmt.query(q.values())?;
        while let Some(row) = rows.next()? {
            let rid = row.get(0)?;
            if total < 100 {
                sample.push(rid);
            }
            let likes: i64 = row.get(5)?;
            let candidate = Reverse((likes, rid));
            if top.len() < 100 {
                top.push(candidate);
            } else if let Some(mut worst) = top.peek_mut()
                && candidate < *worst
            {
                *worst = candidate;
            }
            total += 1;
            let bv = row.get_ref(1)?.as_str()?;
            let id = row.get_ref(2)?.as_str()?;
            let root = row.get_ref(3)?.as_str()?;
            let key = if root.is_empty() { id } else { root };
            let video = match lookup.get_mut(bv) {
                Some(v) => v,
                None => lookup.entry(bv.to_owned()).or_default(),
            };
            let i = match video.get(key) {
                Some(&i) => i,
                None => {
                    let i = groups.len();
                    video.insert(key.to_owned(), i);
                    groups.push(Group::default());
                    i
                }
            };
            groups[i].add(rid, id, root, row.get_ref(4)?.as_str()?, likes);
        }
        drop(lookup);
        let (participants, counts) = match totals {
            Some(t) => t,
            None => (db.participants(q.bv, q.from, q.to)?, db.counts(q.bv)?),
        };
        Ok(Self {
            groups,
            order: None,
            sample,
            popular: top.into_iter().map(|Reverse((_, id))| id).collect(),
            total,
            participants,
            counts,
        })
    }
    pub fn discussions(&self) -> usize {
        self.groups.len()
    }
    pub fn sample(&self, db: &Store, popular: bool) -> Result<Vec<Row>> {
        if !popular {
            return db.rows_by_id(&self.sample);
        }
        let mut rows = db.rows_by_id(&self.popular)?;
        // rows_by_id returns rowid DESC, so a stable sort preserves ties.
        rows.sort_by_key(|r| Reverse(r.item.likes));
        Ok(rows)
    }
    pub fn page(&mut self, db: &Store, order: u8, page: usize) -> Result<(usize, Vec<Row>)> {
        if self.order != Some(order) {
            self.groups.sort_unstable_by(|a, b| {
                rank(
                    order,
                    a.ids.len() - usize::from(a.main),
                    a.likes,
                    &a.time,
                    &a.id,
                )
                .cmp(&rank(
                    order,
                    b.ids.len() - usize::from(b.main),
                    b.likes,
                    &b.time,
                    &b.id,
                ))
                .then_with(|| Reverse(a.ids[0]).cmp(&Reverse(b.ids[0])))
            });
            self.order = Some(order);
        }
        let page = page.min(self.groups.len().saturating_sub(1) / PAGE_SIZE);
        let ids: Vec<_> = self
            .groups
            .iter()
            .skip(page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .flat_map(|g| g.ids.iter().copied())
            .collect();
        Ok((page, db.rows_by_id(&ids)?))
    }
}

impl Store {
    pub(crate) fn data_version(&self) -> Result<i64> {
        Ok(self.0.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }
    pub(crate) fn interrupt_when(&self, cancelled: impl Fn() -> bool + Send + 'static) {
        self.0.progress_handler(4096, Some(cancelled));
    }
    fn rows_by_id(&self, ids: &[i64]) -> Result<Vec<Row>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.0.prepare_cached(&format!(
            "SELECT {COMMENT_COLUMNS} FROM comments c JOIN videos v ON c.bv=v.bv {MEDIA_JOIN}
            WHERE c.rowid IN (SELECT value FROM json_each(?1)) ORDER BY c.rowid DESC"
        ))?;
        let rows = stmt
            .query_map([serde_json::to_string(ids)?], read_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(rows.len() == ids.len(), "评论列表已变化，请重新查询");
        Ok(rows)
    }
}

impl Store {
    pub(crate) fn stream_csv(
        &self,
        q: &CommentQuery<'_>,
        dir: &Path,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<std::path::PathBuf> {
        let base = if q.bv.is_empty() {
            "全部视频"
        } else {
            q.bv
        };
        ensure!(
            base == "全部视频" || parse_bv(base)?.as_str() == base,
            "视频编号无效"
        );
        let mut stmt = self.0.prepare(&q.sql(false))?;
        self.write_csv(base, stmt.query(q.values())?, dir, cancelled)
    }
    pub(super) fn write_csv(
        &self,
        base: &str,
        mut rows: rusqlite::Rows<'_>,
        dir: &Path,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<std::path::PathBuf> {
        use std::{
            fs,
            io::{BufWriter, Write},
            sync::atomic::Ordering,
        };
        fs::create_dir_all(dir)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let path = dir.join(format!("{base}-{stamp}.csv"));
        let tmp = path.with_extension("partial");
        let file = fs::File::create_new(&tmp)?;
        let result = (|| -> Result<()> {
            let mut out = BufWriter::new(file);
            out.write_all(csv(&[]).as_bytes())?;
            let mut line = String::new();
            while let Some(row) = rows.next()? {
                ensure!(!cancelled.load(Ordering::Relaxed), "已取消导出");
                line.clear();
                append_csv(&mut line, &read_row(row)?);
                out.write_all(line.as_bytes())?;
            }
            out.flush()?;
            drop(out);
            ensure!(!cancelled.load(Ordering::Relaxed), "已取消导出");
            fs::rename(&tmp, &path)?;
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
        Ok(path)
    }
}
