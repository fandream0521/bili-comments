use super::*;
use backend::store::User;
use cpui::CursorIcon;

use backend::services::{
    tasks::Task,
    users::{PAGE, UserPage},
};

use backend::services::users::{self, Field, Field::*};
const METRICS: [(Field, &str); 6] = [
    (Total, "评论数"),
    (Videos, "视频数"),
    (Roots, "主评论"),
    (Replies, "楼中楼"),
    (Likes, "获赞"),
    (Last, "最近发言"),
];

#[derive(Default, Clone)]
struct Limits {
    values: [String; 6],
}
impl Limits {
    fn bounds(&self) -> Option<[(i64, i64); 3]> {
        let mut result = [(0, i64::MAX); 3];
        for (pair, fields) in result.iter_mut().zip(self.values.chunks_exact(2)) {
            if !fields[0].trim().is_empty() {
                pair.0 = fields[0].trim().parse().ok()?;
            }
            if !fields[1].trim().is_empty() {
                pair.1 = fields[1].trim().parse().ok()?;
            }
            if pair.0 < 0 || pair.0 > pair.1 {
                return None;
            }
        }
        Some(result)
    }
}
pub(super) struct View {
    bv: String,
    days: u16,
    kind: u8,
    search: String,
    limits: Limits,
    advanced: bool,
    field: Field,
    ascending: bool,
    page: usize,
    position: Position,
    profile: Option<ProfileView>,
}
#[derive(Default)]
pub(super) struct Directory {
    bv: String,
    days: u16,
    kind: u8,
    limits: Limits,
    advanced: bool,
    position: Position,
    pub dirty: bool,
    result: UserPage,
    jump: String,
    pager: users::Pager,
    pending: Option<Task<UserPage>>,
    search: String,
    multi: bool,
    field: Field,
    ascending: bool,
    page: usize,
    profile: Option<Profile>,
    error: String,
}

