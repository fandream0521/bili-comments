//! Knowledge acquisition and draft validation. An import is bound to its starting account.
use super::{analysis::Model, tasks::Task};
use crate::{
    ai,
    domain::Row,
    knowledge::{Document, Hit, Quest, Source},
    materials::{self, Entry},
    reply,
    store::{
        Store,
        roles::{Role, Stamp},
    },
};
use anyhow::{Context, Result, ensure};
use std::sync::mpsc;

pub enum Event {
    Catalog(Vec<Entry>),
    List(Vec<Quest>),
    Progress(usize),
    Batch(PendingBatch),
    Draft(String, String, Stamp),
}

pub fn ebook_catalog() -> Task<Event> {
    Task::run(|| Ok(Event::Catalog(materials::list()?)))
}
pub fn quest_catalog() -> Task<Event> {
    Task::run(|| Ok(Event::List(Source::new().list()?)))
}

pub struct PendingBatch {
    owner: String,
    docs: Vec<Document>,
    ack: Option<mpsc::Sender<()>>,
}
pub struct Receipt {
    pub changed: usize,
    pub docs: Vec<Document>,
    pub finished: bool,
}
impl PendingBatch {
    pub fn commit(self, db: &mut Store, owner: &str) -> Result<Receipt> {
        ensure!(owner == self.owner, "导入账号已变更");
        let changed = db.stage_docs(owner, &self.docs)?;
        let finished = self.ack.is_none();
        // Dropping a rejected batch disconnects the worker before the next download.
        if let Some(ack) = self.ack {
            let _ = ack.send(());
        }
        Ok(Receipt {
            changed,
            docs: self.docs,
            finished,
        })
    }
}

pub fn import<T: Send + 'static>(
    owner: String,
    load: Vec<T>,
    mut fetch: impl FnMut(Vec<T>, &dyn Fn(usize) -> bool) -> Result<Vec<Document>> + Send + 'static,
) -> Task<Event> {
    Task::stream(move |tx| {
        ensure!(!owner.is_empty() && !load.is_empty(), "请选择账号和资料");
        let mut items = load.into_iter();
        loop {
            let batch: Vec<_> = items.by_ref().take(materials::BATCH).collect();
            let n = batch.len();
            let docs = fetch(batch, &|i| tx.send(Ok(Event::Progress(i))).is_ok())?;
            ensure!(docs.len() == n, "读取数量不完整");
            if items.len() == 0 {
                return Ok(Event::Batch(PendingBatch {
                    owner,
                    docs,
                    ack: None,
                }));
            }
            // Wait for the SQLite commit before requesting the next batch.
            let (ack, wait) = mpsc::channel();
            tx.send(Ok(Event::Batch(PendingBatch {
                owner: owner.clone(),
                docs,
                ack: Some(ack),
            })))
            .map_err(|_| anyhow::anyhow!("已停止"))?;
            wait.recv().context("导入已停止")?;
        }
    })
}

pub struct DraftContext<'a> {
    pub path: &'a [Row],
    pub complete: bool,
    pub refs: &'a [Hit],
}
impl DraftContext<'_> {
    pub fn verify(&self, db: &Store, owner: &str, model: bool) -> Result<()> {
        let last = self.path.last().context("先从评论详情打开草稿")?;
        let (bv, id) = (last.bv.as_str(), last.item.id.as_str());
        let (rows, complete) = reply::context(db, bv, id)?;
        ensure!(
            reply::version(&rows) == reply::version(self.path) && complete == self.complete,
            "上文已变动，请重新打开评论"
        );
        if model {
            ensure!(complete && !self.refs.is_empty(), "请补全上文并选择资料");
        }
        for h in self.refs {
            ensure!(
                db.resolve(owner, bv, h, h.line.id, model)?.as_ref() == Some(h),
                "引用不可用。请检查版本、有效期、视频范围、公开引用和模型处理授权"
            );
        }
        Ok(())
    }

    pub fn generate(
        &self,
        db: &Store,
        owner: &str,
        role: &Role,
        model: Model<'_>,
    ) -> Result<Task<Event>> {
        self.verify(db, owner, true)?;
        let (available, active) = db.roles(owner)?;
        ensure!(
            active == role.id && available.contains(role),
            "角色已变更，请重新选择"
        );
        let origin = role.stamp();
        let input = reply::payload(self.path, self.refs, &role.style);
        let n = self.refs.len();
        let (url, name, key) = (
            model.url.to_owned(),
            model.name.to_owned(),
            model.key.to_owned(),
        );
        Ok(Task::run(move || {
            let result = ai::chat(url, name, key, reply::PROMPT, input)?;
            let (body, note) = reply::validate(&result, n)?;
            Ok(Event::Draft(body, note, origin))
        }))
    }
}

#[test]
fn stale_import_cannot_cross_accounts() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let (ack, rx) = mpsc::channel();
    let batch = PendingBatch {
        owner: "first".into(),
        docs: vec![Document::note("sample", "", "sample")],
        ack: Some(ack),
    };
    assert!(batch.commit(&mut db, "second").is_err());
    assert!(rx.recv().is_err());
    assert!(db.documents("first")?.is_empty() && db.documents("second")?.is_empty());
    Ok(())
}

pub fn ebook_import(owner: String, items: Vec<Entry>) -> Task<Event> {
    let large = items.len() > materials::BATCH;
    import(owner, items, move |batch, progress| {
        materials::fetch(batch, large, progress)
    })
}
pub fn quest_import(owner: String, items: Vec<Quest>) -> Task<Event> {
    let source = Source::new();
    import(owner, items, move |batch, progress| {
        source.fetch(batch, progress)
    })
}
