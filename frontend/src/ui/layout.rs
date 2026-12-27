use super::*;
use cpui::{Appearance, CursorIcon, Theme};

pub fn theme(dark: bool) -> Theme {
    let base = if dark {
        Theme {
            background: Color::hex(0x10151f),
            surface: Color::hex(0x19212f),
            foreground: Color::hex(0xe9eef8),
            muted: Color::hex(0x222d40),
            muted_foreground: Color::hex(0xa0afc5),
            border: Color::hex(0x303d52),
            border_strong: Color::hex(0x52617b),
            secondary: Color::hex(0x273750),
            secondary_foreground: Color::hex(0xc3d4ef),
            ..Theme::dark().with_accent(Color::hex(0x89b5ff))
        }
    } else {
        Theme {
            background: Color::hex(0xf3f6fc),
            surface: Color::hex(0xffffff),
            foreground: Color::hex(0x182239),
            muted: Color::hex(0xf4f7fc),
            muted_foreground: Color::hex(0x62718a),
            border: Color::hex(0xe1e7f1),
            border_strong: Color::hex(0xbac7dd),
            secondary: Color::hex(0xeaf0fa),
            secondary_foreground: Color::hex(0x425778),
            ..Theme::light().with_accent(Color::hex(0x285cee))
        }
    };
    base.with_radius(8).with_font_size(14)
}

pub(super) fn highlight(t: Theme) -> Color {
    t.surface
        .mix(t.accent, if t.is_dark() { 0.18 } else { 0.11 })
}