impl Directory {
    pub fn view(&self) -> View {
        View {
            bv: self.bv.clone(),
            days: self.days,
            kind: self.kind,
            search: self.search.clone(),
            limits: self.limits.clone(),
            advanced: self.advanced,
            field: self.field,
            ascending: self.ascending,
            page: self.page,
            position: self.position.clone(),
            profile: self.profile.as_ref().map(|p| p.view.clone()),
        }
    }
    pub fn resume(&mut self) {
        self.position.resume();
        if let Some(p) = &mut self.profile {
            p.view.position.resume();
        }
    }
    pub fn in_profile(&self) -> bool {
        self.profile.is_some()
    }
    pub fn close_profile(&mut self) {
        self.profile = None;
        self.dirty = true;
        self.position.resume();
    }
    pub fn restore(&mut self, v: View) {
        self.suspend();
        self.error.clear();
        self.jump.clear();
        self.profile = v.profile.map(Profile::new);
        self.bv = v.bv;
        self.days = v.days;
        self.kind = v.kind;
        self.multi = v.kind == 1;
        self.search = v.search;
        self.limits = v.limits;
        self.advanced = v.advanced;
        self.field = v.field;
        self.ascending = v.ascending;
        self.page = v.page;
        self.position = v.position;
        self.dirty = true;
    }
    pub fn scope(&mut self, bv: String, days: u16, kind: u8) {
        *self = Self {
            bv,
            days,
            kind,
            multi: kind == 1,
            dirty: true,
            field: if kind == 4 { Likes } else { Total },
            ..Default::default()
        };
        if kind == 4 {
            self.kind = 0;
        }
    }
    pub fn author(&mut self, uid: &str, bv: String, days: u16) {
        self.scope(bv, days, 0);
        self.open_profile(uid);
    }
    pub fn suspend(&mut self) {
        if let Some(p) = &mut self.profile {
            self.dirty |= p.pending.is_some();
            p.suspend();
        }
        if self.pending.take().is_some() {
            self.pager.cancel();
            self.dirty = true;
        }
    }
    fn reload(&mut self, db: &Store) -> anyhow::Result<()> {
        self.error.clear();
        self.dirty = false;
        if let Some(p) = &mut self.profile {
            p.request(db);
            return Ok(());
        }
        let (from, to) = stats::period(self.days);
        self.pending = Some(self.pager.request(
            db,
            users::FilterPage {
                bv: self.bv.clone(),
                from,
                to,
                term: self.search.clone(),
                multi: self.multi,
                kind: self.kind,
                limits: self.limits.bounds(),
                field: self.field,
                ascending: self.ascending,
                page: self.page,
            },
        ));
        self.poll()
    }
    fn poll(&mut self) -> anyhow::Result<()> {
        if let Some(r) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            self.result = r?;
            self.page = self.result.page;
        }
        Ok(())
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        images: &mut images::Images,
        videos: &[Video],
        storage: &Storage,
        link: &mut Option<Link>,
    ) {
        if let Err(e) = if self.dirty {
            self.reload(db)
        } else {
            self.poll()
        } {
            self.error = e.to_string();
        }
        if self.pending.is_some() {
            ui.request_repaint_after(Duration::from_millis(35));
        }
        if let Some(p) = &mut self.profile {
            p.poll();
        }
        let t = ui.theme();
        let mut back = false;
        if self.profile.is_none() {
            let options = stats::options(videos);
            ui.row()
                .w_fill()
                .px(20)
                .py(12)
                .items_center()
                .gap(12)
                .children(|ui| {
                    ui.heading("用户列表");
                    ui.text(format!(
                        "已筛选 {} / {} 人",
                        self.result.matched, self.result.total
                    ))
                    .font_semibold()
                    .text_color(t.accent);
                    ui.spacer();
                    let width = (ui.window_size().0 * 0.31).min(430.);
                    let video = ui
                        .select(&mut self.bv, &options)
                        .aria_label("用户视频范围")
                        .w(width)
                        .changed();
                    let time = ui
                        .select(&mut self.days, &stats::TIMES)
                        .aria_label("用户时间范围")
                        .w(120)
                        .changed();
                    if video || time {
                        self.dirty = true;
                        self.page = 0;
                        self.position = Default::default();
                    }
                });
        } else {
            ui.row()
                .w_fill()
                .items_center()
                .px(22)
                .py(13)
                .gap(16)
                .bg(t.surface)
                .children(|ui| {
                    back = ui
                        .button("返回用户列表")
                        .icon(Icon::ArrowLeft)
                        .outline()
                        .clicked();
                    if let Some(h) = self.profile.as_ref().and_then(|p| p.history.as_ref()) {
                        let u = &h.summary.user;
                        feed::avatar(ui, &u.uid, &u.name, 44);
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.text(&u.name)
                                .font_bold()
                                .text_size(18)
                                .w_fill()
                                .truncate()
                                .tooltip(&u.name);
                            ui.text(format!("UID  {}", u.uid))
                                .muted()
                                .text_sm()
                                .selectable();
                        });
                        ui.column().gap(5).children(|ui| {
                            ui.text(format!(
                                "{} 个视频   ·   共 {} 条   ·   其中回复 {} 条   ·   {} 获赞",
                                h.summary.videos.len(),
                                u.total,
                                u.replies(),
                                u.likes
                            ))
                            .font_semibold();
                            let period = if self.days == 0 {
                                "全部时间".into()
                            } else {
                                format!("近 {} 天", self.days)
                            };
                            ui.text(format!(
                                "{period}   ·   范围内首次 {}   ·   最近 {}",
                                stamp(&u.first),
                                stamp(&u.last)
                            ))
                            .muted()
                            .text_sm();
                        });
                    }
                });
            ui.separator();
        }
        if back {
            self.close_profile();
            return;
        }
        if !self.error.is_empty() {
            ui.row().w_fill().p(14).gap(10).children(|ui| {
                ui.text(&self.error).text_color(t.danger).w_fill();
                if ui.button("重试").outline().clicked() {
                    self.dirty = true;
                }
            });
            return;
        }
        if let Some(profile) = &mut self.profile {
            ui.key(profile.view.uid.clone(), |ui| {
                profile.show(ui, db, images, storage, link)
            });
        } else {
            ui.column().fill().px(18).pb(14).children(|ui| {
                ui.column()
                    .fill()
                    .px(16)
                    .py(12)
                    .bg(t.surface)
                    .bordered()
                    .rounded(12)
                    .children(|ui| self.table(ui, link));
            });
        }
    }

    fn header(&mut self, ui: &mut Ui<'_>, field: Field, name: &str) {
        let active = self.field == field;
        let label = if active {
            format!("{name} {}", if self.ascending { "↑" } else { "↓" })
        } else {
            name.to_owned()
        };
        let button = ui.button(label).small().tooltip(format!("按{name}排序"));
        if (if active {
            button.primary()
        } else {
            button.ghost()
        })
        .clicked()
        {
            self.ascending = if active {
                !self.ascending
            } else {
                matches!(field, Name | Uid)
            };
            self.field = field;
            self.page = 0;
            self.dirty = true;
        }
    }

    fn table(&mut self, ui: &mut Ui<'_>, link: &mut Option<Link>) {
        let t = ui.theme();
        let width = (ui.window_size().0 * 0.095).clamp(86., 142.);
        let cross = self.result.cross;
        let once = self.result.once;
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .pb(10)
            .children(|ui| {
                for (i, label, n) in [
                    (0, "全部用户", self.result.total),
                    (1, "跨视频", cross),
                    (2, "多次发言", self.result.total - once),
                    (3, "仅发言一次", once),
                ] {
                    let b = ui.button(format!("{label}  {n}")).tooltip(
                        "跨视频和视频数按所选时段的整个本地库计算，其余指标按当前视频范围计算",
                    );
                    if (if self.kind == i {
                        b.primary()
                    } else {
                        b.ghost()
                    })
                    .clicked()
                    {
                        self.kind = i;
                        self.multi = i == 1;
                        self.page = 0;
                        self.dirty = true;
                    }
                }
                ui.spacer();
                ui.text("仅统计本地收录").muted().text_sm();
            });
        ui.row()
            .w_fill()
            .items_center()
            .gap(10)
            .pb(10)
            .children(|ui| {
                let typed = ui
                    .text_input(&mut self.search)
                    .icon(Icon::Search)
                    .w_fill()
                    .placeholder("搜索昵称或 UID")
                    .aria_label("搜索昵称或 UID")
                    .changed();
                let active = self.limits.values.iter().any(|s| !s.is_empty());
                if ui
                    .button(if active {
                        "数值筛选 · 已启用"
                    } else {
                        "数值筛选"
                    })
                    .outline()
                    .small()
                    .clicked()
                {
                    self.advanced = !self.advanced;
                }
                let reset = ui.button("重置").ghost().small().clicked();
                if reset {
                    self.scope(String::new(), 0, 0);
                }
                if typed {
                    self.page = 0;
                    self.dirty = true;
                }
                ui.text("视频数按同期全库计算").muted().text_sm();
            });
        if self.advanced {
            ui.row()
                .w_fill()
                .items_center()
                .gap(10)
                .pb(10)
                .children(|ui| {
                    let mut changed = false;
                    for (i, label) in ["评论数", "视频数", "获赞"].iter().enumerate() {
                        ui.text(*label).muted();
                        changed |= ui
                            .text_input(&mut self.limits.values[2 * i])
                            .w(81)
                            .placeholder("最少")
                            .aria_label(format!("{label}下限"))
                            .changed();
                        ui.text("至").muted();
                        changed |= ui
                            .text_input(&mut self.limits.values[2 * i + 1])
                            .w(81)
                            .placeholder("最多")
                            .aria_label(format!("{label}上限"))
                            .changed();
                    }
                    if changed {
                        self.page = 0;
                        self.dirty = true;
                    }
                });
            if self.limits.bounds().is_none() {
                ui.text("请填写非负整数，下限不能超过上限")
                    .text_color(t.danger);
            }
        }
        ui.row()
            .w_fill()
            .items_center()
            .px(10)
            .py(6)
            .rounded(8)
            .bg(t.muted)
            .children(|ui| {
                ui.row().w_fill().gap(6).children(|ui| {
                    self.header(ui, Name, "昵称");
                    self.header(ui, Uid, "UID");
                });
                for (field, name) in METRICS {
                    ui.row()
                        .w(if field == Last { 148. } else { width })
                        .justify_center()
                        .children(|ui| self.header(ui, field, name));
                }
                ui.column().w(26).children(|_| {});
            });
        if self.dirty || self.pending.is_some() {
            ui.request_repaint_after(Duration::from_millis(35));
            ui.row().p(16).gap(12).items_center().children(|ui| {
                ui.text("正在汇总用户…").muted();
                if ui.button("取消").small().outline().clicked() {
                    self.suspend();
                    self.dirty = false;
                    self.error = "已取消查询".into();
                }
            });
            return;
        }
        if self.result.matched == 0 {
            ui.column()
                .fill()
                .justify_center()
                .items_center()
                .gap(12)
                .children(|ui| {
                    ui.icon(Icon::User).size(34).text_color(t.accent);
                    ui.heading(if self.result.total == 0 {
                        "还没有用户"
                    } else {
                        "没有匹配的用户"
                    });
                    ui.text(if self.result.total == 0 {
                        "采集视频评论后，用户会出现在这里"
                    } else {
                        "请更换关键词或重置筛选"
                    })
                    .muted();
                });
            return;
        }
        let mut selected = None;
        ui.key(
            (
                self.page,
                self.field as u8,
                self.ascending,
                &self.search,
                self.kind,
                &self.bv,
                self.days,
                &self.limits.values,
            ),
            |ui| {
                let (_, area) = ui
                    .scroll()
                    .fill()
                    .scrollbar_gutter()
                    .children_with_response(|ui| {
                        for (idx, user) in self.result.rows.iter().enumerate() {
                            if ui.key(&user.uid, |ui| user_row(ui, user, width)) {
                                selected = Some(idx);
                            }
                            ui.separator();
                        }
                    });
                self.position.track(ui, &area);
            },
        );
        let previous = self.page;
        pager(
            ui,
            &mut self.page,
            self.result.matched,
            "位用户",
            &mut self.jump,
        );
        if previous != self.page {
            self.dirty = true;
            ui.request_repaint_after(Duration::ZERO);
        }
        if let Some(i) = selected {
            *link = Some(Link::Profile(self.result.rows[i].uid.clone()));
        }
    }
    pub fn open_profile(&mut self, uid: &str) {
        self.suspend();
        self.error.clear();
        self.dirty = true;
        self.profile = Some(Profile::new(ProfileView {
            uid: uid.to_owned(),
            days: self.days,
            bv: self.bv.clone(),
            ..Default::default()
        }));
    }
}

