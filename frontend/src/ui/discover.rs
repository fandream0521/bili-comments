use super::*;
use backend::batch::State;
use backend::search::{self, Hit, Results, Search};
use cpui::CursorIcon;

#[derive(Default)]
pub(super) struct Discover {
    pub open: bool,
    keyword: String,
    query: String,
    page: usize,
    results: Results,
    selected: Vec<Hit>,
    pub pending: Option<Search>,
    request: Option<(String, usize)>,
    error: String,
    tasks: bool,
    version: u64,
}

impl Discover {
    pub fn enter(&mut self, running: bool) {
        self.open = true;
        self.tasks = running;
    }

    pub(super) fn leave(&mut self) {
        // Dropping the search disconnects late results. The sync queue belongs to Library.
        *self = Self::default();
    }

    fn edited(&mut self, running: bool) {
        self.cancel();
        self.error.clear();
        self.query.clear();
        self.results = Results::default();
        self.page = 0;
        if self.tasks && !running {
            self.tasks = false;
            self.selected.clear();
        }
    }

    fn has(&self, bv: &str) -> bool {
        self.selected.iter().any(|v| v.bv == bv)
    }
    fn select(&mut self, hit: &Hit, yes: bool) {
        if yes {
            if !self.has(&hit.bv) {
                self.selected.push(hit.clone());
            }
        } else {
            self.selected.retain(|v| v.bv != hit.bv);
        }
    }
    fn select_page(&mut self, yes: bool) {
        for hit in self.results.rows.clone() {
            self.select(&hit, yes);
        }
    }
    fn search(&mut self, dir: PathBuf, page: usize) {
        let term = if page == 0 {
            self.keyword.trim().to_owned()
        } else {
            self.query.clone()
        };
        if term.is_empty() {
            return;
        }
        let page = page.max(1);
        self.error.clear();
        self.request = Some((term.clone(), page));
        self.pending = Some(search::start(dir, term, page));
    }
    pub fn cancel(&mut self) {
        self.pending = None;
        self.request = None;
    }
    pub fn poll(&mut self) {
        let Some(job) = &self.pending else { return };
        let response = match job.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("搜索中断，请重试")),
            Ok(res) => res,
        };
        self.pending = None;
        if let Some((query, page)) = self.request.take() {
            match response {
                Ok(results) => {
                    self.query = query;
                    self.page = page;
                    self.results = results;
                    self.version += 1;
                }
                Err(e) => self.error = e.to_string(),
            }
        }
    }
}

