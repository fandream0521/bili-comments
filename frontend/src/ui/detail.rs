use super::*;
impl Library {
    pub(super) fn detail(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let Some(row) = self
            .comments_view
            .selected
            .and_then(|i| self.comments_view.rows.get(i))
        else {
            ui.heading("评论详情");
            if ui.button("关闭详情").ghost().clicked() {
                self.comments_view.show_detail = false;
            }
            ui.text("选择一条评论查看完整内容和回复关系。")
                .muted()
                .w_fill();
            return;
        };
        let c = &row.item;
        let mut by_author = false;
        let mut thread = false;
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.heading("评论详情");
                if ui
                    .button("复制正文")
                    .small()
                    .ghost()
                    .icon(Icon::Copy)
                    .clicked()
                {
                    ui.copy_text(&c.body);
                }
                if ui
                    .button("关闭详情")
                    .icon(Icon::Close)
                    .icon_only()
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.comments_view.show_detail = false;
                }
            });
        ui.separator();
        ui.scroll().fill().gap(14).children(|ui| {
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.avatar(&c.name)
                    .size(40)
                    .bg(theme.muted)
                    .text_color(theme.accent);
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(&c.name)
                        .font_semibold()
                        .text_size(16)
                        .w_fill()
                        .truncate();
                    ui.text(format!("UID  {}", c.uid))
                        .muted()
                        .text_sm()
                        .selectable();
                });
            });
            ui.row().gap(7).items_center().children(|ui| {
                ui.icon(Icon::Clock).size(14).text_color(theme.accent);
                ui.text(&c.time).muted().text_sm();
                ui.spacer();
                ui.icon(Icon::ThumbsUp).size(14);
                ui.text(c.likes).muted().text_sm();
            });
            if !c.root.is_empty() {
                ui.column()
                    .w_fill()
                    .p(11)
                    .bg(theme.background)
                    .rounded_md()
                    .gap(6)
                    .children(|ui| {
                        if let Some(p) = &self.comments_view.parent {
                            ui.text(format!("回复 @{}", p.item.name))
                                .font_medium()
                                .text_color(theme.accent)
                                .truncate()
                                .w_fill();
                            self.images.message(
                                ui,
                                &p.item.media,
                                &p.item.body,
                                images::Message::Quote,
                            );
                            self.images.show(ui, &p.item.media, true);
                        } else {
                            ui.text("被回复的评论尚未收录").muted();
                        }
                    });
            }
            self.images
                .message(ui, &c.media, &c.body, images::Message::Detail);
            self.images.show(ui, &c.media, false);
            if ui
                .button("查证与回复草稿")
                .icon(Icon::Layers)
                .outline()
                .w_fill()
                .clicked()
            {
                self.nav.link = Some(Link::Draft(row.bv.clone(), c.id.clone()));
            }
            ui.separator();
            ui.text("来源视频").muted().text_sm();
            video_link(ui, &row.title, &row.bv, 14);
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(&row.bv).text_sm().muted().selectable();
                    if ui
                        .button("复制链接")
                        .ghost()
                        .small()
                        .icon(Icon::Link)
                        .clicked()
                    {
                        ui.copy_text(row.url());
                    }
                });
            if ui.button("查看版本与采集来源").outline().w_fill().clicked() {
                self.ledger.open(row.bv.clone(), c.id.clone(), 0);
            }
            ui.text(format!("评论 ID    {}", c.id))
                .text_sm()
                .muted()
                .selectable();
            if !c.root.is_empty() {
                ui.text(format!("主评论 ID    {}", c.root))
                    .text_sm()
                    .muted()
                    .selectable();
                ui.text(format!("直接回复 ID    {}", c.parent))
                    .text_sm()
                    .muted()
                    .selectable();
            }
        });
        ui.row().w_fill().gap(8).children(|ui| {
            by_author = ui
                .button("跨视频查此人")
                .outline()
                .w_fill()
                .disabled(c.uid.is_empty())
                .clicked();
            thread = ui.button("查看讨论").outline().w_fill().clicked();
        });
        if by_author {
            self.nav.link = Some(Link::Author(
                c.uid.clone(),
                String::new(),
                self.comments_view.filters.days,
            ));
        }
        if thread {
            self.nav.link = Some(Link::Thread(
                row.bv.clone(),
                if c.root.is_empty() {
                    c.id.clone()
                } else {
                    c.root.clone()
                },
            ));
        }
    }
}
