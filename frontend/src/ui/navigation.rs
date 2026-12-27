use super::*;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Screen {
    #[default]
    Comments,
    Users,
    Stats,
    Search,
    Tasks,
    Knowledge,
    Replies,
    Settings,
}
use Screen::*;
pub(super) enum Link {
    Rules,
    Sentiment(i64, backend::sentiment::Filter),
    Draft(String, String),
    People(String, u16, u8),
    Profile(String),
    Tasks,
    Author(String, String, u16),
    Comments(String, u16),
    Thread(String, String),
    Evidence(String, String, String),
    Period(String, cpui::Date, cpui::Date),
    Stats(String, u16),
    TaskSettings,
    VideoStats(String),
}
#[derive(Clone, Default)]
pub(super) struct Position {
    offset: f32,
    restore: bool,
}
impl Position {
    pub fn resume(&mut self) {
        self.restore = true;
    }
    pub fn track(&mut self, ui: &mut Ui<'_>, area: &cpui::Response) {
        if std::mem::take(&mut self.restore) {
            ui.set_scroll_offset(area, self.offset);
        } else {
            self.offset = ui.scroll_offset(area);
        }
    }
}
pub(super) struct Visit {
    screen: Screen,
    ledger: Option<(String, String, i64)>,
    ledger_page: usize,
    filters: Filters,
    input: String,
    order: u8,
    page: usize,
    folds: backend::threads::Folds,
    expanded: std::collections::HashSet<backend::threads::Key>,
    offset: Position,
    detail: bool,
    report: bool,
    selected: Option<(String, String)>,
    users: users::View,
    stats: stats::View,
    trends: sentiment::View,
    tab: u8,
}
impl Library {
    fn remember(&mut self) {
        if self.nav.trail.len() >= 24 {
            self.nav.trail.remove(0);
        }
        self.nav.trail.push(Visit {
            screen: self.nav.screen,
            ledger: self.ledger.detail.clone(),
            ledger_page: self.ledger.page,
            filters: self.comments_view.filters.clone(),
            input: self.comments_view.input.clone(),
            order: self.comments_view.feed.order,
            page: self.comments_view.feed.page,
            folds: self.comments_view.feed.folds.clone(),
            expanded: self.comments_view.feed.full_text.clone(),
            offset: self.comments_view.comment_position.clone(),
            detail: self.comments_view.show_detail,
            report: self.report.open,
            selected: self
                .comments_view
                .selected
                .and_then(|i| self.comments_view.rows.get(i))
                .map(|r| (r.bv.clone(), r.item.id.clone())),
            users: self.users.view(),
            stats: self.stats.view(),
            trends: self.trends.view(),
            tab: self.nav.tab,
        });
    }
    fn switch_screen(&mut self, screen: Screen) {
        if self.nav.screen == Search && screen != Search {
            self.discover.leave();
        }
        if screen == Search && self.nav.screen != Search {
            self.discover.enter(false);
        }
        if screen == Users {
            self.users.resume();
        }
        if screen == Stats {
            self.stats.position.resume();
        }
        if screen == Tasks {
            self.tasks.dirty = true;
        }
        if screen == Replies || screen == Settings {
            self.replies.dirty = true;
        }
        if screen == Comments {
            self.comments_view.comment_position.resume();
            self.catalog.video_position.resume();
        }
        self.ledger.detail = None;
        self.nav.screen = screen;
        self.session.confirm_remove = None;
        self.data.reset();
    }
    fn back(&mut self) -> anyhow::Result<()> {
        let Some(v) = self.nav.trail.pop() else {
            return Ok(());
        };
        self.comments_view.filters = v.filters;
        self.comments_view.input = v.input;
        self.nav.tab = v.tab;
        self.comments_view.feed.reset();
        self.comments_view.feed.folds = v.folds;
        self.comments_view.feed.full_text = v.expanded;
        self.comments_view.feed.order = v.order;
        self.comments_view.feed.page = v.page;
        self.comments_view.comment_position = v.offset;
        self.comments_view.show_detail = v.detail;
        self.report.open = v.report;
        self.refresh()?;
        self.comments_view.selected = v.selected.and_then(|(bv, id)| {
            self.comments_view
                .rows
                .iter()
                .position(|r| r.bv == bv && r.item.id == id)
        });
        self.update_parent()?;
        self.stats.restore(v.stats);
        self.trends.restore(v.trends);
        self.users.restore(v.users, &self.db)?;
        self.switch_screen(v.screen);
        self.ledger.detail = v.ledger;
        self.ledger.page = v.ledger_page;
        Ok(())
    }
    pub(super) fn follow(&mut self, link: Link) -> anyhow::Result<()> {
        self.remember();
        match link {
            Link::Rules => {
                self.replies.tab = 3;
                self.switch_screen(Replies);
            }
            Link::Sentiment(id, filter) => {
                self.trends.open(id, filter);
                self.switch_screen(Stats);
            }
            Link::Draft(bv, id) => {
                let owner = self.knowledge_owner();
                self.kb.attach(&self.db, &owner, &bv, &id)?;
                self.switch_screen(Knowledge);
            }
            Link::Profile(uid) => self.users.open_profile(&self.db, &uid)?,
            Link::Tasks => self.switch_screen(Tasks),
            Link::People(bv, days, kind) => {
                self.users.scope(bv, days, kind);
                self.switch_screen(Users);
            }
            Link::Author(uid, bv, days) => {
                self.users.author(&self.db, &uid, bv, days)?;
                self.switch_screen(Users);
            }
            Link::Stats(bv, days) => {
                self.stats.select_video(bv, days, 0);
                self.switch_screen(Stats);
            }
            Link::VideoStats(bv) => {
                self.stats.select_video(bv, self.stats.days, 2);
            }
            Link::TaskSettings => {
                self.nav.tab = 2;
                self.switch_screen(Settings);
            }
            link => {
                let mut range = None;
                let mut focus = None;
                let (bv, days, id) = match link {
                    Link::Period(bv, a, b) => {
                        range = Some((a, b));
                        (bv, 0, String::new())
                    }
                    Link::Evidence(bv, item, root) => {
                        focus = Some(item.clone());
                        (bv, 0, if root.is_empty() { item } else { root })
                    }
                    Link::Thread(bv, id) => (bv, 0, id),
                    Link::Comments(bv, days) => (bv, days, String::new()),
                    _ => unreachable!(),
                };
                self.comments_view.input = bv.clone();
                self.comments_view.filters = Filters {
                    bv,
                    days,
                    range,
                    query: id.clone(),
                    thread: !id.is_empty(),
                    ..Default::default()
                };
                self.comments_view.show_detail = false;
                self.report.open = false;
                self.status.clear();
                self.apply();
                if !id.is_empty() {
                    self.comments_view.feed.folds.all(true);
                    if let Some(id) = focus {
                        self.comments_view.selected =
                            self.comments_view.rows.iter().position(|r| r.item.id == id);
                        self.update_parent()?;
                        self.comments_view.show_detail = self.comments_view.selected.is_some();
                    }
                }
                self.switch_screen(Comments);
            }
        }
        Ok(())
    }
    pub(super) fn navigation(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let narrow = ui.window_size().0 < 1230.
            || (ui.window_size().0 < 1320.
                && (self.collection.blocked.is_some()
                    || self.batch.running()
                    || !self.collection.queued.is_empty()));
        let queued = self.collection.queued.len();
        let tasks = if self.collection.blocked.is_some() {
            "采集任务 · 暂停".into()
        } else if self.batch.running() {
            format!(
                "采集任务 · {}/{}",
                self.batch.index + 1,
                self.batch.items.len()
            )
        } else if queued > 0 {
            format!("采集任务 · {queued}")
        } else {
            "采集任务".into()
        };
        let mut next = None;
        ui.row()
            .w_fill()
            .items_center()
            .px(if narrow { 10 } else { 18 })
            .py(10)
            .gap(if narrow { 4 } else { 9 })
            .bg(t.surface)
            .children(|ui| {
                ui.image(&self.icon).size(32, 32);
                if !narrow {
                    ui.text("B 站评论库").font_bold().text_size(17);
                }
                if ui
                    .button("返回")
                    .aria_label("返回上一页")
                    .tooltip("返回上一页")
                    .icon(Icon::ArrowLeft)
                    .icon_only()
                    .ghost()
                    .disabled(self.nav.trail.is_empty() && self.ledger.detail.is_none())
                    .clicked()
                    && self.ledger.detail.take().is_none()
                    && let Err(e) = self.back()
                {
                    self.error = e.to_string();
                }
                for (id, label, icon) in [
                    (Comments, "评论库", Icon::MessageCircle),
                    (Users, "用户列表", Icon::Users),
                    (Stats, "统计分析", Icon::Table),
                    (Knowledge, "知识库", Icon::Layers),
                    (Replies, "回复中心", Icon::Mail),
                    (Search, "搜索视频", Icon::Search),
                    (Tasks, &tasks, Icon::Clock),
                ] {
                    let b = ui.button(label).aria_label(label);
                    let b = if narrow { b } else { b.icon(icon) };
                    if (if self.nav.screen == id {
                        b.primary()
                    } else {
                        b.ghost()
                    })
                    .clicked()
                    {
                        next = Some(id);
                    }
                }
                ui.spacer();
                self.theme_button(ui);
                let name = self
                    .session
                    .accounts
                    .current()
                    .map(|a| {
                        a.identity
                            .name
                            .chars()
                            .take(if ui.window_size().0 < 980. { 3 } else { 6 })
                            .collect::<String>()
                    })
                    .unwrap_or_else(|| "游客".into());
                if ui
                    .button(format!("{name} · 设置"))
                    .aria_label("设置")
                    .icon(Icon::Settings)
                    .ghost()
                    .clicked()
                {
                    next = Some(Settings);
                }
            });
        ui.separator();
        if let Some(id) = next {
            if self.nav.screen == id && self.ledger.detail.is_some() {
                self.ledger.detail = None;
            } else if self.nav.screen != id {
                self.remember();
                self.switch_screen(id);
            } else if id == Users && self.users.in_profile() {
                self.remember();
                self.users.close_profile();
            }
        }
    }
}