impl Library {
    pub(super) fn discover_page(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let busy = self.batch.running();
        let dir = self.session.accounts.profile();
        let d = &mut self.discover;

        ui.row()
            .w_fill()
            .items_center()
            .px(22)
            .py(16)
            .gap(15)
            .bg(theme.surface)
            .children(|ui| {
                ui.text("搜索视频").font_bold().text_size(20);
                let response = ui
                    .text_input(&mut d.keyword)
                    .icon(Icon::Search)
                    .placeholder("输入关键词，在 B 站搜索视频")
                    .aria_label("视频关键词")
                    .w_fill()
                    .response();
                if response.changed() {
                    d.edited(busy);
                }
                let blank = d.keyword.trim().is_empty();
                if d.pending.is_some() {
                    if ui.button("取消搜索").outline().clicked() {
                        d.cancel();
                    }
                } else if ui
                    .button("搜索")
                    .primary()
                    .icon(Icon::Search)
                    .disabled(blank)
                    .clicked()
                    || (response.submitted() && !blank)
                {
                    d.search(dir.clone(), 0);
                }
                let name = self
                    .session
                    .accounts
                    .current()
                    .map(|a| a.identity.name.chars().take(8).collect::<String>())
                    .unwrap_or_else(|| "游客".into());
                ui.icon(Icon::User)
                    .size(16)
                    .text_color(theme.muted_foreground);
                ui.text(name).muted();
            });
        ui.separator();
        let searching = d.pending.is_some();
        let side = (ui.window_size().0 * 0.31).clamp(306., 428.);
        let mut launch = false;
        let mut open = None;
        ui.row().fill().gap(16).p(18).children(|ui| {
            ui.column()
                .fill()
                .bg(theme.surface)
                .bordered()
                .rounded(12)
                .px(18)
                .py(14)
                .gap(10)
                .children(|ui| {
                    let count = d.results.rows.len();
                    let n = d.results.rows.iter().filter(|v| d.has(&v.bv)).count();
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        ui.text(if d.query.is_empty() {
                            "搜索结果".into()
                        } else {
                            format!("“{}” · 本页 {count} 个视频", d.query)
                        })
                        .font_semibold()
                        .text_size(16)
                        .w_fill()
                        .truncate();
                        let mut all = count > 0 && n == count;
                        let partial = n > 0 && !all;
                        if ui
                            .checkbox(&mut all, "全选本页")
                            .indeterminate(partial)
                            .disabled(count == 0 || searching || busy)
                            .changed()
                        {
                            d.select_page(all);
                            d.tasks = false;
                        }
                    });
                    ui.separator();
                    if !d.error.is_empty() {
                        ui.text(&d.error).text_color(theme.danger).w_fill();
                    }
                    if searching || count == 0 {
                        ui.column()
                            .fill()
                            .gap(14)
                            .items_center()
                            .justify_center()
                            .children(|ui| {
                                if searching {
                                    ui.spinner();
                                    ui.text("正在搜索 B 站视频…").muted();
                                } else if d.page > 0 {
                                    ui.icon(Icon::Inbox).size(36).text_color(theme.accent);
                                    ui.heading("没有找到相关视频");
                                    ui.text("换个关键词试试").muted();
                                } else {
                                    ui.icon(Icon::Search).size(36).text_color(theme.accent);
                                    ui.heading("按关键词查找视频");
                                    ui.text("勾选多个视频后，可在右侧批量同步评论").muted();
                                }
                            });
                    } else {
                        ui.key(("results", d.version), |ui| {
                            ui.scroll().fill().scrollbar_gutter().children(|ui| {
                                for i in 0..count {
                                    let hit = &d.results.rows[i];
                                    let selected = d.has(&hit.bv);
                                    let known = self.catalog.videos.iter().any(|v| v.bv == hit.bv);
                                    let toggle = ui.key(&hit.bv, |ui| {
                                        result_row(ui, hit, selected, known, busy)
                                    });
                                    if toggle {
                                        d.select(&d.results.rows[i].clone(), !selected);
                                        d.tasks = false;
                                    }
                                    ui.separator();
                                }
                            });
                        });
                    }
                    if d.page > 0 {
                        ui.separator();
                        ui.row().w_fill().items_center().gap(10).children(|ui| {
                            ui.text("翻页后保留已选视频").muted().text_sm();
                            ui.spacer();
                            if ui
                                .button("上一页")
                                .icon(Icon::ChevronLeft)
                                .outline()
                                .small()
                                .disabled(searching || d.page == 1)
                                .clicked()
                            {
                                d.search(dir.clone(), d.page - 1);
                            }
                            ui.text(format!("第 {} 页", d.page)).text_sm();
                            if ui
                                .button("下一页")
                                .icon_end(Icon::ChevronRight)
                                .outline()
                                .small()
                                .disabled(searching || !d.results.more)
                                .clicked()
                            {
                                d.search(dir.clone(), d.page + 1);
                            }
                        });
                    }
                });
            ui.column()
                .w(side)
                .h_fill()
                .bg(theme.surface)
                .bordered()
                .rounded(12)
                .p(16)
                .gap(12)
                .children(|ui| {
                    let tasks = d.tasks && !self.batch.items.is_empty();
                    if tasks {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.heading("同步进度");
                            ui.spacer();
                            if !busy && ui.button("返回选择").small().ghost().clicked() {
                                d.tasks = false;
                            }
                        });
                        open = progress(ui, &self.batch, &self.catalog.videos, &self.error);
                        if busy
                            && ui
                                .button("停止批量同步")
                                .icon(Icon::Stop)
                                .outline()
                                .w_fill()
                                .clicked()
                        {
                            if let Err(e) = self.batch.stop(&self.db) {
                                self.error = e.to_string();
                            }
                            self.tasks.dirty = true;
                            self.redraw.refresh_due = true;
                            self.status = self.batch.summary();
                        }
                        if !busy && ui.button("返回评论库").primary().w_fill().clicked() {
                            self.nav.screen = Screen::Comments;
                            d.leave();
                        }
                    } else {
                        ui.row().w_fill().items_center().children(|ui| {
                            ui.heading(format!("已选视频 · {}", d.selected.len()));
                            ui.spacer();
                            if ui
                                .button("清空")
                                .small()
                                .ghost()
                                .disabled(d.selected.is_empty())
                                .clicked()
                            {
                                d.selected.clear();
                            }
                        });
                        ui.separator();
                        if d.selected.is_empty() {
                            ui.column()
                                .fill()
                                .gap(10)
                                .items_center()
                                .justify_center()
                                .children(|ui| {
                                    ui.icon(Icon::Layers)
                                        .size(28)
                                        .text_color(theme.muted_foreground);
                                    ui.text("还没有选择视频").muted();
                                });
                        } else {
                            let mut remove = None;
                            ui.scroll().fill().gap(10).children(|ui| {
                                for (i, hit) in d.selected.iter().enumerate() {
                                    ui.key(&hit.bv, |ui| {
                                        ui.row().w_fill().items_center().gap(5).children(|ui| {
                                            ui.column().w_fill().gap(4).children(|ui| {
                                                video_link(ui, &hit.title, &hit.bv, 14);
                                                ui.text(&hit.bv).muted().text_sm();
                                            });
                                            if ui
                                                .button("移出已选")
                                                .icon(Icon::Close)
                                                .icon_only()
                                                .small()
                                                .ghost()
                                                .clicked()
                                            {
                                                remove = Some(i);
                                            }
                                        });
                                        ui.separator();
                                    });
                                }
                            });
                            if let Some(i) = remove {
                                d.selected.remove(i);
                            }
                        }
                        if !self.batch.items.is_empty()
                            && ui.button("查看上次同步").small().ghost().w_fill().clicked()
                        {
                            d.tasks = true;
                        }
                        ui.text(if self.collection.blocked.is_some() {
                            "访问受限，请稍后返回评论库检查访问状态"
                        } else if self.batch.single_running() {
                            "请先等待当前视频采集结束"
                        } else {
                            "按选择顺序逐个同步，自动跳过重复评论"
                        })
                        .w_fill()
                        .muted()
                        .text_sm();
                        launch = ui
                            .button(format!("批量同步评论（{}）", d.selected.len()))
                            .icon(Icon::Refresh)
                            .primary()
                            .w_fill()
                            .disabled(
                                d.selected.is_empty()
                                    || self.batch.single_running()
                                    || self.collection.blocked.is_some()
                                    || busy
                                    || self.session.login.is_some(),
                            )
                            .clicked();
                    }
                });
        });
        if launch {
            d.tasks = true;
            self.error.clear();
            self.status.clear();
            if let Err(e) = self.batch.start(
                &self.db,
                d.selected.clone(),
                dir,
                self.session
                    .accounts
                    .current()
                    .map(|a| a.identity.uid.clone()),
                false,
            ) {
                self.error = e.to_string();
            } else {
                self.collection.queued = self
                    .db
                    .queue(
                        self.session
                            .accounts
                            .current()
                            .map(|a| a.identity.uid.as_str()),
                    )
                    .unwrap_or_default();
            }
        }
        if let Some(bv) = open {
            self.nav.link = Some(Link::Comments(bv, 0));
        }
    }
}