fn stamp(time: &str) -> &str {
    if time.is_empty() {
        "—"
    } else {
        time.get(..16).unwrap_or(time)
    }
}

fn user_row(ui: &mut Ui<'_>, u: &User, width: f32) -> bool {
    let t = ui.theme();
    let (_, hit) = ui
        .row()
        .w_fill()
        .px(10)
        .py(10)
        .items_center()
        .rounded(8)
        .hover(|s| s.bg(layout::highlight(t)))
        .children_with_response(|ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                feed::avatar(ui, &u.uid, &u.name, 36);
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(&u.name)
                        .font_semibold()
                        .w_fill()
                        .truncate()
                        .tooltip(&u.name);
                    ui.text(format!("UID  {}", u.uid))
                        .text_sm()
                        .muted()
                        .w_fill()
                        .truncate();
                });
            });
            for (i, n) in [
                u.total as i64,
                u.videos as i64,
                u.roots as i64,
                u.replies() as i64,
                u.likes,
            ]
            .into_iter()
            .enumerate()
            {
                ui.row().w(width).justify_center().children(|ui| {
                    if i == 0 {
                        ui.text(n).text_color(t.accent).font_bold();
                    } else {
                        ui.text(n);
                    }
                });
            }
            ui.row().w(148).justify_center().children(|ui| {
                ui.text(stamp(&u.last)).text_sm().muted();
            });
            ui.icon(Icon::ChevronRight)
                .size(16)
                .text_color(t.muted_foreground);
        });
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked()
}