impl Library {
    pub(super) fn theme_button(&mut self, ui: &mut Ui<'_>) {
        let dark = ui.theme().is_dark();
        let (label, icon) = if dark {
            ("白天模式", Icon::Sun)
        } else {
            ("黑夜模式", Icon::Moon)
        };
        if ui
            .button(label)
            .icon(icon)
            .icon_only()
            .ghost()
            .tooltip(format!("切换到{label}"))
            .clicked()
        {
            ui.set_appearance(if dark {
                Appearance::Light
            } else {
                Appearance::Dark
            });
            if let Err(e) = self.db.set_dark_mode(!dark) {
                self.error = format!("无法保存外观偏好：{e}");
            }
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        ui.row()
            .w_fill()
            .items_center()
            .gap(12)
            .px(20)
            .py(8)
            .bg(t.surface)
            .children(|ui| {
                if !self.compact {
                    ui.text("添加视频").font_medium().w(212);
                }
                let submitted = ui
                    .text_input(&mut self.comments_view.input)
                    .aria_label("视频链接或 BV 号")
                    .icon(Icon::Link)
                    .w_fill()
                    .placeholder("粘贴 B 站视频链接或输入 BV 号")
                    .submitted();
                if self.batch.running() {
                    if ui.button("暂停采集").icon(Icon::Stop).outline().clicked() {
                        self.stop_capture();
                    }
                } else if (ui
                    .button(
                        if store::parse_bv(&self.comments_view.input)
                            .is_ok_and(|bv| self.catalog.pending_videos.contains(&bv))
                        {
                            "继续采集"
                        } else {
                            "采集评论"
                        },
                    )
                    .tooltip("继续核对未完成的讨论，在采集设置中可选择完整复查")
                    .disabled(self.collection.blocked.is_some() || self.session.login.is_some())
                    .icon(Icon::Refresh)
                    .primary()
                    .clicked()
                    || submitted)
                    && let Err(e) = self.start()
                {
                    self.error = e.to_string();
                }
            });
    }
    pub(super) fn video_list(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let mut choose = None;
        ui.column()
            .w(244)
            .h_fill()
            .bg(t.surface)
            .px(12)
            .py(14)
            .gap(9)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .px(10)
                    .gap(8)
                    .children(|ui| {
                        ui.icon(Icon::Layers)
                            .size(17)
                            .text_color(t.muted_foreground);
                        ui.text("视频库").font_semibold().text_size(16);
                        ui.spacer();
                        ui.text(self.catalog.videos.len()).muted().text_sm();
                    });
                let changed = ui
                    .text_input(&mut self.catalog.video_search)
                    .w_fill()
                    .icon(Icon::Search)
                    .placeholder("筛选标题或 BV 号")
                    .aria_label("筛选本地视频")
                    .changed();
                let sorted = ui
                    .select(
                        &mut self.catalog.video_sort,
                        &[(0u8, "最近添加"), (1, "评论最多"), (2, "最近同步")],
                    )
                    .small()
                    .aria_label("视频排序")
                    .w_fill()
                    .changed();
                if changed || sorted {
                    self.catalog.video_position = Position::default();
                    self.catalog.video_position.resume();
                }
                let (_, area) = ui.scroll().fill().gap(6).children_with_response(|ui| {
                    if video_item(
                        ui,
                        "全部视频",
                        "",
                        self.comments_view.filters.bv.is_empty(),
                        None,
                        "",
                    ) {
                        choose = Some(String::new());
                    }
                    ui.separator();
                    let q = self.catalog.video_search.trim().to_lowercase();
                    let mut videos: Vec<_> = self
                        .catalog
                        .videos
                        .iter()
                        .filter(|v| {
                            v.title.to_lowercase().contains(&q) || v.bv.to_lowercase().contains(&q)
                        })
                        .collect();
                    if self.catalog.video_sort == 1 {
                        videos.sort_by_key(|v| {
                            std::cmp::Reverse(self.catalog.video_info.get(&v.bv).map(|m| m.count))
                        });
                    }
                    if self.catalog.video_sort == 2 {
                        videos.sort_by_key(|v| {
                            std::cmp::Reverse(self.catalog.video_info.get(&v.bv).map(|m| &m.last))
                        });
                    }
                    if videos.is_empty() && !q.is_empty() {
                        ui.text("没有匹配的视频").muted();
                    }
                    for video in videos {
                        let state = if self.batch.active().is_some_and(|i| i.hit.bv == video.bv) {
                            "同步中"
                        } else if self.collection.queued.iter().any(|i| i.bv == video.bv) {
                            "待处理"
                        } else if self.catalog.pending_videos.contains(&video.bv) {
                            "未完成"
                        } else if video.gate {
                            "预览"
                        } else if video.total.is_some_and(|n| {
                            self.catalog
                                .video_info
                                .get(&video.bv)
                                .is_some_and(|m| n > m.count as i64)
                        }) {
                            "有缺口"
                        } else {
                            "已收录"
                        };
                        ui.key(&video.bv, |ui| {
                            if video_item(
                                ui,
                                &video.title,
                                &video.bv,
                                self.comments_view.filters.bv == video.bv,
                                self.catalog.video_info.get(&video.bv),
                                state,
                            ) {
                                choose = Some(video.bv.clone());
                            }
                        });
                    }
                    if self.catalog.videos.is_empty() {
                        ui.text("采集后，视频会出现在这里")
                            .w_fill()
                            .muted()
                            .text_sm();
                    }
                });
                self.catalog.video_position.track(ui, &area);
                if !self.catalog.videos.is_empty()
                    && ui
                        .button("同步全部视频")
                        .icon(Icon::Refresh)
                        .outline()
                        .w_fill()
                        .tooltip(format!(
                            "依次更新已收录的 {} 个视频，不受筛选条件影响",
                            self.catalog.videos.len()
                        ))
                        .disabled(!self.sync_available())
                        .clicked()
                {
                    self.sync_library(true);
                }
            });
        if let Some(bv) = choose
            && bv != self.comments_view.filters.bv
        {
            self.comments_view.filters.bv = bv;
            if self.comments_view.filters.thread {
                self.comments_view.filters.thread = false;
                self.comments_view.filters.query.clear();
            }
            if !self.comments_view.filters.bv.is_empty() {
                self.comments_view.input = self.comments_view.filters.bv.clone();
            }
            self.status.clear();
            self.apply();
        }
    }

    pub(super) fn summary(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let v = self
            .catalog
            .videos
            .iter()
            .find(|v| v.bv == self.comments_view.filters.bv);
        let title = if self.comments_view.filters.bv.is_empty() {
            format!("全部视频 · {} 个视频", self.catalog.videos.len())
        } else {
            v.map(|v| v.title.clone())
                .unwrap_or_else(|| self.comments_view.filters.bv.clone())
        };
        let total = v.and_then(|v| v.total);
        let gate = v.is_some_and(|v| v.gate);
        let unavailable = self.comments_view.query_failed
            || (self.comments_view.pending.is_some() && self.comments_view.rows.is_empty());
        ui.column().w_fill().gap(8).children(|ui| {
            ui.row().w_fill().gap(12).items_center().children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    if self.comments_view.filters.bv.is_empty() {
                        ui.text(&title)
                            .text_size(19)
                            .font_bold()
                            .w_fill()
                            .truncate();
                    } else {
                        video_link(ui, &title, &self.comments_view.filters.bv, 19);
                    }
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        let (roots, replies) = self.comments_view.counts;
                        ui.icon(Icon::Database).size(15).text_color(t.accent);
                        if unavailable {
                            ui.text(if self.comments_view.query_failed {
                                "本地统计暂不可用"
                            } else {
                                "正在核对本地统计"
                            })
                            .muted();
                            return;
                        }
                        ui.text(format!("已保存 {} 条", roots + replies))
                            .font_semibold()
                            .text_color(t.accent);
                        ui.text(format!(" ·   主评论 {roots}    ·    楼中楼 {replies}"))
                            .muted();
                        if let Some(total) = total {
                            ui.text(format!(" ·   站点统计 {total}")).muted();
                        }
                    });
                });
                self.result_actions(ui);
            });
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                if ui
                    .button(if unavailable {
                        "参与用户".to_owned()
                    } else {
                        format!("{} 位参与用户", self.comments_view.participants)
                    })
                    .disabled(unavailable || self.comments_view.filters.range.is_some())
                    .icon(Icon::Users)
                    .small()
                    .link()
                    .clicked()
                {
                    self.nav.link = Some(Link::People(
                        self.comments_view.filters.bv.clone(),
                        self.comments_view.filters.days,
                        0,
                    ));
                }
                if ui
                    .button("查看统计")
                    .disabled(self.comments_view.filters.range.is_some())
                    .icon(Icon::Table)
                    .small()
                    .link()
                    .clicked()
                {
                    self.nav.link = Some(Link::Stats(
                        self.comments_view.filters.bv.clone(),
                        self.comments_view.filters.days,
                    ));
                }
                ui.text(
                    if self.comments_view.filters.days == 0
                        && self.comments_view.filters.range.is_none()
                    {
                        "全部时间"
                    } else {
                        "按所选时段统计用户"
                    },
                )
                .text_sm()
                .muted();
                if self.comments_view.filters.thread {
                    ui.badge("原讨论 · 全部时间");
                }
            });
            let pending = self
                .catalog
                .pending_videos
                .contains(&self.comments_view.filters.bv);
            let gap = total.filter(|_| !unavailable).unwrap_or_default()
                - self.comments_view.counts.0
                - self.comments_view.counts.1;
            if self.batch.running() || gate || pending || gap > 0 || !self.status.is_empty() {
                ui.row().w_fill().gap(9).items_center().children(|ui| {
                    if self.batch.running() {
                        ui.spinner();
                    } else if gate {
                        ui.badge("访客预览").warning();
                    }
                    if gap > 0 {
                        ui.badge(format!("库内比站点少 {gap} 条")).warning();
                    }
                    let text = if pending && !self.batch.running() && self.status.is_empty() {
                        "上次采集未结束，点击「继续采集」可接着核对回复"
                    } else if gate && !self.batch.running() && self.status.is_empty() {
                        "其余评论需登录"
                    } else {
                        &self.status
                    };
                    if self.batch.running() && text == self.batch.summary() {
                        ui.text(text)
                            .muted()
                            .text_sm()
                            .w_fill()
                            .truncate()
                            .tooltip(text);
                        let hit = &self.batch.items[self.batch.index].hit;
                        video_link(ui, &hit.title, &hit.bv, 12);
                    } else {
                        ui.text(text)
                            .muted()
                            .text_sm()
                            .w_fill()
                            .truncate()
                            .tooltip(text);
                    }
                    if self.batch.library
                        && !self.batch.running()
                        && !self.status.is_empty()
                        && self.status == self.batch.summary()
                        && ui.button("同步详情").small().link().clicked()
                    {
                        self.nav.link = Some(Link::Tasks);
                    }
                });
            }
        });
    }
}

