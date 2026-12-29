use backend::services::storage::Storage;
use backend::{
    accounts::Accounts,
    ai,
    capture::{self, Job, Update},
    login::Login,
    store::{self, Row, Store, Video},
};
mod analysis;
mod audit;
mod collection;
mod comments;
mod detail;
mod discover;
mod feed;
mod filters;
mod images;
mod knowledge;
mod layout;
mod lifecycle;
mod maintenance;
mod navigation;
mod replies;
mod schedule;
mod sync;
mod tasks;
use navigation::{Link, Position, Screen, Visit};
mod sentiment;
mod settings;
mod stats;
mod users;
mod video_link;
use cpui::{App, Color, IconName as Icon, Ui};
pub use layout::theme;
use std::{path::PathBuf, sync::mpsc::TryRecvError, time::Duration};
use video_link::video_link;

#[derive(Default, Clone)]
struct Filters {
    source: String,
    range: Option<(cpui::Date, cpui::Date)>,
    days: u16,
    thread: bool,
    bv: String,
    uid: String,
    query: String,
}
#[derive(Default)]
struct Analysis {
    remote: bool,
    work: analysis::Workspace,
    template: usize,
    open: bool,
    url: String,
    model: String,
    key: String,
    deepseek: bool,
    probe: Option<backend::services::tasks::Task<String>>,
    connection: String,
    task: Option<backend::services::tasks::Task<String>>,
}
impl Analysis {
    fn endpoint(&self) -> backend::services::analysis::Model<'_> {
        backend::services::analysis::Model {
            url: &self.url,
            name: &self.model,
            key: &self.key,
            deepseek: self.deepseek,
        }
    }
}
#[derive(Default)]
struct CommentsView {
    comment_position: Position,
    participants: usize,
    feed: backend::threads::Feed,
    show_detail: bool,
    input: String,
    filters: Filters,
    rows: Vec<Row>,
    selected: Option<usize>,
    parent: Option<Row>,
    counts: (i64, i64),
    export: Option<String>,
    exporting: Option<backend::services::comments::Export>,
    pager: backend::services::comments::Pager,
    pending: Option<backend::services::tasks::Task<backend::services::comments::Window>>,
    started: Option<std::time::Instant>,
    focus: Option<backend::threads::Key>,
    total: usize,
    discussions: usize,
    sample: Vec<Row>,
    popular: bool,
    query_failed: bool,
}
#[derive(Default)]
struct VideoCatalog {
    sources: Vec<(String, String)>,
    video_position: Position,
    video_search: String,
    video_sort: u8,
    video_info: std::collections::HashMap<String, store::tasks::VideoInfo>,
    videos: Vec<Video>,
    options: Vec<(String, String)>,
    pending_videos: std::collections::HashSet<String>,
}
#[derive(Default)]
struct Navigation {
    screen: Screen,
    trail: Vec<Visit>,
    link: Option<Link>,
    tab: u8,
}
struct Session {
    accounts: Accounts,
    login: Option<Login>,
    confirm_remove: Option<i64>,
    account_notice: String,
    recent: settings::Recent,
    editor: Option<replies::Composer>,
}
struct Refresh {
    last_redraw: std::time::Instant,
    refresh_due: bool,
    refresh_ms: u128,
}
pub struct Library {
    redraw: Refresh,
    session: Session,
    nav: Navigation,
    catalog: VideoCatalog,
    comments_view: CommentsView,
    replies: replies::Center,
    trends: sentiment::Panel,
    kb: knowledge::Workspace,
    collection: collection::Collection,
    scheduler: schedule::Scheduler,
    ledger: audit::Ledger,
    data: maintenance::Data,
    images: images::Images,
    icon: cpui::Bitmap,
    discover: discover::Discover,
    users: users::Directory,
    stats: stats::Dashboard,
    batch: backend::batch::Batch,
    compact: bool,
    tasks: tasks::Tasks,
    db: Store,
    storage: Storage,

    status: String,
    error: String,
    report: Analysis,
}