fn progress(
    ui: &mut Ui<'_>,
    batch: &backend::batch::Batch,
    videos: &[Video],
    error: &str,
) -> Option<String> {
    let theme = ui.theme();
    let mut open = None;
    ui.progress(batch.index as f64 / batch.items.len() as f64)
        .w_fill();
    ui.text(batch.summary())
        .w_fill()
        .tooltip(batch.summary())
        .text_color(theme.accent);
    if !error.is_empty() {
        ui.text(error).w_fill().text_color(theme.danger);
    }
    ui.separator();
    ui.scroll().fill().gap(10).children(|ui| {
        for (i, item) in batch.items.iter().enumerate() {
            ui.key(&item.hit.bv, |ui| {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text(format!("{}.", i + 1)).text_sm().muted();
                    video_link(ui, &item.hit.title, &item.hit.bv, 14);
                    if item.state == State::Running {
                        ui.spinner();
                    } else if videos.iter().any(|v| v.bv == item.hit.bv)
                        && ui.button("查看").small().link().clicked()
                    {
                        open = Some(item.hit.bv.clone());
                    }
                });
                let color = match item.state {
                    State::Failed => theme.danger,
                    State::Running => theme.accent,
                    _ => theme.muted_foreground,
                };
                ui.text(&item.note).text_color(color).text_sm().w_fill();
                if item.saved > 0 || item.total.is_some() {
                    let total = item
                        .total
                        .map(|n| format!(" / 站点 {n}"))
                        .unwrap_or_default();
                    ui.text(format!(
                        "已保存 {}{total} · 新增 {} · 更新 {}",
                        item.saved,
                        item.changes.added(),
                        item.changes.updated()
                    ))
                    .muted()
                    .text_sm()
                    .w_fill();
                }
                ui.separator();
            });
        }
    });
    open
}

