use super::*;
const VIDEO_PAGE: usize = 20;

impl Profile {
    fn insights(&mut self, ui: &mut Ui<'_>, link: &mut Option<Link>) {
        let Some(h) = &self.history else {
            return;
        };
        let Some(data) = &h.insights else {
            return;
        };
        let (_, area) =
            ui.scroll()
                .fill()
                .gap(12)
                .scrollbar_gutter()
                .children_with_response(|ui| {
                    let period = if self.view.days == 0 {
                        "全部时间".to_owned()
                    } else {
                        format!("近 {} 天", self.view.days)
                    };
                    ui.text(format!(
                        "{period}  ·  当前筛选 {} 条发言  ·  只统计能关联到上文的对他人回复",
                        h.matched
                    ))
                    .text_sm()
                    .muted()
                    .w_fill();
                    for (heading, counts) in [
                        ("常回复的用户 · 前 10 位", &data.contacts[..]),
                        ("每月发言", &data.months[..]),
                    ] {
                        ui.text(heading).font_semibold().text_size(16);
                        if counts.is_empty() {
                            ui.text("暂无记录").muted();
                        }
                        let high = counts.iter().map(|v| v.count).max().unwrap_or(1);
                        for bucket in counts {
                            let label = &bucket.label;
                            let n = bucket.count;
                            ui.key((heading, label), |ui| {
                                ui.row().w_fill().gap(10).items_center().children(|ui| {
                                    ui.text(label).w_fill().truncate().tooltip(label);
                                    let theme = ui.theme();
                                    ui.column().w(120).h(7).bg(theme.muted).rounded(3).children(
                                        |ui| {
                                            ui.column()
                                                .w((120 * n / high).max(2) as i32)
                                                .h(7)
                                                .bg(theme.accent)
                                                .rounded(3)
                                                .children(|_| {});
                                        },
                                    );
                                    ui.text(format!("{n} 条")).w(66);
                                    if ui.button("示例讨论").link().small().clicked() {
                                        *link = Some(Link::Evidence(
                                            bucket.bv.clone(),
                                            bucket.id.clone(),
                                            bucket.root.clone(),
                                        ));
                                    }
                                })
                            });
                        }
                    }
                });
        self.view.position.track(ui, &area);
    }

