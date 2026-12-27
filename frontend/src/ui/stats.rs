use super::*;
use backend::store::stats::{Counts, Stats};
use cpui::{CursorIcon, Font, Path, Rect, Sizing, StrokeStyle, Theme};

#[derive(Default)]
pub(super) struct Dashboard {
    pub position: Position,
    tab: u8,
    people: Vec<store::User>,
    by_likes: bool,
    pub dirty: bool,
    data: Stats,
    bv: String,
    pub days: u16,
    metric: u8,
    shown: Option<Scope>,
    pending: Option<(Scope, Task<Snapshot>)>,
    error: String,
}
pub(super) const TIMES: [(u16, &str); 4] = [
    (0, "全部时间"),
    (7, "近 7 天"),
    (30, "近 30 天"),
    (90, "近 90 天"),
];
pub(super) fn period(days: u16) -> (String, String) {
    backend::calendar::period_ending(today(), days)
}
pub(super) fn options(videos: &[Video]) -> Vec<(String, String)> {
    let mut choices = vec![(String::new(), "全部视频".into())];
    choices.extend(videos.iter().map(|v| {
        let mut s: String = v.title.chars().take(14).collect();
        if s.len() < v.title.len() {
            s.push('…');
        }
        (v.bv.clone(), format!("{s}   ·   {}", v.bv))
    }));
    choices
}
pub(super) struct View(String, u16, u8, u8, bool, Position);
use backend::services::{
    statistics::{Scope, Snapshot},
    tasks::Task,
};
impl Dashboard {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
    fn scope(&self) -> Scope {
        Scope {
            video: self.bv.clone(),
            days: self.days,
            today: today(),
        }
    }
    pub(super) fn poll(&mut self) {
        let Some((scope, task)) = &self.pending else {
            return;
        };
        let Some(response) = task.poll() else { return };
        // Never show a previous video or date range under a new heading.
        if *scope == self.scope() {
            self.shown = Some(scope.clone());
            self.error.clear();
            match response {
                Ok(snapshot) => {
                    self.data = snapshot.stats;
                    self.people = snapshot.users;
                    sort_people(&mut self.people, self.by_likes);
                }
                Err(e) => self.error = e.to_string(),
            }
        }
        self.pending = None;
    }
    fn ready(&mut self, db: &Store) -> bool {
        let scope = self.scope();
        let current = self.shown.as_ref() == Some(&scope);
        if self.pending.is_none() && (self.dirty || !current) {
            self.dirty = false;
            self.pending = Some((scope.clone(), scope.clone().start(db)));
            self.poll();
        }
        self.shown.as_ref() == Some(&scope)
    }

    pub fn select_video(&mut self, bv: String, days: u16, tab: u8) {
        self.bv = bv;
        self.days = days;
        self.tab = tab;
        self.dirty = true;
        self.position = Position::default();
        self.position.resume();
    }
    pub fn view(&self) -> View {
        View(
            self.bv.clone(),
            self.days,
            self.tab,
            self.metric,
            self.by_likes,
            self.position.clone(),
        )
    }
    pub fn restore(&mut self, v: View) {
        self.select_video(v.0, v.1, v.2);
        self.metric = v.3;
        self.by_likes = v.4;
        self.position = v.5;
    }
}
use backend::calendar::{Date, today};
fn picker_date(d: Date) -> cpui::Date {
    cpui::Date::new(d.year(), d.month(), d.day()).expect("valid comment date")
}

