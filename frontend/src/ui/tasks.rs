use super::*;
mod throughput;
use backend::{search::Hit, store::tasks::Record};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Tasks {
    pub dirty: bool,
    pub(super) tab: u8,
    overview: throughput::Overview,
    history: Vec<Record>,
    count: usize,
    page: usize,
}

impl Tasks {
    pub(super) fn open_history(&mut self) {
        self.tab = 3;
        self.page = 0;
        self.dirty = true;
    }
}

#[derive(PartialEq, Debug)]
enum Action {
    Open(String),
    Start(String),
    Remove(String),
}
fn row(
    ui: &mut Ui<'_>,
    hit: &Hit,
    state: &str,
    note: &str,
    queued: Option<bool>,
    can_view: bool,
) -> Option<Action> {
    let mut action = None;
    let t = ui.theme();
    ui.row()
        .w_fill()
        .gap(14)
        .py(12)
        .px(8)
        .items_center()
        .children(|ui| {
            ui.text(state)
                .w(68)
                .font_semibold()
                .text_color(match state {
                    "失败" => t.danger,
                    "进行中" | "已完成" => t.accent,
                    _ => t.muted_foreground,
                });
            ui.column().w_fill().gap(5).children(|ui| {
                video_link(ui, &hit.title, &hit.bv, 15);
                ui.text(format!("{}   ·   {note}", hit.bv))
                    .w_fill()
                    .text_sm()
                    .muted()
                    .truncate()
                    .tooltip(note);
            });
            if can_view && ui.button("查看评论").small().ghost().clicked() {
                action = Some(Action::Open(hit.bv.clone()));
            }
            if let Some(can_start) = queued {
                if ui.button("移出队列").small().ghost().clicked() {
                    action = Some(Action::Remove(hit.bv.clone()));
                }
                if ui
                    .button(if state == "失败" {
                        "重试"
                    } else {
                        "继续"
                    })
                    .outline()
                    .small()
                    .disabled(!can_start)
                    .clicked()
                {
                    action = Some(Action::Start(hit.bv.clone()));
                }
            }
        });
    action
}
impl Library {
    pub(super) fn stop_capture(&mut self) {
        if let Err(e) = self.batch.stop(&self.db) {
            self.error = e.to_string();
        }
        self.pause_schedule("已手动停止采集");
        self.status = self.batch.summary();
        self.tasks.dirty = true;
        self.redraw.refresh_due = true;
    }
    fn run_queue(&mut self, bv: &str) {
        let uid = self
            .session
            .accounts
            .current()
            .map(|a| a.identity.uid.clone());
        let hits = self
            .collection
            .queued
            .iter()
            .filter(|h| {
                if bv == "selected" {
                    self.ledger.selected.contains(&h.bv)
                } else {
                    bv.is_empty() || h.bv == bv
                }
            })
            .cloned()
            .collect();
        match self
            .batch
            .start(&self.db, hits, self.session.accounts.profile(), uid, true)
        {
            Ok(()) => {
                self.status = self.batch.summary();
                self.error.clear();
                self.tasks.dirty = true;
                self.tasks.tab = 0;
                self.ledger.selected.clear();
            }
            Err(e) => self.error = e.to_string(),
        }
    }
    pub(super) fn task_page(&mut self, ui: &mut Ui<'_>) {
        let account = self
            .session
            .accounts
            .current()
            .map(|a| a.identity.uid.clone());
        let uid = account.as_deref();
        let t = ui.theme();
        let busy = self.batch.running();
        let can_start = !busy && self.collection.blocked.is_none() && self.session.login.is_none();
        let n = self.collection.queued.len();
        let mut action = None;
        let mut pause = false;
        let mut remove_selected = false;
        ui.column().fill().p(18).gap(14).children(|ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.heading("采集任务");
                ui.text(format!("当前身份 · 队列 {n} 个视频")).muted();
                ui.spacer();
                if ui.button("采集设置").icon(Icon::Settings).ghost().clicked() {
                    self.nav.link = Some(Link::TaskSettings);
                }
                if busy {
                    ui.spinner();
                    pause = ui.button("暂停采集").outline().icon(Icon::Stop).clicked();
                } else if ui
                    .button("继续全部")
                    .primary()
                    .disabled(n == 0 || !can_start)
                    .clicked()
                {
                    action = Some(Action::Start(String::new()));
                }
            });
            if !self.batch.items.is_empty() {
                ui.text(self.batch.summary())
                    .w_fill()
                    .truncate()
                    .tooltip(self.batch.summary())
                    .text_color(t.accent);
            }
            if let Some(item) = self.batch.active() {
                let mut m = item.metrics.clone();
                m.elapsed = item.started.elapsed().as_millis() as u64;
                ui.text(m.line()).font_medium().w_fill();
                ui.text(format!(
                    "{} · {} · 本地 {} 条 · 写入 {} ms",
                    if m.stage.is_empty() {
                        "正在初始化"
                    } else {
                        &m.stage
                    },
                    m.estimate(),
                    m.saved,
                    m.write_ms
                ))
                .muted()
                .w_fill();
            }
            let before = self.tasks.tab;
            ui.tabs(
                &mut self.tasks.tab,
                &[
                    (0, "当前队列"),
                    (1, "已完成"),
                    (2, "失败"),
                    (3, "采集历史"),
                    (4, "采集质量"),
                    (5, "采集统计"),
                ],
            )
            .line();
            if self.tasks.tab != before {
                self.tasks.page = 0;
                self.tasks.dirty = true;
            }
            if self.tasks.tab == 5 {
                let active = self.batch.active().map_or(0, |i| i.attempt);
                self.tasks.overview.show(
                    ui,
                    &self.db,
                    uid,
                    active,
                    std::mem::take(&mut self.tasks.dirty),
                );
                return;
            }
            if self.tasks.dirty {
                self.tasks.dirty = false;
                if self.tasks.tab == 4 {
                    match self.db.quality(uid) {
                        Ok(q) => self.ledger.quality.replace(q),
                        Err(e) => {
                            self.ledger.quality = Default::default();
                            self.error = e.to_string();
                        }
                    }
                } else {
                    let active = self.batch.active().map_or(0, |i| i.attempt);
                    match self
                        .db
                        .history_page(uid, self.tasks.tab, self.tasks.page, active)
                    {
                        Ok((count, records)) => {
                            self.tasks.count = count;
                            self.tasks.history = records;
                        }
                        Err(e) => {
                            self.tasks.count = 0;
                            self.tasks.history.clear();
                            self.error = e.to_string();
                        }
                    }
                }
            }
            if self.tasks.tab == 4 {
                if self.quality_panel(ui, can_start && self.collection.checking.is_none()) {
                    self.tasks.dirty = true;
                    match self.queue_quality_selection() {
                        Ok(()) => {
                            self.tasks.tab = 0;
                            self.tasks.page = 0;
                            self.error.clear();
                        }
                        Err(e) => self.error = e.to_string(),
                    }
                }
                return;
            }
            if self.tasks.tab == 0 && !busy && n > 0 {
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    let mut all = self.ledger.selected.len() == n;
                    if ui.checkbox(&mut all, "全选队列").changed() {
                        self.ledger.selected.clear();
                        if all {
                            self.ledger
                                .selected
                                .extend(self.collection.queued.iter().map(|h| h.bv.clone()));
                        }
                    }
                    // Queue history has the latest result for each queued video across all pages.
                    let failures = self.tasks.history.iter().filter(|r| r.retryable());
                    let failed = failures.clone().count();
                    if ui
                        .button(format!("只选失败项（{failed}）"))
                        .small()
                        .outline()
                        .tooltip(
                            "跨页选择最近一次失败的视频，跳过身份核验问题。点击继续所选才会启动。",
                        )
                        .disabled(failed == 0)
                        .clicked()
                    {
                        self.ledger.selected = failures.map(|r| r.bv.clone()).collect();
                    }
                    let count = self.ledger.selected.len();
                    ui.text(format!("已选 {count} 项")).muted();
                    if ui
                        .button("继续所选")
                        .small()
                        .outline()
                        .disabled(count == 0 || !can_start)
                        .clicked()
                    {
                        action = Some(Action::Start("selected".into()));
                    }
                    if ui
                        .button("移出所选")
                        .small()
                        .ghost()
                        .disabled(count == 0)
                        .clicked()
                    {
                        remove_selected = true;
                    }
                });
            }
            let active = self.batch.active();
            let mut latest = HashMap::new();
            for r in &self.tasks.history {
                latest.entry(r.bv.as_str()).or_insert(r);
            }
            let records = &self.tasks.history;
            let count = if self.tasks.tab == 0 {
                n
            } else {
                self.tasks.count
            };
            let pages = count.div_ceil(30);
            self.tasks.page = self.tasks.page.min(pages.saturating_sub(1));
            ui.column()
                .fill()
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .px(16)
                .py(8)
                .children(|ui| {
                    if count == 0 {
                        ui.column()
                            .fill()
                            .items_center()
                            .justify_center()
                            .gap(10)
                            .children(|ui| {
                                ui.icon(Icon::Inbox).size(32).text_color(t.accent);
                                ui.heading(if self.tasks.tab == 0 {
                                    "暂无待处理任务"
                                } else {
                                    "暂无记录"
                                });
                                ui.text("任务和历史按采集身份分别保存").muted();
                            });
                        return;
                    }
                    ui.key((self.tasks.tab, self.tasks.page), |ui| {
                        ui.scroll().fill().scrollbar_gutter().children(|ui| {
                            if self.tasks.tab == 0 {
                                let mut hits: Vec<_> = self.collection.queued.iter().collect();
                                hits.sort_by_key(|h| active.is_none_or(|i| i.hit.bv != h.bv));
                                for hit in hits.into_iter().skip(self.tasks.page * 30).take(30) {
                                    let current = active.filter(|i| i.hit.bv == hit.bv);
                                    let (state, note) = if let Some(i) = current {
                                        ("进行中", i.note.as_str())
                                    } else if let Some(r) =
                                        latest.get(hit.bv.as_str()).filter(|r| r.state != "已完成")
                                    {
                                        (r.state.as_str(), r.note.as_str())
                                    } else if self.catalog.pending_videos.contains(&hit.bv) {
                                        ("已暂停", "已有断点，可以继续采集")
                                    } else {
                                        ("等待中", "尚未开始")
                                    };
                                    if let Some(a) = ui.key(&hit.bv, |ui| {
                                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                                            if !busy {
                                                let mut selected =
                                                    self.ledger.selected.contains(&hit.bv);
                                                if ui
                                                    .checkbox(&mut selected, "")
                                                    .aria_label(&hit.title)
                                                    .changed()
                                                {
                                                    if selected {
                                                        self.ledger.selected.insert(hit.bv.clone());
                                                    } else {
                                                        self.ledger.selected.remove(&hit.bv);
                                                    }
                                                }
                                            }
                                            row(
                                                ui,
                                                hit,
                                                state,
                                                note,
                                                (!busy).then_some(can_start),
                                                self.catalog.video_info.contains_key(&hit.bv),
                                            )
                                        })
                                    }) {
                                        action = Some(a);
                                    }
                                    ui.separator();
                                }
                            } else {
                                for r in records {
                                    let hit = Hit {
                                        bv: r.bv.clone(),
                                        title: r.title.clone(),
                                        ..Default::default()
                                    };
                                    if let Some(a) = ui.key(r.id, |ui| {
                                        ui.row().w_fill().items_center().gap(10).children(|ui| {
                                            if ui.button("明细").small().outline().clicked() {
                                                self.ledger.open(r.bv.clone(), String::new(), r.id);
                                            }
                                            row(
                                                ui,
                                                &hit,
                                                &r.state,
                                                &format!("{} · {}", r.time, r.note),
                                                None,
                                                self.catalog.video_info.contains_key(&r.bv),
                                            )
                                        })
                                    }) {
                                        action = Some(a);
                                    }
                                    ui.separator();
                                }
                            }
                        });
                    });
                    ui.row().w_fill().items_center().gap(10).children(|ui| {
                        ui.text(format!("共 {count} 项 · 北京时间"))
                            .muted()
                            .text_sm();
                        ui.spacer();
                        if pages > 1 {
                            if ui
                                .button("上一页")
                                .small()
                                .disabled(self.tasks.page == 0)
                                .clicked()
                            {
                                self.tasks.page -= 1;
                                self.tasks.dirty = true;
                            }
                            ui.text(format!("{} / {pages}", self.tasks.page + 1))
                                .text_sm();
                            if ui
                                .button("下一页")
                                .small()
                                .disabled(self.tasks.page + 1 >= pages)
                                .clicked()
                            {
                                self.tasks.page += 1;
                                self.tasks.dirty = true;
                            }
                        }
                    });
                });
        });
        if pause {
            self.stop_capture();
            return;
        }
        if remove_selected {
            self.tasks.dirty = true;
            for bv in std::mem::take(&mut self.ledger.selected) {
                match self.db.dequeue(uid, &bv) {
                    Ok(()) => self.collection.queued.retain(|h| h.bv != bv),
                    Err(e) => self.error = e.to_string(),
                }
            }
        }
        match action {
            Some(Action::Open(bv)) => self.nav.link = Some(Link::Comments(bv, 0)),
            Some(Action::Remove(bv)) => match self.db.dequeue(uid, &bv) {
                Ok(()) => {
                    self.ledger.selected.remove(&bv);
                    self.collection.queued.retain(|h| h.bv != bv)
                }
                Err(e) => self.error = e.to_string(),
            },
            Some(Action::Start(bv)) => self.run_queue(&bv),
            None => {}
        }
    }
}
