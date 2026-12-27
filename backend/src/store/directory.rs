use super::*;
use crate::services::users::{Field, FilterPage, PAGE, UserPage};
use rusqlite::{OptionalExtension, functions::FunctionFlags};

fn aggregate(bv: &str, single: bool) -> String {
    // A single-video ranking still reports all videos in the period.
    let videos = if bv.is_empty() {
        "count(DISTINCT c.bv)"
    } else {
        "(SELECT count(DISTINCT b.bv) FROM comments b WHERE b.uid=c.uid
                      AND (?2='' OR (b.time>=?2 AND b.time<?3)))"
    };
    let scope = if bv.is_empty() { "?1=''" } else { "c.bv=?1" };
    let author = if single { " AND c.uid=?4" } else { "" };
    format!(
        "SELECT c.uid,
                    coalesce((SELECT name FROM comments
                              WHERE uid=c.uid AND trim(name)<>''
                              ORDER BY time DESC, rowid DESC LIMIT 1), '未命名用户'),
                    count(*), {videos}, count(*) FILTER(WHERE root=''),
                    sum(likes), coalesce(min(nullif(time,'')),''), max(time)
             FROM comments c
             WHERE uid<>'' AND uid<>'0' AND uid NOT GLOB '*[^0-9]*'
               AND {scope} {author} AND (?2='' OR (c.time>=?2 AND c.time<?3))
             GROUP BY uid",
    )
}
fn user(r: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        uid: r.get(0)?,
        name: r.get(1)?,
        total: r.get(2)?,
        videos: r.get(3)?,
        roots: r.get(4)?,
        likes: r.get(5)?,
        first: r.get(6)?,
        last: r.get(7)?,
    })
}
impl Store {
    pub(super) fn register_fold(&self) -> Result<()> {
        self.0.create_scalar_function(
            "fold_text",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| Ok(ctx.get::<String>(0)?.to_lowercase()),
        )?;
        Ok(())
    }
    pub fn users_in(&self, bv: &str, from: &str, to: &str) -> Result<Vec<User>> {
        let mut stmt = self.0.prepare_cached(&aggregate(bv, false))?;
        Ok(stmt
            .query_map([bv, from, to], user)?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn user_in(&self, bv: &str, from: &str, to: &str, uid: &str) -> Result<Option<User>> {
        Ok(self
            .0
            .query_row(&aggregate(bv, true), [bv, from, to, uid], user)
            .optional()?)
    }
    pub(crate) fn directory(&self, q: &FilterPage, rebuild: bool) -> Result<UserPage> {
        let db = &self.0;
        if rebuild {
            self.register_fold()?;
            db.execute_batch("DROP TABLE IF EXISTS temp.people;
                CREATE TEMP TABLE people(uid TEXT,name TEXT,total INTEGER,videos INTEGER,roots INTEGER,likes INTEGER,first TEXT,last TEXT, folded TEXT AS (fold_text(name)) STORED);")?;
            db.execute(
                // The table is immutable for this snapshot. Rowid follows the
                // default ranking, so late pages need no sort or index lookups.
                &format!(
                    "INSERT INTO temp.people {} ORDER BY 3 DESC,8 DESC,length(c.uid),c.uid",
                    aggregate(&q.bv, false)
                ),
                [&q.bv, &q.from, &q.to],
            )?;
            db.execute_batch(
                "DROP TABLE IF EXISTS temp.people_summary;
                CREATE TEMP TABLE people_summary AS SELECT count(*) AS n,
                count(*) FILTER(WHERE videos>1) AS cross_video,
                count(*) FILTER(WHERE total=1) AS once, count(*) FILTER(WHERE likes>=0) AS eligible FROM temp.people",
            )?;
        }
        let (total, cross, once, eligible): (usize, usize, usize, usize) = db.query_row(
            "SELECT n,cross_video,once,eligible FROM temp.people_summary",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let [(a, b), (c, d), (e, f)] = q.limits.unwrap_or([(1, 0); 3]);
        let term = q.term.trim().to_lowercase();
        let args = params![term, q.multi, q.kind, a, b, c, d, e, f];
        let filter = "FROM temp.people WHERE (?1='' OR instr(uid,?1) OR instr(folded,?1))
            AND (NOT ?2 OR videos>1) AND (?3<>2 OR total>1) AND (?3<>3 OR total=1)
            AND total BETWEEN ?4 AND ?5 AND videos BETWEEN ?6 AND ?7 AND likes BETWEEN ?8 AND ?9";
        let (matched, filter, args) =
            if term.is_empty() && !q.multi && q.kind == 0 && q.limits == Some([(0, i64::MAX); 3]) {
                (
                    eligible,
                    if eligible == total {
                        "FROM temp.people"
                    } else {
                        "FROM temp.people WHERE likes>=0"
                    },
                    rusqlite::params![],
                )
            } else {
                let n: usize =
                    db.query_row(&format!("SELECT count(*) {filter}"), args, |r| r.get(0))?;
                (n, filter, args)
            };
        let page = q.page.min(matched.saturating_sub(1) / PAGE);
        let dir = if q.ascending { "ASC" } else { "DESC" };
        let field = match q.field {
            Field::Uid => format!("length(uid) {dir},uid"),
            Field::Name => "name".into(),
            Field::Total => "total".into(),
            Field::Videos => "videos".into(),
            Field::Roots => "roots".into(),
            Field::Replies => "(total-roots)".into(),
            Field::Likes => "likes".into(),
            Field::Last => "last".into(),
        };
        let order = if q.field == Field::Total && !q.ascending {
            "rowid".to_owned()
        } else {
            format!("{field} {dir},total DESC,last DESC,length(uid),uid")
        };
        let mut stmt = db.prepare(&format!(
            "SELECT * {filter} ORDER BY {order} LIMIT {PAGE} OFFSET {}",
            page * PAGE
        ))?;
        let rows = stmt
            .query_map(args, user)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(UserPage {
            rows,
            total,
            cross,
            once,
            matched,
            page,
        })
    }
}

#[test]
fn directory_paging_filters_and_snapshot_updates() -> Result<()> {
    use crate::services::{tasks::Task, users::Pager};
    use std::time::{Duration, Instant};
    fn wait(t: Task<UserPage>) -> Result<UserPage> {
        let start = Instant::now();
        loop {
            if let Some(r) = t.poll() {
                return r;
            }
            ensure!(start.elapsed() < Duration::from_secs(10), "用户列表超时");
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    let path = std::env::temp_dir().join(format!(
        "bili-directory-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let db = Store::open(&path)?;
    db.0.execute_batch(
        "INSERT INTO videos VALUES('BV0000000001','测试',62,0);
        WITH RECURSIVE ids(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM ids WHERE i<62)
        INSERT INTO comments SELECT 'BV0000000001',i,i,'Üser'||i,'测试','','','',0 FROM ids;",
    )?;
    let mut pager = Pager::default();
    for _ in 0..5 {
        drop(pager.request(&db, FilterPage::default()));
    }
    let mut ids = vec![];
    for page in [0, 1, usize::MAX] {
        let result = wait(pager.request(
            &db,
            FilterPage {
                page,
                ..Default::default()
            },
        ))?;
        assert_eq!(result.page, page.min(2));
        assert_eq!((result.total, result.once, result.cross), (62, 62, 0));
        ids.extend(result.rows.into_iter().map(|u| u.uid));
    }
    assert_eq!(ids, (1..=62).map(|n| n.to_string()).collect::<Vec<_>>());
    db.0.execute("UPDATE comments SET name='ÄÖÜ' WHERE uid='35'", [])?;
    let result = wait(pager.request(
        &db,
        FilterPage {
            term: " äöü ".into(),
            ..Default::default()
        },
    ))?;
    assert_eq!(result.matched, 1);
    assert_eq!(result.rows[0].uid, "35");
    drop(pager);
    drop(db);
    for _ in 0..100 {
        if std::fs::remove_file(&path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("用户测试库未释放")
}
