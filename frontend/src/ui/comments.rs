use super::*;
use backend::services::comments::{Scope, Window};

impl CommentsView {
    pub(super) fn scope(&self) -> Scope {
        let f = &self.filters;
        let (from, to) = f
            .range
            .map(|(a, b)| (a.to_string(), b.add_days(1).to_string()))
            .unwrap_or_else(|| stats::period(f.days));
        Scope {
            bv: f.bv.clone(),
            uid: f.uid.clone(),
            text: f.query.clone(),
            from,
            to,
            source: f.source.clone(),
            thread: f.thread,
        }
    }
    pub(super) fn selected_key(&self) -> Option<backend::threads::Key> {
        self.focus.clone().or_else(|| {
            self.selected
                .and_then(|i| self.rows.get(i))
                .map(|r| (r.bv.clone(), r.item.id.clone()))
        })
    }
    fn clear_page(&mut self) {
        self.rows.clear();
        self.sample.clear();
        self.feed.groups.clear();
        self.feed.targets.clear();
        self.parent = None;
        self.selected = None;
        self.total = 0;
        self.discussions = 0;
        self.participants = 0;
        self.counts = (0, 0);
    }
    fn install(&mut self, mut page: Window) {
        self.total = page.total;
        self.discussions = page.discussions;
        self.participants = page.participants;
        self.counts = page.counts;
        self.sample = page.sample;
        let focus = self.focus.take();
        self.selected = focus.as_ref().and_then(|(bv, id)| {
            page.rows
                .iter()
                .position(|r| &r.bv == bv && &r.item.id == id)
        });
        if self.selected.is_none() {
            if focus.is_some() {
                self.show_detail = false;
            }
            self.selected = (!page.rows.is_empty()).then_some(0);
        }
        page.feed.restore_display(&mut self.feed);
        self.rows = page.rows;
        self.feed = page.feed;
    }
}

impl Library {
    pub(super) fn load_videos(&mut self) -> anyhow::Result<()> {
        self.reload_queue()?;
        self.catalog.pending_videos = self.db.pending_videos(
            self.session
                .accounts
                .current()
                .map(|a| a.identity.uid.as_str()),
        )?;
        self.users.dirty = true;
        self.stats.dirty = true;
        self.trends.dirty = true;
        self.catalog.videos = self.db.videos()?;
        self.catalog.sources = self.db.source_choices()?;
        self.catalog.video_info = self.db.video_info()?;
        self.catalog.options = vec![(String::new(), "全部视频".into())];
        self.catalog.options.extend(
            self.catalog
                .videos
                .iter()
                .map(|v| (v.bv.clone(), v.bv.clone())),
        );
        if !self.comments_view.filters.bv.is_empty()
            && !self
                .catalog
                .options
                .iter()
                .any(|(bv, _)| *bv == self.comments_view.filters.bv)
        {
            self.catalog.options.push((
                self.comments_view.filters.bv.clone(),
                self.comments_view.filters.bv.clone(),
            ));
        }
        Ok(())
    }
    pub(super) fn refresh(&mut self) -> anyhow::Result<()> {
        let focus = self.comments_view.selected_key();
        self.request_comments(focus, true)
    }
    pub(super) fn request_comments(
        &mut self,
        focus: Option<backend::threads::Key>,
        clear: bool,
    ) -> anyhow::Result<()> {
        let v = &mut self.comments_view;
        if clear {
            v.clear_page();
        }
        v.focus = focus;
        v.query_failed = false;
        v.started = Some(std::time::Instant::now());
        v.pending =
            Some(
                v.pager
                    .request_ranked(&self.db, v.scope(), v.feed.order, v.feed.page, v.popular),
            );
        self.poll_comments()
    }
    pub(super) fn change_page(&mut self, page: usize) {
        let v = &mut self.comments_view;
        v.feed.page = page;
        v.feed.epoch = v.feed.epoch.wrapping_add(1);
        v.comment_position = Position::default();
        v.show_detail = false;
        if let Err(e) = self.request_comments(None, true) {
            self.error = e.to_string();
        }
    }
    pub(super) fn poll_comments(&mut self) -> anyhow::Result<()> {
        let v = &mut self.comments_view;
        if let Some(result) = v.exporting.as_ref().and_then(|t| t.poll()) {
            v.exporting = None;
            match result {
                Ok(path) => v.export = Some(path.display().to_string()),
                Err(e) => self.error = e.to_string(),
            }
        }
        let Some(result) = v.pending.as_ref().and_then(|t| t.poll()) else {
            return Ok(());
        };
        v.pending = None;
        self.redraw.refresh_ms = v.started.take().map_or(0, |s| s.elapsed().as_millis());
        match result {
            Ok(page) => {
                if v.focus.is_none() {
                    v.focus = v.selected_key();
                }
                v.install(page);
            }
            Err(e) => {
                v.clear_page();
                v.query_failed = true;
                return Err(e);
            }
        }
        self.update_parent()
    }
    pub(super) fn update_parent(&mut self) -> anyhow::Result<()> {
        self.comments_view.parent = match self
            .comments_view
            .selected
            .and_then(|i| self.comments_view.rows.get(i))
        {
            Some(r) => backend::services::comments::parent(&self.db, r)?,
            None => None,
        };
        Ok(())
    }
    pub(super) fn apply(&mut self) {
        self.comments_view.comment_position = Position::default();
        self.comments_view.feed.reset();
        self.comments_view.show_detail = false;
        if let Err(e) = self.request_comments(None, true) {
            self.error = e.to_string();
        }
    }

    pub(super) fn comments_page(&mut self, ui: &mut Ui<'_>, side: f32) {
        let theme = ui.theme();
        self.toolbar(ui);
        ui.separator();
        ui.row().fill().children(|ui| {
            if !self.compact {
                ui.key("videos", |ui| self.video_list(ui));
            }
            ui.key("workspace", |ui| {
                ui.column().fill().px(20).py(16).gap(14).children(|ui| {
                    self.summary(ui);
                    if let Some(path) = self.comments_view.export.clone() {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.icon(Icon::Check).text_color(theme.accent);
                            ui.text(format!("CSV 已保存至 {path}"))
                                .w_fill()
                                .text_sm()
                                .truncate();
                            if ui.button("复制路径").outline().small().clicked() {
                                ui.copy_text(&path);
                            }
                            if ui
                                .button("关闭")
                                .icon(Icon::Close)
                                .icon_only()
                                .ghost()
                                .small()
                                .clicked()
                            {
                                self.comments_view.export = None;
                            }
                        });
                    }
                    ui.row().fill().gap(16).children(|ui| {
                        ui.column()
                            .fill()
                            .px(20)
                            .pt(14)
                            .pb(8)
                            .bg(theme.surface)
                            .bordered()
                            .rounded(12)
                            .children(|ui| self.comments(ui));
                        if !self.comments_view.show_detail && !self.report.open {
                            return;
                        }
                        ui.column()
                            .w(side)
                            .h_fill()
                            .p(18)
                            .gap(13)
                            .bg(theme.surface)
                            .bordered()
                            .rounded(12)
                            .children(|ui| {
                                if self.report.open {
                                    self.analysis(ui)
                                } else {
                                    self.detail(ui)
                                }
                            });
                    });
                });
            });
        });
    }
}