fn result_row(ui: &mut Ui<'_>, hit: &Hit, selected: bool, known: bool, busy: bool) -> bool {
    let t = ui.theme();
    let mut checked = selected;
    let mut changed = false;
    ui.row()
        .w_fill()
        .px(9)
        .py(11)
        .items_center()
        .gap(8)
        .rounded(8)
        .bg(if selected {
            layout::highlight(t)
        } else {
            t.surface
        })
        .children(|ui| {
            changed = ui
                .checkbox(&mut checked, "")
                .aria_label(&hit.title)
                .disabled(busy)
                .changed();
            let (_, response) = ui.column().w_fill().gap(6).children_with_response(|ui| {
                ui.row().w_fill().items_center().gap(7).children(|ui| {
                    video_link(ui, &hit.title, &hit.bv, 14);
                    if known {
                        ui.badge("已收录");
                    }
                });
                let meta = [hit.owner.as_str(), &hit.date, &hit.duration, &hit.bv]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("   ·   ");
                ui.text(&meta)
                    .muted()
                    .text_sm()
                    .w_fill()
                    .truncate()
                    .tooltip(&meta);
            });
            if !busy && response.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            changed |= !busy && response.clicked();
        });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use backend::search::Hit;

    fn hit(bv: &str) -> Hit {
        Hit {
            bv: bv.into(),
            ..Default::default()
        }
    }

    fn populated() -> Discover {
        let mut d = Discover {
            open: true,
            keyword: "原神退坑".into(),
            query: "原神退坑".into(),
            page: 2,
            selected: vec![hit("a")],
            tasks: true,
            error: "请先输入关键词".into(),
            ..Default::default()
        };
        d.results.rows.push(hit("a"));
        d.results.more = true;
        d
    }

    fn assert_no_results(d: &Discover) {
        assert!(d.query.is_empty() && d.results.rows.is_empty());
        assert!(!d.results.more);
        assert_eq!(d.page, 0);
        assert!(d.request.is_none() && d.pending.is_none() && d.error.is_empty());
    }

    #[test]
    fn reenter_without_old_results_or_finished_selection() {
        let mut d = populated();
        d.leave();
        d.enter(false);
        assert!(d.open && d.keyword.is_empty() && d.selected.is_empty() && !d.tasks);
        assert_no_results(&d);
        d.leave();
        d.enter(true);
        assert!(d.tasks);
        assert_no_results(&d);
    }

    #[test]
    fn clear_drops_pending_and_completed_state() {
        let mut d = populated();
        d.request = Some((d.query.clone(), 3));
        d.keyword.clear();
        d.edited(false);
        assert_no_results(&d);
        assert!(d.selected.is_empty() && !d.tasks);
    }

    #[test]
    fn editing_keeps_intentional_picks_and_running_progress() {
        let mut d = populated();
        d.tasks = false;
        d.keyword = "另一个搜索".into();
        d.edited(false);
        assert_no_results(&d);
        assert!(d.has("a"));
        d.tasks = true;
        d.keyword.clear();
        d.edited(true);
        assert!(d.tasks);
    }

    #[test]
    fn selection_survives_page_and_deduplicates() {
        let mut d = Discover::default();
        d.results.rows = vec![hit("a"), hit("b")];
        d.select_page(true);
        d.results.rows = vec![hit("b"), hit("c")];
        d.select_page(true);
        assert_eq!(
            d.selected.iter().map(|h| &*h.bv).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        d.select_page(false);
        assert_eq!(d.selected.len(), 1);
        assert!(d.has("a"));
    }
}
