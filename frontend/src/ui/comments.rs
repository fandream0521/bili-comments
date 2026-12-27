use super::*;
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
        let started = std::time::Instant::now();
        let f = &self.comments_view.filters;
        let (from, to) = f
            .range
            .map(|(a, b)| (a.to_string(), b.add_days(1).to_string()))
            .unwrap_or_else(|| stats::period(f.days));
        let results = backend::services::comments::Query {
            bv: &f.bv,
            uid: &f.uid,
            text: &f.query,
            from: &from,
            to: &to,
            source: &f.source,
            thread: f.thread,
        }
        .load(&self.db)?;
        self.comments_view.participants = results.participants;
        self.comments_view.counts = results.counts;
        let rows = results.rows;
        let old = self
            .comments_view
            .selected
            .and_then(|i| self.comments_view.rows.get(i));
        self.comments_view.selected = old
            .and_then(|r| {
                rows.iter()
                    .position(|n| r.bv == n.bv && r.item.id == n.item.id)
            })
            .or_else(|| (!rows.is_empty()).then_some(0));
        self.comments_view.feed.rebuild(&rows, &self.db)?;
        self.comments_view.rows = rows;
        self.update_parent()?;
        self.redraw.refresh_ms = started.elapsed().as_millis();
        Ok(())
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
        if let Err(e) = self.refresh() {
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
