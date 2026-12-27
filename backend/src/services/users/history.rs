use crate::{
    domain::Row,
    store::{Store, stats::Targets},
};
use anyhow::Result;
use std::collections::HashMap;
pub struct Source {
    pub bv: String,
    pub title: String,
    pub count: usize,
}

#[derive(Default)]
pub struct History {
    pub rows: Vec<Row>,
    pub videos: Vec<Source>,
    targets: Targets,
    pub months: Vec<(String, usize, usize)>,
    pub contacts: Vec<(String, usize, usize)>,
    pub visible: Vec<usize>,
}
impl History {
    pub fn load(db: &Store, uid: &str, from: &str, to: &str) -> Result<Self> {
        let mut history = Self {
            rows: db.list_in("", uid, "", from, to)?,
            targets: db.targets(uid, from, to)?,
            ..Default::default()
        };
        let mut videos = HashMap::new();
        for row in &history.rows {
            let video = videos.entry(&row.bv).or_insert_with(|| Source {
                bv: row.bv.clone(),
                title: row.title.clone(),
                count: 0,
            });
            video.count += 1;
        }
        history.videos = videos.into_values().collect();
        history
            .videos
            .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.bv.cmp(&b.bv)));

        Ok(history)
    }
    pub fn filter(&mut self, search: &str, bv: &str, order: u8) {
        let term = search.trim().to_lowercase();
        self.visible = (0..self.rows.len())
            .filter(|&i| term.is_empty() || self.rows[i].item.body.to_lowercase().contains(&term))
            .filter(|&i| bv.is_empty() || self.rows[i].bv == bv)
            .collect();
        self.visible.sort_by(|&i, &j| {
            let a = &self.rows[i].item;
            let b = &self.rows[j].item;
            let recent = b.time.cmp(&a.time);
            match order {
                1 => recent.reverse(),
                2 => b.likes.cmp(&a.likes).then(recent),
                3 => self.rows[i].bv.cmp(&self.rows[j].bv).then(recent),
                _ => recent,
            }
        });

        let mut months = std::collections::BTreeMap::new();
        let mut contacts = HashMap::new();
        for &i in &self.visible {
            let r = &self.rows[i];
            let month = r
                .item
                .time
                .get(..7)
                .filter(|s| s.as_bytes()[4] == b'-')
                .unwrap_or("时间未知");
            months.entry(month.to_string()).or_insert((0, i)).0 += 1;
            if let Some((uid, name)) = self.targets.get(&(r.bv.clone(), r.item.id.clone())) {
                contacts
                    .entry(uid)
                    .or_insert((format!("{name}  ·  UID {uid}"), 0, i))
                    .1 += 1;
            }
        }
        self.months = months
            .into_iter()
            .rev()
            .map(|(m, (n, i))| (m, n, i))
            .collect();
        self.contacts = contacts.into_values().collect();
        self.contacts
            .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    }
}