fn pager(ui: &mut Ui<'_>, page: &mut usize, count: usize, unit: &str, jump: &mut String) {
    let pages = count.div_ceil(PAGE);
    ui.separator();
    ui.row()
        .w_fill()
        .pt(9)
        .gap(10)
        .items_center()
        .children(|ui| {
            ui.text(format!("共 {count} {unit}")).text_sm().muted();
            ui.spacer();
            if pages > 2 {
                ui.text_input(jump)
                    .w(64)
                    .aria_label("跳转页码")
                    .placeholder("页码");
                let target = target_page(jump, pages);
                if ui
                    .button("跳转")
                    .outline()
                    .small()
                    .disabled(target.is_none())
                    .clicked()
                    && let Some(n) = target
                {
                    *page = n;
                    jump.clear();
                }
            }
            if pages > 1 {
                if ui
                    .button("上一页")
                    .small()
                    .outline()
                    .disabled(*page == 0)
                    .clicked()
                {
                    *page -= 1;
                }
                ui.text(format!("{} / {pages}", *page + 1))
                    .text_sm()
                    .muted();
                if ui
                    .button("下一页")
                    .small()
                    .outline()
                    .disabled(*page + 1 >= pages)
                    .clicked()
                {
                    *page += 1;
                }
            }
        });
}