    pub(super) fn filter_videos(&mut self) {
        let Some(h) = self.history.as_ref() else {
            return;
        };
        let term = self.view.video_search.trim().to_lowercase();
        self.video_matches = h
            .summary
            .videos
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                (term.is_empty()
                    || v.title.to_lowercase().contains(&term)
                    || v.bv.to_lowercase().contains(&term))
                .then_some(i)
            })
            .collect();
        self.view.video_page = self
            .view
            .video_page
            .min(self.video_matches.len().saturating_sub(1) / VIDEO_PAGE);
    }
    fn sidebar(&mut self, ui: &mut Ui<'_>) -> Option<String> {
        let t = ui.theme();
        let mut pick = None;
        ui.row().w_fill().p(6).gap(8).items_center().children(|ui| {
            ui.icon(Icon::Video).size(17).text_color(t.accent);
            ui.text("参与评论的视频").font_semibold().text_size(16);
        });
        if ui
            .text_input(&mut self.view.video_search)
            .w_fill()
            .icon(Icon::Search)
            .placeholder("按标题或 BV 号查找")
            .aria_label("查找参与视频")
            .changed()
        {
            self.view.video_page = 0;
            self.filter_videos();
        }
        let Some(h) = &self.history else {
            return None;
        };
        if video(
            ui,
            "全部视频",
            "",
            h.summary.user.total,
            self.view.bv.is_empty(),
        ) {
            pick = Some(String::new());
        }
        ui.separator();
        let page = self.view.video_page;
        ui.key((page, &self.view.video_search), |ui| {
            ui.scroll().fill().gap(5).children(|ui| {
                if self.video_matches.is_empty() {
                    ui.text("没有匹配的视频").muted();
                }
                for &i in self
                    .video_matches
                    .iter()
                    .skip(page * VIDEO_PAGE)
                    .take(VIDEO_PAGE)
                {
                    let v = &h.summary.videos[i];
                    if ui.key(&v.bv, |ui| {
                        video(ui, &v.title, &v.bv, v.count, self.view.bv == v.bv)
                    }) {
                        pick = Some(v.bv.clone());
                    }
                }
            });
        });
        let pages = self.video_matches.len().div_ceil(VIDEO_PAGE);
        if pages > 1 {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                if ui
                    .button("上一页")
                    .small()
                    .outline()
                    .disabled(page == 0)
                    .clicked()
                {
                    self.view.video_page -= 1;
                }
                ui.spacer();
                ui.text(format!("{} / {pages}", page + 1)).text_sm();
                ui.spacer();
                if ui
                    .button("下一页")
                    .small()
                    .outline()
                    .disabled(page + 1 >= pages)
                    .clicked()
                {
                    self.view.video_page += 1;
                }
            });
        }
        pick
    }
    fn toolbar(&mut self, ui: &mut Ui<'_>, db: &Store, storage: &Storage, mut changed: bool) {
        let mut switch = false;
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            switch = ui
                .tabs(
                    &mut self.view.insight,
                    &[(false, "发言记录"), (true, "互动与时间线")],
                )
                .line()
                .changed();
            ui.spacer();
            if let Some(job) = &self.export {
                ui.spinner();
                ui.text("离开详情将取消").muted().text_sm();
                if ui.button("取消导出").small().outline().clicked() {
                    job.cancel();
                }
            } else if ui
                .button("导出 CSV")
                .small()
                .outline()
                .tooltip("将当前筛选的全部发言按当前顺序导出，包含昵称、UID 和正文")
                .disabled(
                    changed
                        || self.pending.is_some()
                        || !self.error.is_empty()
                        || self.history.as_ref().is_none_or(|h| h.matched == 0),
                )
                .clicked()
            {
                self.notice.clear();
                self.export = Some(Export::history(db, self.scope.clone(), storage.exports()));
            }
        });
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            changed |= ui
                .text_input(&mut self.view.search)
                .icon(Icon::Search)
                .placeholder("搜索发言正文")
                .aria_label("搜索发言")
                .w_fill()
                .changed();
            changed |= ui
                .select(
                    &mut self.view.order,
                    &[
                        (0u8, "最新发布"),
                        (1, "最早发布"),
                        (2, "获赞最多"),
                        (3, "按视频分组"),
                    ],
                )
                .aria_label("发言排序")
                .w(125)
                .changed();
        });
        if !self.view.bv.is_empty() {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text("当前视频").text_sm().muted();
                let bv = &self.view.bv;
                let title = self
                    .history
                    .as_ref()
                    .and_then(|h| h.summary.videos.iter().find(|v| v.bv == *bv))
                    .map_or(bv.as_str(), |v| v.title.as_str());
                ui.row()
                    .w_fill()
                    .children(|ui| video_link(ui, title, bv, 14));
                if ui.button("查看全部视频").small().ghost().clicked() {
                    self.view.bv.clear();
                    changed = true;
                }
            });
        }
        if !self.notice.is_empty() {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.text(&self.notice)
                    .w_fill()
                    .text_sm()
                    .truncate()
                    .tooltip(&self.notice);
                if ui.button("复制").small().ghost().clicked() {
                    ui.copy_text(&self.notice);
                }
                if ui.button("关闭").small().ghost().clicked() {
                    self.notice.clear();
                }
            });
        }
        if changed || switch {
            if changed {
                self.view.page = 0;
                self.jump.clear();
            }
            self.view.position = Position::default();
            self.request(db);
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        images: &mut images::Images,
        storage: &Storage,
        link: &mut Option<Link>,
    ) {
        let t = ui.theme();
        let side = (ui.window_size().0 * 0.27).clamp(244., 370.);
        ui.row().fill().p(18).gap(16).children(|ui| {
            let mut pick = None;
            ui.column()
                .w(side)
                .h_fill()
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .p(12)
                .gap(10)
                .children(|ui| {
                    pick = self.sidebar(ui);
                });
            let changed = pick.as_ref().is_some_and(|bv| *bv != self.view.bv);
            if let Some(bv) = pick {
                self.view.bv = bv;
            }
            ui.column()
                .fill()
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .px(18)
                .py(12)
                .gap(8)
                .children(|ui| {
                    self.toolbar(ui, db, storage, changed);
                    ui.separator();
                    if self.pending.is_some() {
                        ui.row().w_fill().items_center().gap(12).children(|ui| {
                            ui.spinner();
                            ui.text(if self.view.insight {
                                "正在统计互动…"
                            } else {
                                "正在查询发言…"
                            })
                            .muted();
                            if ui.button("取消查询").outline().small().clicked() {
                                self.pager.cancel();
                                self.pending = None;
                                self.error = "已取消查询".into();
                            }
                        });
                    } else if !self.error.is_empty() {
                        ui.row().w_fill().gap(10).items_center().children(|ui| {
                            ui.text(&self.error).w_fill().text_color(t.danger);
                            if ui.button("重试查询").outline().clicked() {
                                self.request(db);
                            }
                        });
                    } else if self.view.insight {
                        self.insights(ui, link);
                    } else {
                        self.comments(ui, db, images, link);
                    }
                });
        });
        if self.pending.is_some() || self.export.is_some() {
            ui.request_repaint_after(Duration::from_millis(35));
        }
    }
    fn comments(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        images: &mut images::Images,
        link: &mut Option<Link>,
    ) {
        let Some(h) = &self.history else {
            return;
        };
        ui.key(
            (
                &self.view.bv,
                self.view.page,
                self.view.order,
                &self.view.search,
            ),
            |ui| {
                let (_, area) = ui
                    .scroll()
                    .fill()
                    .scrollbar_gutter()
                    .children_with_response(|ui| {
                        let mut last = None;
                        if h.matched == 0 {
                            ui.text("没有匹配的发言").muted();
                        }
                        for (idx, row) in h.rows.iter().enumerate() {
                            let opened = self.quote.as_ref().filter(|(i, _)| *i == idx);
                            let header = last != Some(&row.bv)
                                || (self.view.order != 3 && self.view.bv.is_empty());
                            last = Some(&row.bv);
                            let toggle = ui.key((&row.bv, &row.item.id), |ui| {
                                comment(ui, images, row, opened.map(|(_, r)| r), header, link)
                            });
                            if toggle {
                                self.quote = opened
                                    .is_none()
                                    .then(|| (idx, backend::services::comments::parent(db, row)));
                            }
                            ui.separator();
                        }
                    });
                self.view.position.track(ui, &area);
            },
        );
        pager(ui, &mut self.view.page, h.matched, "条评论", &mut self.jump);
        if self.view.page != h.page {
            self.view.position = Default::default();
            self.request(db);
            ui.request_repaint_after(Duration::ZERO);
        }
    }
}
fn video(ui: &mut Ui<'_>, title: &str, bv: &str, count: usize, active: bool) -> bool {
    let t = ui.theme();
    let bg = if active {
        layout::highlight(t)
    } else {
        t.surface
    };
    let (_, hit) = ui
        .row()
        .w_fill()
        .p(10)
        .gap(8)
        .rounded(8)
        .items_center()
        .bg(bg)
        .hover(|s| s.bg(if active { bg } else { t.muted }))
        .children_with_response(|ui| {
            ui.column().w_fill().gap(5).children(|ui| {
                if bv.is_empty() {
                    ui.text(title).font_semibold().text_color(if active {
                        t.accent
                    } else {
                        t.foreground
                    });
                } else {
                    video_link(ui, title, bv, 14);
                    ui.text(bv).text_sm().muted();
                }
            });
            ui.text(format!("{count} 条")).text_sm().muted();
        });
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked()
}

