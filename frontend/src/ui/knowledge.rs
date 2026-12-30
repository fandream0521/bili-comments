use super::*;
use anyhow::{Context, Result, ensure};
use backend::materials::{self, Entry, Origin};
use backend::services::knowledge::search::{Match, Mode, Search};
use backend::{knowledge::*, reply};
use std::collections::HashSet;
mod bulk;
mod ebook;
mod history;
mod imports;
use imports::{checklist, selection_bar};
mod personas;
mod qa;
use backend::store::roles::Stamp;

use backend::services::{
    knowledge::{self as jobs, DraftContext, Event},
    tasks::Task,
};
#[derive(Default)]
struct Writer {
    origin: Option<Stamp>,
    path: Vec<Row>,
    complete: bool,
    refs: Vec<Hit>,
    body: String,
    notes: String,
    confirm: bool,
    endpoint: (String, String),
    stale: bool,
}
impl Writer {
    fn target(&self) -> Option<(&str, &str)> {
        self.path
            .last()
            .map(|r| (r.bv.as_str(), r.item.id.as_str()))
    }
    fn bv(&self) -> &str {
        self.target().map_or("", |v| v.0)
    }
    fn context(&self) -> DraftContext<'_> {
        DraftContext {
            path: &self.path,
            complete: self.complete,
            refs: &self.refs,
        }
    }
}
#[derive(Default)]
struct QuestSelection {
    catalog: Vec<Quest>,
    filter: String,
    page: usize,
    selected: HashSet<u64>,
    chosen_page: usize,
}
#[derive(Default)]
struct Lookup {
    query: String,
    scope: String,
    mode: Mode,
    worker: Search,
    pending: Option<Task<Vec<Match>>>,
    hits: Vec<Match>,
    show_repeats: bool,
    feedback: String,
    focus: Option<Hit>,
}
mod lookup;
#[derive(Default)]
struct ReviewView {
    current: Option<(Summary, Document)>,
    old: Option<(Document, jobs::history::Diff)>,
    history: Option<history::Versions>,
    expiry: String,
    review_page: usize,
    doc_filter: String,
}
#[derive(Default)]
pub(super) struct Workspace {
    review: ReviewView,
    lookup: Lookup,
    qa: qa::Chat,
    local: materials::LocalInput,
    quests: QuestSelection,
    bulk: bulk::Batch,
    personas: personas::Personas,
    books: ebook::Browser,
    owner: String,
    tab: u8,
    notice: String,
    job: Option<Task<Event>>,
    importing: Option<imports::Import>,
    generating: bool,
    docs: Vec<Summary>,
    writer: Writer,
}
impl Library {
    pub(super) fn knowledge_owner(&self) -> String {
        self.session
            .accounts
            .current()
            .map(|a| a.identity.uid.clone())
            .unwrap_or_else(|| "guest".into())
    }
    pub(super) fn knowledge_page(&mut self, ui: &mut Ui<'_>) {
        let owner = self.knowledge_owner();
        if let Err(e) = self.kb.show(ui, &mut self.db, &owner, &self.report) {
            self.kb.notice = format!("{e:#}");
            ui.request_repaint_after(Duration::ZERO);
        }
    }
}
fn panel(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    ui.column()
        .fill()
        .p(18)
        .gap(12)
        .bg(t.surface)
        .bordered()
        .rounded(12)
        .children(f);
}
fn source(ui: &mut Ui<'_>, id: Option<u64>) {
    if let Some(q) = id
        && ui.button("查看出处").small().outline().clicked()
        && let Err(e) = video_link::quest(q)
    {
        ui.toast(e.to_string()).danger();
    }
}
fn file_source(ui: &mut Ui<'_>, origin: Option<&Origin>, line: Option<usize>) {
    if let Some(o) = origin.filter(|o| o.online())
        && ui.button("原文出处").small().outline().clicked()
        && let Err(e) = video_link::ebook(o, line)
    {
        ui.toast(e.to_string()).danger();
    }
}
impl Workspace {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some() || self.reviewing() || self.lookup.pending.is_some() || self.qa.busy()
    }
    pub(super) fn tick(&mut self, ui: &mut Ui<'_>, db: &mut Store) {
        self.poll_review(ui, db);
        self.lookup.poll();
        if self.lookup.pending.is_some() {
            ui.request_repaint_after(Duration::from_millis(60));
        }
        if self.job.is_some() {
            if let Err(err) = self.poll(db) {
                if self.importing.is_some() {
                    self.stop_import(&format!("导入中断 · {err:#}"));
                } else {
                    self.cancel();
                    self.notice = format!("{err:#}");
                }
            }
            ui.request_repaint_after(Duration::from_millis(170));
        }
    }
    fn init(&mut self, db: &Store, owner: &str) -> Result<()> {
        if self.owner != owner {
            *self = Self {
                owner: owner.into(),
                docs: db.documents(owner)?,
                personas: personas::Personas::load(db, owner)?,
                quests: QuestSelection {
                    filter: "魔神任务 捕风的异乡人".into(),
                    ..Default::default()
                },
                ..Default::default()
            };
        }
        Ok(())
    }
    pub(super) fn attach(&mut self, db: &Store, owner: &str, bv: &str, id: &str) -> Result<()> {
        self.init(db, owner)?;
        let (path, complete) = reply::context(db, bv, id)?;
        let (body, refs, stale) = db.read_reply(owner, bv, id, &reply::version(&path))?;
        self.writer = Writer {
            origin: db.draft_role(owner, bv, id)?,
            path,
            complete,
            refs,
            body,
            stale,
            ..Default::default()
        };
        if self.generating {
            self.cancel();
        }
        self.tab = 0;
        self.notice.clear();
        self.suggestions(db);
        Ok(())
    }
    fn suggestions(&mut self, db: &Store) {
        self.reset_search();
        self.lookup.pending = Some(self.lookup.worker.context(
            db,
            &self.owner,
            &self.writer.path,
            &self.lookup.scope,
        ));
    }
    fn find(&mut self, db: &Store) {
        self.lookup.clear();
        if self.lookup.query.trim().is_empty() {
            return;
        }
        self.lookup.pending = Some(self.lookup.worker.query(
            db,
            &self.owner,
            self.writer.bv(),
            &self.lookup.scope,
            self.lookup.mode,
            &self.lookup.query,
        ));
    }
    fn reset_search(&mut self) {
        self.lookup.clear();
        self.lookup.query.clear();
    }
    pub(super) fn leave(&mut self) {
        self.stop_search();
        self.qa.leave();
    }
    pub(super) fn release_index(&mut self) {
        self.qa.leave();
        self.lookup.clear();
        self.lookup.worker = Default::default();
    }
    pub(super) fn stop_search(&mut self) {
        if self.lookup.pending.is_some() {
            self.lookup.clear();
        }
    }
    fn cancel(&mut self) {
        self.job = None;
        self.generating = false;
    }
    fn poll(&mut self, db: &mut Store) -> Result<()> {
        while let Some(event) = self.job.as_ref().and_then(Task::poll) {
            if let Ok(Event::Progress(n)) = event {
                self.progress(n);
                continue;
            }
            if let Ok(Event::Batch(batch)) = event {
                let receipt = batch.commit(db, &self.owner)?;
                self.commit_import(db, receipt)?;
                continue;
            }
            self.cancel();
            match event? {
                Event::Catalog(entries) => {
                    self.notice =
                        format!("GI-Ebook · {} 份资料，选择后才会读取正文", entries.len());
                    self.books.replace(entries);
                }
                Event::List(q) => {
                    self.quests.catalog = q;
                    self.quests.page = 0;
                    self.quests.selected.clear();
                    self.notice = format!(
                        "目录共 {} 个任务 · 先用章节或名称筛选",
                        self.quests.catalog.len()
                    );
                }
                Event::Draft(body, note, origin) => {
                    ensure!(
                        origin == self.personas.current().stamp(),
                        "角色已变更，已丢弃旧结果"
                    );
                    self.writer.context().verify(db, &self.owner, true)?;
                    self.writer.origin = Some(origin);
                    self.writer.body = body;
                    self.writer.notes = note;
                    self.notice = "已生成草稿，复制前请核对问题和引用".into();
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn after_stage(&mut self, db: &Store, message: String) -> Result<()> {
        self.bulk = Default::default();
        self.tab = 1;
        self.notice = message;
        self.docs = db.documents(&self.owner)?;
        self.review.doc_filter.clear();
        self.review.current = None;
        self.review.old = None;
        self.review.history = None;
        if let Some(d) = self.docs.first().cloned() {
            self.view(db, d)?;
        }
        Ok(())
    }
    fn view(&mut self, db: &Store, mut s: Summary) -> Result<()> {
        let doc = db.version(&self.owner, &s.key, s.head)?;
        self.review.old = if s.head > 1 {
            let previous = db.version(&self.owner, &s.key, s.head - 1)?;
            let diff = jobs::history::Diff::compare(&previous, &doc);
            Some((previous, diff))
        } else {
            None
        };
        if s.head != s.live {
            s.policy = Default::default();
        }
        self.review.history = None;
        self.review.expiry = days_left(s.policy.expires);
        self.review.review_page = 0;
        self.review.current = Some((s, doc));
        Ok(())
    }
    fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &mut Store,
        owner: &str,
        model: &Analysis,
    ) -> Result<()> {
        self.init(db, owner)?;
        if self.reviewing() {
            ui.column()
                .fill()
                .p(18)
                .children(|ui| self.bulk.progress(ui));
            return Ok(());
        }
        if self.writer.confirm
            && (self.writer.endpoint.0 != model.url || self.writer.endpoint.1 != model.model)
        {
            self.writer.confirm = false;
            self.notice = "模型地址或名称变更，请重新确认".into();
        }
        let mut result = Ok(());
        let t = ui.theme();
        ui.column().fill().p(18).gap(12).children(|ui| {
            ui.row().w_fill().items_center().gap(15).children(|ui| {
                if ui.window_size().0 >= 1100. {
                    ui.heading("知识库");
                }
                if ui
                    .tabs(
                        &mut self.tab,
                        &[
                            (0, "查证与草稿"),
                            (6, "智能问答"),
                            (5, "回复角色"),
                            (1, "资料管理"),
                            (2, "原神剧情"),
                            (4, "原神资料"),
                            (3, "文本与数据"),
                        ],
                    )
                    .line()
                    .changed()
                {
                    self.review.history = None;
                    self.qa.leave();
                    if self.tab == 6 {
                        self.stop_search();
                        self.lookup.worker = Default::default();
                    }
                    if self.job.is_none() {
                        self.notice.clear();
                    }
                }
                ui.spacer();
                if self.job.is_some() {
                    ui.spinner();
                    if ui.button("停止").small().outline().clicked() {
                        if self.importing.is_some() {
                            self.stop_import("已停止");
                        } else {
                            self.cancel();
                            self.notice = "已停止接收结果".into();
                        }
                    }
                }
                ui.text(if owner == "guest" {
                    "游客 · 本机".into()
                } else {
                    format!("UID {owner}")
                })
                .muted()
                .text_sm();
            });
            if !self.notice.is_empty() {
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    ui.text(&self.notice).w_fill().text_color(t.accent);
                    if ui
                        .button("关闭提示")
                        .icon(Icon::Close)
                        .icon_only()
                        .small()
                        .ghost()
                        .clicked()
                    {
                        self.notice.clear();
                    }
                });
            }
            ui.key(self.tab, |ui| {
                result = match self.tab {
                    6 => {
                        self.qa.show(ui, db, owner, model, &self.docs);
                        Ok(())
                    }
                    1 => self.manage(ui, db),
                    2 => {
                        self.import(ui);
                        Ok(())
                    }
                    3 => self.editor(ui, db),
                    5 => self.role_page(ui, db),
                    4 => {
                        self.ebook_page(ui);
                        Ok(())
                    }
                    _ => self.search(ui, db, model),
                };
            });
        });
        if self.tab != 0 {
            self.stop_search();
        }
        result
    }
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn days_left(expiry: i64) -> String {
    if expiry == 0 {
        String::new()
    } else {
        (((expiry - now()).max(0) + 86399) / 86400).to_string()
    }
}

mod draft;
mod editor;
mod quests;
mod review;
#[cfg(test)]
mod tests;
