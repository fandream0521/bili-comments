use super::*;
impl Library {
    pub(super) fn result_actions(&mut self, ui: &mut Ui<'_>) {
        if !self.batch.running() {
            let all = self.comments_view.filters.bv.is_empty();
            if ui
                .button(if all { "同步全部" } else { "同步当前" })
                .icon(Icon::Refresh)
                .outline()
                .tooltip(if all {
                    "更新全部已收录视频的评论和回复"
                } else {
                    "更新当前视频的评论和回复，保留筛选条件"
                })
                .disabled(!self.sync_available())
                .clicked()
            {
                self.sync_library(all);
            }
        }
        if ui
            .button(if self.report.open {
                "关闭分析"
            } else {
                "AI 分析"
            })
            .icon(if self.report.open {
                Icon::MessageCircle
            } else {
                Icon::Sparkle
            })
            .outline()
            .clicked()
        {
            self.report.open = !self.report.open;
        }
        if let Some(job) = &self.comments_view.exporting {
            if ui.button("取消导出").outline().clicked() {
                job.cancel();
            }
        } else if ui
            .button("导出 CSV")
            .icon(Icon::Download)
            .outline()
            .tooltip("按当前筛选导出所有页")
            .disabled(self.comments_view.sample.is_empty())
            .clicked()
        {
            self.comments_view.export = None;
            self.comments_view.exporting = Some(backend::services::comments::Export::start(
                &self.db,
                self.comments_view.scope(),
                self.storage.exports(),
            ));
        }
    }
    pub(super) fn filters(&mut self, ui: &mut Ui<'_>) {
        let inline = self.comments_view.filters.range.is_none()
            && ui.available_width() >= if self.compact { 1020.0 } else { 870.0 };
        let show_source = self.catalog.sources.len() > 1;
        let narrow = ui.available_width() < 760.;
        if narrow && (show_source || self.comments_view.filters.range.is_some()) {
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .pb(8)
                .children(|ui| {
                    if show_source
                        && ui
                            .select(
                                &mut self.comments_view.filters.source,
                                &self.catalog.sources,
                            )
                            .w(155)
                            .aria_label("采集来源")
                            .changed()
                    {
                        self.apply();
                    }
                    if let Some((a, b)) = self.comments_view.filters.range
                        && ui
                            .button(format!("{a} 至 {b} ×"))
                            .small()
                            .outline()
                            .clicked()
                    {
                        self.comments_view.filters.range = None;
                        self.apply();
                    }
                });
        }
        ui.row()
            .w_fill()
            .gap(8)
            .pb(12)
            .items_center()
            .children(|ui| {
                let mut changed = false;
                if self.compact
                    && ui
                        .select(&mut self.comments_view.filters.bv, &self.catalog.options)
                        .w(157)
                        .aria_label("已收录视频")
                        .changed()
                {
                    changed = true;
                    if self.comments_view.filters.thread {
                        self.comments_view.filters.thread = false;
                        self.comments_view.filters.query.clear();
                    }
                    self.status.clear();
                    if !self.comments_view.filters.bv.is_empty() {
                        self.comments_view.input = self.comments_view.filters.bv.clone();
                    }
                }
                changed |= ui
                    .text_input(&mut self.comments_view.filters.uid)
                    .w(126)
                    .icon(Icon::User)
                    .placeholder("精确 UID")
                    .aria_label("UID 筛选")
                    .changed();
                let edited = ui
                    .text_input(&mut self.comments_view.filters.query)
                    .w_fill()
                    .icon(Icon::Search)
                    .placeholder("搜索评论、昵称、标题或 ID")
                    .aria_label("搜索评论")
                    .changed();
                if edited {
                    self.comments_view.filters.thread = false;
                    changed = true;
                }
                if !narrow
                    && let Some((a, b)) = self.comments_view.filters.range
                    && ui
                        .button(if a == b {
                            format!("{a} ×")
                        } else {
                            format!("{a} 至 {b} ×")
                        })
                        .small()
                        .outline()
                        .clicked()
                {
                    self.comments_view.filters.range = None;
                    changed = true;
                }
                if !narrow
                    && show_source
                    && ui
                        .select(
                            &mut self.comments_view.filters.source,
                            &self.catalog.sources,
                        )
                        .w(119)
                        .aria_label("采集来源")
                        .changed()
                {
                    changed = true;
                }
                if self.comments_view.filters.days > 0
                    && ui
                        .button(format!("近 {} 天 ×", self.comments_view.filters.days))
                        .small()
                        .outline()
                        .clicked()
                {
                    self.comments_view.filters.range = None;
                    self.comments_view.filters.days = 0;
                    changed = true;
                }
                if ui.button("重置").ghost().clicked() {
                    self.comments_view.filters.source.clear();
                    self.comments_view.filters.uid.clear();
                    self.comments_view.filters.query.clear();
                    self.comments_view.filters.range = None;
                    self.comments_view.filters.days = 0;
                    self.comments_view.filters.thread = false;
                    changed = true;
                }
                if changed {
                    self.apply();
                }
                if inline {
                    self.discussion_controls(ui);
                }
            });
        if !inline {
            ui.row()
                .w_fill()
                .items_center()
                .justify_end()
                .gap(8)
                .pb(10)
                .children(|ui| self.discussion_controls(ui));
        }
    }
}
