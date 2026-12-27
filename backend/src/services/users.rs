pub mod history;
use crate::domain::User;
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Field {
    Name,
    Uid,
    #[default]
    Total,
    Videos,
    Roots,
    Replies,
    Likes,
    Last,
}

use Field::*;

fn compare(a: &User, b: &User, field: Field) -> std::cmp::Ordering {
    match field {
        Name => a.name.cmp(&b.name),
        Uid => (a.uid.len(), &a.uid).cmp(&(b.uid.len(), &b.uid)),
        Total => a.total.cmp(&b.total),
        Videos => a.videos.cmp(&b.videos),
        Roots => a.roots.cmp(&b.roots),
        Replies => a.replies().cmp(&b.replies()),
        Likes => a.likes.cmp(&b.likes),
        Last => a.last.cmp(&b.last),
    }
}

pub fn sort(users: &mut [User], field: Field, ascending: bool) {
    users.sort_unstable_by(|a, b| {
        let order = compare(a, b, field);
        (if ascending { order } else { order.reverse() })
            .then_with(|| b.total.cmp(&a.total))
            .then_with(|| b.last.cmp(&a.last))
            .then_with(|| compare(a, b, Uid))
    });
}
pub struct Filter<'a> {
    pub term: &'a str,
    pub multi: bool,
    pub kind: u8,
    pub limits: Option<[(i64, i64); 3]>,
}
impl Filter<'_> {
    pub fn matching(&self, users: &[User]) -> Vec<usize> {
        let term = self.term.trim().to_lowercase();
        let limits = self.limits;
        users
            .iter()
            .enumerate()
            .filter_map(|(i, u)| {
                ((!self.multi || u.videos > 1)
                    && match self.kind {
                        2 => u.total > 1,
                        3 => u.total == 1,
                        _ => true,
                    }
                    && limits.is_some_and(|ranges| {
                        ranges
                            .into_iter()
                            .zip([u.total as i64, u.videos as i64, u.likes])
                            .all(|((min, max), n)| (min..=max).contains(&n))
                    })
                    && (term.is_empty()
                        || u.uid.contains(&term)
                        || u.name.to_lowercase().contains(&term)))
                .then_some(i)
            })
            .collect()
    }
}
