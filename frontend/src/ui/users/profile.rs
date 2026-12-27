use super::*;
impl Profile {
    fn insights(&mut self, ui: &mut Ui<'_>, link: &mut Option<Link>) {
        let (_, area) =
            ui.scroll()
                .fill()
                .gap(12)
                .scrollbar_gutter()
                .children_with_response(|ui| {
                    let period = if self.days == 0 {
                        "全部时间".to_owned()
                    } else {
                        format!("近 {} 天", self.days)
                    };
                    ui.text(format!(
                        "{period}  ·  当前筛选 {} 条发言  ·  只统计能关联到上文的对他人回复",
                        self.history.visible.len()
                    ))
                    .text_sm()
                    .muted()
                    .w_fill();
                    for (heading, counts) in [
                        (
                            "常回复的用户 · 前 10 位",
                            &self.history.contacts[..self.history.contacts.len().min(10)],
                        ),
                        ("每月发言", &self.history.months[..]),
                    ] {
                        ui.text(heading).font_semibold().text_size(16);
                        if counts.is_empty() {
                            ui.text("暂无记录").muted();
                        }
                        let high = counts.iter().map(|v| v.1).max().unwrap_or(1);
                        for (label, n, i) in counts {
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
                                        let r = &self.history.rows[*i];
                                        *link = Some(Link::Evidence(
                                            r.bv.clone(),
                                            r.item.id.clone(),
                                            r.item.root.clone(),
                                        ));
                                    }
                                })
                            });
                        }
                    }
                });
        self.position.track(ui, &area);
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        images: &mut images::Images,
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
                    ui.row().w_fill().p(6).gap(8).items_center().children(|ui| {
                        ui.icon(Icon::Video).size(17).text_color(t.accent);
                        ui.text("参与评论的视频").font_semibold().text_size(16);
                    });
                    if video(
                        ui,
                        "全部视频",
                        "",
                        self.history.rows.len(),
                        self.bv.is_empty(),
                    ) {
                        pick = Some(String::new());
                    }
                    ui.separator();
                    ui.scroll().fill().gap(5).children(|ui| {
                        for v in &self.history.videos {
                            if ui.key(&v.bv, |ui| {
                                video(ui, &v.title, &v.bv, v.count, self.bv == v.bv)
                            }) {
                                pick = Some(v.bv.clone());
                            }
                        }
                    });
                });
            if let Some(bv) = pick {
                self.bv = bv;
                self.page = 0;
                self.filter();
            }
            ui.column()
                .fill()
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .px(18)
                .py(12)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .pb(10)
                        .items_center()
                        .gap(10)
                        .children(|ui| {
                            if ui
                                .tabs(
                                    &mut self.insight,
                                    &[(false, "发言记录"), (true, "互动与时间线")],
                                )
                                .line()
                                .changed()
                            {
                                self.position = Default::default();
                            }
                            if ui
                                .text_input(&mut self.search)
                                .icon(Icon::Search)
                                .placeholder("搜索发言")
                                .aria_label("搜索发言")
                                .w_fill()
                                .changed()
                            {
                                self.page = 0;
                                self.filter();
                            }
                            if ui
                                .select(
                                    &mut self.order,
                                    &[
                                        (0u8, "最新发布"),
                                        (1, "最早发布"),
                                        (2, "获赞最多"),
                                        (3, "按视频分组"),
                                    ],
                                )
                                .aria_label("发言排序")
                                .w(125)
                                .changed()
                            {
                                self.page = 0;
                                self.filter();
                            }
                        });
                    ui.separator();
                    if self.insight {
                        self.insights(ui, link);
                        return;
                    }
                    ui.key((&self.bv, self.page, self.order, &self.search), |ui| {
                        let (_, area) = ui
                            .scroll()
                            .fill()
                            .scrollbar_gutter()
                            .children_with_response(|ui| {
                                let mut last = None;
                                if self.history.visible.is_empty() {
                                    ui.text("没有匹配的发言").muted();
                                }
                                for &idx in self
                                    .history
                                    .visible
                                    .iter()
                                    .skip(self.page * PAGE)
                                    .take(PAGE)
                                {
                                    let row = &self.history.rows[idx];
                                    let opened = self.quote.as_ref().filter(|(i, _)| *i == idx);
                                    let toggle = ui.key((&row.bv, &row.item.id), |ui| {
                                        let header = last != Some(&row.bv)
                                            || (self.order != 3 && self.bv.is_empty());
                                        last = Some(&row.bv);
                                        comment(
                                            ui,
                                            images,
                                            row,
                                            opened.map(|(_, r)| r),
                                            header,
                                            link,
                                        )
                                    });
                                    if toggle {
                                        let c = &row.item;
                                        let target = if c.parent.is_empty() {
                                            &c.root
                                        } else {
                                            &c.parent
                                        };
                                        self.quote = opened
                                            .is_none()
                                            .then(|| (idx, db.find(&row.bv, target)));
                                    }
                                    ui.separator();
                                }
                            });
                        self.position.track(ui, &area);
                    });
                    pager(ui, &mut self.page, self.history.visible.len(), "条评论");
                });
        });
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
                *link = Some(Link::Thread(
                    row.bv.clone(),
                    if c.root.is_empty() {
                        c.id.clone()
                    } else {
                        c.root.clone()
                    },
                ));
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
