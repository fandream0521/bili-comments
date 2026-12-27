use super::*;

const SECTIONS: [(u8, &str, Icon); 6] = [
    (0, "账号信息", Icon::User),
    (1, "AI 模型", Icon::Sparkle),
    (2, "采集设置", Icon::Refresh),
    (5, "自动回复", Icon::Mail),
    (3, "数据管理", Icon::Database),
    (4, "运行诊断", Icon::Table),
];

fn rail_width(width: f32) -> f32 {
    (width * 0.15).clamp(198., 260.)
}

pub(in crate::ui) fn card(ui: &mut Ui<'_>, content: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    let tall = ui.window_size().1 >= 940.;
    ui.column()
        .w_fill()
        .p(if tall { 26 } else { 22 })
        .gap(if tall { 19 } else { 16 })
        .bg(t.surface)
        .bordered()
        .rounded(12)
        .children(content);
}

pub(super) fn note(ui: &mut Ui<'_>, icon: Icon, title: &str, body: &str) {
    let t = ui.theme();
    ui.row().w_fill().items_start().gap(12).children(|ui| {
        ui.row()
            .p(8)
            .bg(super::super::layout::highlight(t))
            .rounded(9)
            .children(|ui| {
                ui.icon(icon).size(17).text_color(t.accent);
            });
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text(title).font_semibold();
            ui.text(body).w_fill().muted().line_height(21);
        });
    });
}

// Render the same controls in reading order as the window shrinks.
pub(in crate::ui) fn columns(ui: &mut Ui<'_>, mut content: impl FnMut(&mut Ui<'_>, bool)) {
    let width = ui.window_size().0;
    if width < 1360. {
        content(ui, false);
        content(ui, true);
        return;
    }
    let usable = width - rail_width(width) - 48. - 20.;
    ui.row().w_fill().gap(20).items_start().children(|ui| {
        ui.column()
            .w_fill()
            .gap(18)
            .children(|ui| content(ui, false));
        ui.column()
            .w((usable * 0.41).max(456.))
            .gap(18)
            .children(|ui| content(ui, true));
    });
}

impl Library {
    fn settings_navigation(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let w = rail_width(ui.window_size().0);
        let tall = ui.window_size().1 >= 940.;
        ui.column()
            .h_fill()
            .w(w)
            .p(16)
            .gap(12)
            .bg(t.surface)
            .children(|ui| {
                ui.row().px(8).py(8).gap(10).items_center().children(|ui| {
                    ui.icon(Icon::Settings).size(21).text_color(t.accent);
                    ui.heading("设置");
                });
                ui.scroll()
                    .fill()
                    .gap(if tall { 12 } else { 6 })
                    .children(|ui| {
                        for (id, name, icon) in SECTIONS {
                            match id {
                                0 => ui.sidebar_label("账号与模型"),
                                2 => ui.sidebar_label("采集与回复"),
                                3 => ui.sidebar_label("本机管理"),
                                _ => {}
                            }
                            ui.sidebar_item(&mut self.nav.tab, id, name).icon(icon);
                        }
                    });
                ui.separator();
                ui.row().w_fill().px(8).items_center().children(|ui| {
                    ui.text("B 站评论库").font_medium().text_sm();
                    ui.spacer();
                    ui.text(concat!("v", env!("CARGO_PKG_VERSION")))
                        .text_sm()
                        .muted();
                });
            });
    }

    fn settings_overview(&self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let account = self
            .session
            .accounts
            .current()
            .map_or("游客", |a| a.identity.name.as_str());
        let status = if self.collection.blocked.is_some() {
            "访问受限".into()
        } else if self.batch.running() {
            "正在采集".into()
        } else {
            format!("{} 个视频待处理", self.collection.queued.len())
        };
        let model = if self.report.model.trim().is_empty() || self.report.url.trim().is_empty() {
            "未配置"
        } else {
            self.report.model.trim()
        };
        let timer = self.scheduler.status();
        ui.row()
            .w_fill()
            .p(18)
            .gap(18)
            .items_center()
            .bg(t.surface)
            .bordered()
            .rounded(12)
            .children(|ui| {
                for (icon, name, value) in [
                    (Icon::User, "当前身份", account),
                    (Icon::Inbox, "采集队列", status.as_str()),
                    (Icon::Clock, "定时同步", timer.as_str()),
                    (Icon::Sparkle, "模型名称", model),
                ] {
                    ui.row().w_fill().items_center().gap(12).children(|ui| {
                        ui.row()
                            .p(10)
                            .rounded(10)
                            .bg(super::super::layout::highlight(t))
                            .children(|ui| {
                                ui.icon(icon).size(20).text_color(t.accent);
                            });
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.text(name).text_sm().muted();
                            ui.text(value)
                                .font_semibold()
                                .text_size(16)
                                .w_fill()
                                .truncate()
                                .tooltip(value);
                        });
                    });
                }
            });
    }

    pub(in crate::ui) fn settings_page(&mut self, ui: &mut Ui<'_>) {
        let (width, height) = ui.window_size();
        let rail = width >= 1160.;
        let old = self.nav.tab;
        ui.row().fill().children(|ui| {
            if rail {
                self.settings_navigation(ui);
            }
            ui.column().fill().px(24).py(20).gap(18).children(|ui| {
                if !rail {
                    ui.tabs(&mut self.nav.tab, &SECTIONS.map(|(id, name, _)| (id, name)))
                        .line();
                }
                if old != self.nav.tab {
                    self.session.confirm_remove = None;
                    self.data.reset();
                }
                ui.key(self.nav.tab, |ui| {
                    if rail && height >= 710. && self.nav.tab != 5 {
                        self.settings_overview(ui);
                    }
                    if self.nav.tab == 5 {
                        self.reply_settings(ui);
                    } else {
                        ui.scroll()
                            .fill()
                            .gap(16)
                            .children(|ui| self.settings_content(ui));
                    }
                });
            });
        });
    }
}
