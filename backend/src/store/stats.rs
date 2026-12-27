use super::Store;
use crate::calendar::Date;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default, Clone, Copy)]
pub struct Counts {
    pub posts: usize,
    pub replies: usize,
    pub likes: usize,
    pub users: usize,
}
impl Counts {
    pub fn roots(&self) -> usize {
        self.posts - self.replies
    }
    fn add(&mut self, reply: bool, likes: usize) {
        self.posts += 1;
        self.replies += usize::from(reply);
        self.likes = self.likes.saturating_add(likes);
    }
}

pub struct Period {
    pub start: Date,
    pub end: Date,
    pub counts: Counts,
}

#[derive(Default)]
pub struct Stats {
    pub counts: Counts,
    pub videos: HashMap<String, Counts>,
    pub cross_video: usize,
    pub previous: Option<(Date, Date, usize)>,
    pub overlap: Vec<(String, String, usize, usize)>,
    pub depth_summary: Option<(f64, f64)>,
    pub frequency: [Counts; 4],
    pub heat: [[usize; 24]; 7],
    pub trend: Vec<Period>,
    pub peak: Option<(Date, usize)>,
    pub depth: [usize; 4],
    pub busy_threads: usize,
    pub busy_replies: usize,
    pub undated: usize,
    pub unknown: usize,
    pub threads: Vec<(String, String, usize)>,
}

fn parse_date(s: &str) -> Option<Date> {
    Date::new(
        s.get(..4)?.parse().ok()?,
        s.get(5..7)?.parse().ok()?,
        s.get(8..10)?.parse().ok()?,
    )
}

fn timeline(daily: BTreeMap<Date, Counts>, range: Option<(Date, Date)>) -> Vec<Period> {
    let (start, end) = match range {
        Some(r) => r,
        None if daily.is_empty() => return vec![],
        None => (
            *daily.first_key_value().unwrap().0,
            *daily.last_key_value().unwrap().0,
        ),
    };
    let days = start.days_until(end) as usize + 1;
    // Preserve empty dates and cap the number of bars for long histories.
    let step = days.div_ceil(42);
    let mut periods: Vec<_> = (0..days)
        .step_by(step)
        .map(|offset| Period {
            start: start.add_days(offset as i64),
            end: start.add_days((offset + step - 1) as i64).min(end),
            counts: Counts::default(),
        })
        .collect();
    for (day, count) in daily {
        let bucket = &mut periods[start.days_until(day) as usize / step].counts;
        bucket.posts += count.posts;
        bucket.replies += count.replies;
    }
    periods
}

