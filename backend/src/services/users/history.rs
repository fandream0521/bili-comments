//! All activity for one local author. Pages and chart examples share one ordered selection.
use super::{PAGE, Task, Worker};
use crate::{
    domain::{Row, User},
    store::Store,
};
use std::sync::Arc;

pub struct Source {
    pub bv: String,
    pub title: String,
    pub count: usize,
}
pub struct Summary {
    pub user: User,
    pub videos: Vec<Source>,
}
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Author {
    pub uid: String,
    pub from: String,
    pub to: String,
}
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Scope {
    pub author: Author,
    pub bv: String,
    pub term: String,
    pub order: u8,
}
pub struct Bucket {
    pub label: String,
    pub count: usize,
    pub bv: String,
    pub id: String,
    pub root: String,
}
#[derive(Default)]
pub struct Insights {
    pub months: Vec<Bucket>,
    pub contacts: Vec<Bucket>,
}
pub struct History {
    pub summary: Arc<Summary>,
    pub rows: Vec<Row>,
    pub matched: usize,
    pub page: usize,
    pub insights: Option<Arc<Insights>>,
}
struct Cache {
    version: i64,
    scope: Scope,
    summary: Arc<Summary>,
    matched: usize,
    insights: Option<Arc<Insights>>,
}
#[derive(Default)]
pub struct Pager(Worker<Option<Cache>, History>);
impl Pager {
    pub fn cancel(&self) {
        self.0.cancel();
    }
    pub fn request(
        &mut self,
        db: &Store,
        scope: Scope,
        page: usize,
        insight: bool,
    ) -> Task<History> {
        self.0.run(db, move |db, cache| {
            db.read_snapshot(|db| {
                let version = db.data_version()?;
                if cache
                    .as_ref()
                    .is_none_or(|v| v.version != version || v.scope != scope)
                {
                    let summary = match cache.as_ref() {
                        Some(old) if old.version == version && old.scope.author == scope.author => {
                            old.summary.clone()
                        }
                        _ => Arc::new(db.history_summary(&scope.author)?),
                    };
                    let matched = db.build_history(&scope)?;
                    *cache = Some(Cache {
                        version,
                        summary,
                        scope,
                        matched,
                        insights: None,
                    });
                }
                let c = cache.as_mut().expect("history selection ready");
                let page = page.min(c.matched.saturating_sub(1) / PAGE);
                if insight && c.insights.is_none() {
                    c.insights = Some(Arc::new(db.history_insights()?));
                }
                let rows = if insight {
                    vec![]
                } else {
                    db.author_page(page)?
                };
                Ok(History {
                    summary: c.summary.clone(),
                    matched: c.matched,
                    page,
                    rows,
                    insights: c.insights.clone(),
                })
            })
        })
    }
}

#[cfg(test)]
mod tests;