impl Library {
    pub fn new(db: Store, storage: Storage, icon: cpui::Bitmap) -> anyhow::Result<Self> {
        let videos = db.videos()?;
        let bv = videos.first().map(|v| v.bv.clone()).unwrap_or_default();
        let mut this = Self {
            comments_view: CommentsView {
                input: bv.clone(),
                filters: Filters {
                    bv,
                    ..Default::default()
                },
                ..Default::default()
            },
            catalog: VideoCatalog {
                videos,
                ..Default::default()
            },
            nav: Navigation::default(),
            session: Session {
                accounts: Accounts::open(storage.profiles())?,
                login: None,
                confirm_remove: None,
                account_notice: String::new(),
                recent: Default::default(),
                editor: None,
            },
            redraw: Refresh {
                last_redraw: std::time::Instant::now(),
                refresh_due: false,
                refresh_ms: 0,
            },
            trends: Default::default(),
            kb: Default::default(),
            replies: Default::default(),
            collection: collection::Collection::new(&db)?,
            scheduler: Default::default(),
            ledger: Default::default(),
            data: Default::default(),
            images: images::Images::new(storage.images()),
            icon,
            discover: Default::default(),
            users: Default::default(),
            stats: Default::default(),
            batch: Default::default(),
            compact: false,
            tasks: Default::default(),
            db,
            storage,

            status: String::new(),
            error: String::new(),
            report: Analysis::default(),
        };
        this.load_schedule()?;
        this.load_videos()?;
        this.refresh()?;
        Ok(this)
    }
}

impl App for Library {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        if self.compacting(ui) {
            return;
        }
        if self.manual_reply_window(ui) {
            return;
        }
        self.tick(ui);
        let width = ui.window_size().0;
        let side = (width * 0.30).clamp(300., 400.);
        let panel = self.comments_view.show_detail || self.report.open;
        self.compact = width < if panel { 1360. } else { 1040. };
        ui.column().fill().bg(theme.background).children(|ui| {
            self.navigation(ui);
            self.collection_banner(ui);
            if !self.error.is_empty() {
                ui.row()
                    .w_fill()
                    .px(18)
                    .py(5)
                    .items_center()
                    .gap(7)
                    .children(|ui| {
                        ui.text(&self.error).text_color(theme.danger).w_fill();
                        if ui.button("关闭提示").ghost().small().clicked() {
                            self.error.clear();
                        }
                    });
            }
            if self.ledger.detail.is_some() {
                if let Err(e) = self.versions(ui) {
                    self.error = e.to_string();
                    self.ledger.detail = None;
                }
                return;
            }
            match self.nav.screen {
                Screen::Tasks => ui.key("tasks", |ui| self.task_page(ui)),
                Screen::Replies => ui.key("replies", |ui| self.reply_center(ui)),
                Screen::Knowledge => ui.key("knowledge", |ui| self.knowledge_page(ui)),
                Screen::Settings => ui.key("settings", |ui| self.settings_page(ui)),
                Screen::Search => ui.key("discover", |ui| self.discover_page(ui)),
                Screen::Users => ui.key("users", |ui| {
                    self.users.show(
                        ui,
                        &self.db,
                        &mut self.images,
                        &self.catalog.videos,
                        &self.storage,
                        &mut self.nav.link,
                    )
                }),
                Screen::Stats => ui.key("stats", |ui| self.stats_page(ui)),
                Screen::Comments => self.comments_page(ui, side),
            }
        });
        if let Some(link) = self.nav.link.take() {
            if let Err(e) = self.follow(link) {
                self.error = e.to_string();
            }
            ui.request_repaint_after(Duration::ZERO);
        }
        self.images.finish(ui);
        if self.comments_view.pending.is_some() {
            ui.request_repaint_after(Duration::from_millis(30));
        }
        if self.maintenance_busy() || self.discover.pending.is_some() {
            ui.request_repaint_after(Duration::from_millis(200));
        }
    }
}