fn video_item(
    ui: &mut Ui<'_>,
    title: &str,
    bv: &str,
    active: bool,
    meta: Option<&store::tasks::VideoInfo>,
    state: &str,
) -> bool {
    let t = ui.theme();
    let (bg, fg) = if active {
        (highlight(t), t.accent)
    } else {
        (t.surface, t.foreground)
    };
    let (_, hit) = ui
        .row()
        .w_fill()
        .px(11)
        .py(12)
        .items_center()
        .gap(9)
        .rounded(9)
        .bg(bg)
        .hover(|s| s.bg(if active { bg } else { t.muted }))
        .children_with_response(|ui| {
            if bv.is_empty() {
                ui.icon(Icon::Video).size(17).text_color(fg);
            }
            ui.column().w_fill().gap(5).children(|ui| {
                if bv.is_empty() {
                    ui.text(title).font_semibold().text_color(fg);
                } else {
                    video_link(ui, title, bv, 14);
                    ui.row().w_fill().items_center().gap(5).children(|ui| {
                        let color = if active { fg } else { t.muted_foreground };
                        ui.text(bv).text_sm().text_color(color);
                        ui.spacer();
                        ui.text(state).text_sm().text_color(color);
                        ui.icon(Icon::ChevronRight).size(12).text_color(color);
                    });
                    if let Some(m) = meta {
                        ui.text(format!(
                            "{} 条  ·  {}",
                            m.count,
                            m.last.get(5..16).unwrap_or("暂无同步时间")
                        ))
                        .text_sm()
                        .muted()
                        .tooltip(if m.last.is_empty() {
                            "旧记录暂无时间"
                        } else {
                            &m.last
                        });
                    }
                }
            });
        });
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked()
}