impl Store {
    pub fn stats(&self, bv: &str, days: u16, today: Date) -> anyhow::Result<Stats> {
        let range = (days > 0).then(|| (today.add_days(1 - i64::from(days)), today));
        let mut stats = Stats::default();
        let mut daily = BTreeMap::<Date, Counts>::new();
        // Per UID, remember the first video, repeat participation, and number of posts.
        let mut people = HashMap::<String, (usize, bool, usize)>::new();
        let mut by_video = HashMap::<usize, HashSet<String>>::new();
        let mut threads = HashMap::<(usize, String), (bool, usize)>::new();
        let mut stmt = self.0.prepare_cached(
            "SELECT bv,uid,id,root,time,likes FROM comments
             WHERE (?1='' OR bv=?1) AND (?2='' OR (time>=?2 AND time<?3))",
        )?;
        let mut rows = stmt.query(rusqlite::params![
            bv,
            range.map(|r| r.0.to_string()).unwrap_or_default(),
            today.add_days(1).to_string()
        ])?;
        let mut ids = HashMap::<String, usize>::new();
        while let Some(row) = rows.next()? {
            let time = row.get_ref(4)?.as_str()?;
            let date = parse_date(time);
            if range.is_some_and(|(start, end)| !date.is_some_and(|d| (start..=end).contains(&d))) {
                continue;
            }
            let video = row.get_ref(0)?.as_str()?;
            let next = ids.len();
            let index = *ids.entry(video.into()).or_insert(next);
            let uid = row.get_ref(1)?.as_str()?;
            let root = row.get_ref(3)?.as_str()?;
            let likes = row.get::<_, i64>(5)?.max(0) as usize;
            let reply = !root.is_empty();
            let id = if reply {
                root
            } else {
                row.get_ref(2)?.as_str()?
            };
            let thread = threads.entry((index, id.into())).or_default();
            if reply {
                thread.1 += 1;
            } else {
                thread.0 = true;
            }
            stats.counts.add(reply, likes);
            let local = stats.videos.entry(video.into()).or_default();
            local.add(reply, likes);
            if uid.is_empty() || uid == "0" || !uid.bytes().all(|b| b.is_ascii_digit()) {
                stats.unknown += 1;
            } else {
                let person = people.entry(uid.into()).or_insert((index, false, 0));
                person.1 |= person.0 != index;
                person.2 += 1;
                if by_video.entry(index).or_default().insert(uid.into()) {
                    local.users += 1;
                }
            }
            if let Some(day) = date {
                daily.entry(day).or_default().add(reply, 0);
                if let Some(hour) = time
                    .get(11..13)
                    .and_then(|h| h.parse::<usize>().ok())
                    .filter(|&h| h < 24)
                {
                    stats.heat[day.weekday() as usize][hour] += 1;
                }
            } else {
                stats.undated += 1;
            }
        }
        if let Some((start, _)) = range {
            let prior = start.add_days(-i64::from(days));
            let n = self.0.query_row(
                "SELECT count(*) FROM comments WHERE (?1='' OR bv=?1) AND time>=?2 AND time<?3",
                rusqlite::params![bv, prior.to_string(), start.to_string()],
                |r| r.get(0),
            )?;
            stats.previous = Some((prior, start.add_days(-1), n));
        }
        // Cap pairwise intersections for very large libraries.
        let mut videos = ids
            .iter()
            .filter_map(|(bv, i)| by_video.get(i).map(|set| (bv, set)))
            .collect::<Vec<_>>();
        videos.sort_unstable_by_key(|(bv, set)| (std::cmp::Reverse(set.len()), *bv));
        videos.truncate(20);
        for (i, (a, x)) in videos.iter().enumerate() {
            for (b, y) in &videos[i + 1..] {
                let same = x.intersection(y).count();
                if same > 0 {
                    stats.overlap.push((
                        (*a).clone(),
                        (*b).clone(),
                        same,
                        x.len() + y.len() - same,
                    ));
                }
            }
        }
        stats.overlap.sort_by_key(|p| std::cmp::Reverse(p.2));
        stats.overlap.truncate(5);
        stats.counts.users = people.len();
        for (_, cross, n) in people.into_values() {
            stats.cross_video += usize::from(cross);
            let group = match n {
                1 => 0,
                2..=4 => 1,
                5..=9 => 2,
                _ => 3,
            };
            stats.frequency[group].users += 1;
            stats.frequency[group].posts += n;
        }
        stats.peak = daily
            .iter()
            .max_by_key(|(_, v)| v.posts)
            .map(|(&date, c)| (date, c.posts));
        stats.trend = timeline(daily, range);
        let mut ranked = vec![];
        let mut depth = vec![];
        for ((_, id), (present, n)) in threads {
            // A reply in this period may belong to an older discussion.
            if n >= 10 {
                stats.busy_threads += 1;
                stats.busy_replies += n;
            }
            if !present {
                continue;
            }
            let group = match n {
                0 => 0,
                1..=4 => 1,
                5..=9 => 2,
                _ => 3,
            };
            depth.push(n);
            stats.depth[group] += 1;
            if !bv.is_empty() && n > 0 {
                ranked.push((n, id));
            }
        }
        if !depth.is_empty() {
            depth.sort_unstable();
            let n = depth.len();
            stats.depth_summary = Some((
                depth.iter().sum::<usize>() as f64 / n as f64,
                (depth[n / 2] + depth[(n - 1) / 2]) as f64 / 2.,
            ));
        }
        ranked.sort_unstable_by(|a, b| b.cmp(a));
        let mut body = self
            .0
            .prepare_cached("SELECT substr(body,1,80) FROM comments WHERE bv=? AND id=?")?;
        for (n, id) in ranked.into_iter().take(6) {
            let preview: String = body.query_row([bv, &id], |r| r.get(0))?;
            stats
                .threads
                .push((id, preview.replace(['\r', '\n'], " "), n));
        }
        Ok(stats)
    }
}

pub type Targets = HashMap<(String, String), (String, String)>;
impl Store {
    pub fn targets(&self, uid: &str, from: &str, to: &str) -> anyhow::Result<Targets> {
        let mut q = self.0.prepare_cached(
            "SELECT c.bv,c.id,p.uid,p.name FROM comments c JOIN comments p
        ON c.bv=p.bv AND p.id=coalesce(nullif(c.parent,''),c.root)
        WHERE c.uid=?1 AND c.root<>'' AND p.uid<>c.uid AND p.uid NOT IN ('','0')
        AND (?2='' OR (c.time>=?2 AND c.time<?3))",
        )?;
        Ok(q.query_map([uid, from, to], |r| {
            Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?)))
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
}