fn target_page(text: &str, pages: usize) -> Option<usize> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|p| (1..=pages).contains(p))
        .map(|p| p - 1)
}

use backend::services::{
    comments::Export,
    users::history::{self, History},
};
#[derive(Default, Clone)]
struct ProfileView {
    uid: String,
    days: u16,
    bv: String,
    order: u8,
    page: usize,
    search: String,
    position: Position,
    insight: bool,
    video_search: String,
    video_page: usize,
}
#[derive(Default)]
struct Profile {
    view: ProfileView,
    history: Option<History>,
    pager: history::Pager,
    pending: Option<Task<History>>,
    scope: history::Scope,
    error: String,
    jump: String,
    video_matches: Vec<usize>,
    export: Option<Export>,
    notice: String,
    quote: Option<(usize, anyhow::Result<Option<Row>>)>,
}
impl Profile {
    fn new(view: ProfileView) -> Self {
        Self {
            view,
            ..Default::default()
        }
    }
    fn suspend(&mut self) {
        if self.pending.take().is_some() {
            self.pager.cancel();
            self.error = "已取消查询".into();
        }
        if let Some(job) = self.export.take() {
            job.cancel();
            self.notice = "已请求取消导出".into();
        }
    }
    fn request(&mut self, db: &Store) {
        let v = &self.view;
        let (from, to) = stats::period(v.days);
        self.scope = history::Scope {
            author: history::Author {
                uid: v.uid.clone(),
                from,
                to,
            },
            bv: v.bv.clone(),
            term: v.search.clone(),
            order: v.order,
        };
        self.error.clear();
        self.quote = None;
        self.pending = Some(
            self.pager
                .request(db, self.scope.clone(), v.page, v.insight),
        );
        self.poll();
    }
    fn poll(&mut self) {
        if let Some(r) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            match r {
                Ok(h) => {
                    let changed = self
                        .history
                        .as_ref()
                        .is_none_or(|prev| !std::sync::Arc::ptr_eq(&h.summary, &prev.summary));
                    self.view.page = h.page;
                    self.history = Some(h);
                    if changed {
                        self.filter_videos();
                    }
                }
                Err(e) => self.error = e.to_string(),
            }
        }
        if let Some(r) = self.export.as_ref().and_then(Export::poll) {
            self.export = None;
            self.notice = match r {
                Ok(path) => path.display().to_string(),
                Err(e) => e.to_string(),
            };
        }
    }
}
mod profile;
#[cfg(test)]
mod tests;