fn comment(
    ui: &mut Ui<'_>,
    images: &mut images::Images,
    row: &Row,
    quote: Option<&anyhow::Result<Option<Row>>>,
    header: bool,
    link: &mut Option<Link>,
) -> bool {
    let t = ui.theme();
    let c = &row.item;
    let mut toggle = false;
    ui.column().w_fill().py(14).gap(9).children(|ui| {
        if header {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.icon(Icon::Play).size(15).text_color(t.accent);
                video_link(ui, &row.title, &row.bv, 14);
                if ui
                    .button("复制视频链接")
                    .small()
                    .ghost()
                    .icon(Icon::Link)
                    .icon_only()
                    .tooltip("复制视频链接")
                    .clicked()
                {
                    ui.copy_text(row.url());
                }
            });
        }
        images.message(ui, &c.media, &c.body, images::Message::Main);
        images.show(ui, &c.media, true);
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            ui.badge(row.kind());
            ui.text(stamp(&c.time)).text_sm().muted();
            ui.icon(Icon::ThumbsUp)
                .size(14)
                .text_color(t.muted_foreground);
            ui.text(c.likes).text_sm().muted();
            ui.spacer();
            if ui.button("查看原讨论").small().link().clicked() {
                *link = Some(Link::Evidence(row.bv.clone(), c.id.clone(), c.root.clone()));
            }
            if !c.root.is_empty() {
                toggle = ui
                    .button(if quote.is_some() {
                        "收起上文"
                    } else {
                        "查看上文"
                    })
                    .ghost()
                    .small()
                    .clicked();
            }
            if ui
                .button("复制正文")
                .small()
                .ghost()
                .icon(Icon::Copy)
                .icon_only()
                .tooltip("复制正文")
                .clicked()
            {
                ui.copy_text(&c.body);
            }
        });
        if let Some(q) = quote {
            ui.column()
                .w_fill()
                .bg(t.muted)
                .p(12)
                .rounded(8)
                .gap(6)
                .children(|ui| match q {
                    Ok(Some(parent)) => {
                        let p = &parent.item;
                        ui.text(format!("回复 @{}", p.name))
                            .font_medium()
                            .text_color(t.accent);
                        images.message(ui, &p.media, &p.body, images::Message::Quote);
                        images.show(ui, &p.media, true);
                    }
                    Ok(None) => {
                        ui.text("被回复的评论尚未收录").muted();
                    }
                    Err(e) => {
                        ui.text(e.to_string()).text_color(t.danger);
                    }
                });
        }
    });
    toggle
}