fn number(n: usize) -> String {
    let raw = n.to_string();
    let mut out = String::new();
    for (i, c) in raw.chars().enumerate() {
        if i > 0 && (raw.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn pct(n: usize, total: usize) -> String {
    if total == 0 {
        "—".into()
    } else {
        format!("{:.1}%", 100. * n as f64 / total as f64)
    }
}
fn teal(t: Theme) -> Color {
    Color::hex(if t.is_dark() { 0x50cfbe } else { 0x099487 })
}
fn violet(t: Theme) -> Color {
    Color::hex(if t.is_dark() { 0xb69bf8 } else { 0x8155d4 })
}
fn note(ui: &mut Ui<'_>, text: String) {
    ui.text(&text)
        .text_sm()
        .muted()
        .w_fill()
        .truncate()
        .tooltip(&text);
}
fn tag(ui: &mut Ui<'_>, color: Color, label: &str) {
    ui.row().gap(6).items_center().children(|ui| {
        ui.canvas(9, 9)
            .paint(|p| p.rounded(Rect::new(0., 0., 9., 9.), 3., color));
        ui.text(label).text_sm().muted();
    });
}
fn title(ui: &mut Ui<'_>, label: &str) {
    ui.text(label).font_semibold().text_size(16);
}

impl Library {
    pub(super) fn stats_page(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let options = options(&self.catalog.videos);
        ui.row()
            .w_fill()
            .items_center()
            .bg(t.surface)
            .px(20)
            .py(14)
            .gap(15)
            .children(|ui| {
                ui.tabs(
                    &mut self.stats.tab,
                    &[
                        (0u8, "数据概览"),
                        (1, "用户分析"),
                        (2, "视频分析"),
                        (3, "互动分析"),
                        (4, "正反面"),
                    ],
                )
                .line();
                ui.spacer();
                if self.stats.tab == 4 && self.trends.showing_job() {
                    ui.text("历史任务 · 按创建时的范围统计").muted().text_sm();
                    return;
                }
                let width = (ui.window_size().0 * 0.31).clamp(200., 450.);
                self.stats.dirty |= ui
                    .select(&mut self.stats.bv, &options)
                    .w(width)
                    .aria_label("统计视频")
                    .changed();
                self.stats.dirty |= ui
                    .select(&mut self.stats.days, &TIMES)
                    .aria_label("统计时间")
                    .w(128)
                    .changed();
            });
        ui.separator();
        if self.stats.tab == 4 {
            let (from, to) = period(self.stats.days);
            let dir = self.storage.exports();
            ui.key("sentiment", |ui| {
                if let Err(e) = self.trends.show(
                    ui,
                    &mut self.db,
                    &self.stats.bv,
                    &from,
                    &to,
                    &self.report,
                    &dir,
                    &mut self.nav.link,
                ) {
                    self.trends.notice = format!("{e:#}");
                    ui.request_repaint_after(Duration::ZERO);
                }
            });
            return;
        }
        let dash = &mut self.stats;
        if !dash.ready(&self.db) {
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .gap(12)
                .children(|ui| {
                    ui.spinner();
                    ui.text("正在汇总评论和用户数据…").muted();
                });
            return;
        }
        let data = &dash.data;
        if !dash.error.is_empty() || data.counts.posts == 0 {
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .gap(14)
                .children(|ui| {
                    ui.icon(Icon::Inbox).size(38).text_color(t.accent);
                    if !dash.error.is_empty() {
                        ui.heading("无法读取统计数据");
                        ui.text(&dash.error).text_color(t.danger);
                        if ui.button("重新加载").outline().clicked() {
                            dash.dirty = true;
                        }
                    } else if self.catalog.videos.is_empty() {
                        ui.heading("还没有收录评论");
                        ui.text("返回评论库，采集一个视频后即可查看统计").muted();
                    } else {
                        ui.heading("所选范围没有评论");
                        if ui.button("查看全部数据").outline().clicked() {
                            dash.bv.clear();
                            dash.days = 0;
                            dash.dirty = true;
                        }
                    }
                });
            return;
        }
        dash.render(
            ui,
            &self.catalog.videos,
            self.batch.running(),
            &mut self.nav.link,
        );
    }
}
mod dashboard;
fn sort_people(people: &mut [store::User], likes: bool) {
    people.sort_by_key(|u| {
        std::cmp::Reverse((if likes { u.likes } else { u.total as i64 }, u.total))
    });
}

fn panel(ui: &mut Ui<'_>, width: Option<f32>, contents: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    let panel = ui
        .column()
        .h_fill()
        .bg(t.surface)
        .rounded(12)
        .bordered()
        .p(16)
        .gap(10);
    (if let Some(w) = width {
        panel.w(w)
    } else {
        panel.w_fill()
    })
    .children(contents);
}

fn summary(ui: &mut Ui<'_>, data: &Stats) -> Option<usize> {
    let mut picked = None;
    let t = ui.theme();
    let c = data.counts;
    let repeat = c.users - data.frequency[0].users;
    let avg = if c.users == 0 {
        "人均发言 —".into()
    } else {
        format!(
            "人均 {:.2} 条",
            (c.posts - data.unknown) as f64 / c.users as f64
        )
    };
    let extra = if data.videos.len() > 1 {
        format!("其中 {} 人跨视频发言", number(data.cross_video))
    } else {
        format!("占参与用户的 {}", pct(repeat, c.users))
    };
    ui.row().w_fill().gap(12).children(|ui| {
        for (idx, (icon, label, n, desc, color)) in [
            (
                Icon::MessageCircle,
                "评论总数",
                c.posts,
                format!("来自 {} 个视频", data.videos.len()),
                t.accent,
            ),
            (Icon::Users, "参与用户", c.users, avg, teal(t)),
            (Icon::User, "多次发言用户", repeat, extra, violet(t)),
            (
                Icon::ThumbsUp,
                "评论获赞",
                c.likes,
                format!("平均每条 {:.1} 赞", c.likes as f64 / c.posts as f64),
                Color::hex(if t.is_dark() { 0xffb870 } else { 0xc57219 }),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let (_, hit) = ui
                .column()
                .w_fill()
                .gap(5)
                .px(16)
                .py(12)
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .hover(|s| s.bg(layout::highlight(t)))
                .children_with_response(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.icon(icon).size(16).text_color(color);
                        if ui
                            .button(label)
                            .small()
                            .ghost()
                            .icon_end(Icon::ChevronRight)
                            .clicked()
                        {
                            picked = Some(idx);
                        }
                    });
                    ui.text(number(n)).text_size(25).font_bold();
                    note(ui, desc);
                });
            if hit.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            if hit.clicked() {
                picked = Some(idx);
            }
        }
    });
    picked
}

mod charts;
use charts::{heatmap, structure, trend};
mod rankings;
use rankings::{depth, discussions, frequency, rank_row, ranking};

#[test]
fn stale_result_cannot_replace_current_dashboard() {
    let mut dash = Dashboard::default();
    let previous = dash.scope();
    dash.pending = Some((previous, Task::ready(Err(anyhow::anyhow!("obsolete")))));
    dash.select_video("BV1pjmDznE1N".into(), 30, 1);
    dash.poll();
    assert!(!dash.busy() && dash.shown.is_none() && dash.error.is_empty());
    let db = Store::open(":memory:").unwrap();
    assert!(dash.ready(&db));
    assert_eq!(dash.shown, Some(dash.scope()));
}
