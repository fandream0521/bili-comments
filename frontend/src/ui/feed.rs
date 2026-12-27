use super::*;
use backend::threads::{Feed, Key, PAGE_SIZE};
use std::collections::HashSet;

pub(super) fn avatar(ui: &mut Ui<'_>, uid: &str, name: &str, size: i32) {
    let palette = [
        (0xd7effd, 0x247cad),
        (0xffe6ef, 0xce547c),
        (0xeae5ff, 0x775db9),
        (0xffedd4, 0xbc7021),
        (0xdaf5ef, 0x178575),
        (0xdfe7ff, 0x536dc0),
    ];
    let n = uid
        .bytes()
        .fold(0usize, |h, b| (h * 31 + b as usize) % palette.len());
    let (bg, fg) = palette[n];
    let theme = ui.theme();
    let (bg, fg) = if theme.is_dark() {
        (theme.surface.mix(Color::hex(fg), 0.33), Color::hex(bg))
    } else {
        (Color::hex(bg), Color::hex(fg).mix(theme.foreground, 0.18))
    };
    ui.avatar(name).size(size).bg(bg).text_color(fg);
}

// A reply may already carry Bilibili's visible prefix. Remove it only for display
// when it matches the verified parent. Copy and CSV export keep the raw text.
fn body_without_prefix<'a>(body: &'a str, name: &str) -> &'a str {
    let prefix = format!("回复 @{name}");
    if let Some(rest) = body.strip_prefix(&prefix)
        && let Some(s) = rest.trim_start().strip_prefix([':', '：'])
    {
        return s.trim_start();
    }
    body
}

fn paragraph(
    ui: &mut Ui<'_>,
    images: &mut images::Images,
    r: &Row,
    target: Option<&String>,
    expanded: &mut HashSet<Key>,
) -> bool {
    let sub = !r.item.root.is_empty();
    let key = (r.bv.clone(), r.item.id.clone());
    let full = expanded.contains(&key);
    let body = target.map_or(r.item.body.as_str(), |name| {
        body_without_prefix(&r.item.body, name)
    });
    let cap = if sub { 112 } else { 220 };
    let limit = if sub { 3 } else { 5 };
    let split = body
        .char_indices()
        .nth(cap)
        .map(|(i, _)| i)
        .unwrap_or(body.len())
        .min(
            body.match_indices('\n')
                .nth(limit - 1)
                .map(|(i, _)| i)
                .unwrap_or(body.len()),
        );
    let long = split < body.len();
    let display = if full || !long {
        std::borrow::Cow::Borrowed(body)
    } else {
        let mut end = split;
        for e in &r.item.media.emotes {
            if let Some((start, _)) = body
                .match_indices(&e.name)
                .find(|(i, _)| *i < split && *i + e.name.len() > split)
            {
                end = start;
                break;
            }
        }
        std::borrow::Cow::Owned(format!("{}…", &body[..end]))
    };
    let style = if sub {
        images::Message::Reply(&r.item.name, target.map(String::as_str))
    } else {
        images::Message::Main
    };
    let author = images.message(ui, &r.item.media, &display, style);
    if long
        && ui
            .button(if full { "收起正文" } else { "展开全文" })
            .small()
            .link()
            .clicked()
    {
        if full {
            expanded.remove(&key);
        } else {
            expanded.insert(key);
        }
    }
    author
}
struct FoldControl<'a> {
    count: usize,
    shown: usize,
    key: &'a Key,
    folds: &'a mut backend::threads::Folds,
}
fn meta(ui: &mut Ui<'_>, r: &Row, control: Option<FoldControl<'_>>) -> bool {
    ui.row().w_fill().items_center().gap(6).children(|ui| {
        let theme = ui.theme();
        let c = &r.item;
        ui.text(c.time.get(..16).unwrap_or(&c.time))
            .text_color(theme.muted_foreground)
            .text_sm();
        ui.column().w(7).children(|_| {});
        ui.icon(Icon::ThumbsUp)
            .size(14)
            .text_color(theme.muted_foreground);
        ui.text(c.likes)
            .text_color(theme.muted_foreground)
            .text_sm();
        if let Some(control) = control.filter(|v| v.count > 0) {
            let collapsed = control.shown == 0;
            let label = if collapsed {
                format!("展开 {} 条回复", control.count)
            } else {
                format!("{} 条回复", control.count)
            };
            if ui
                .button(label)
                .small()
                .ghost()
                .icon(Icon::MessageCircle)
                .icon_end(if collapsed {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronUp
                })
                .tooltip(if collapsed {
                    "展开全部回复"
                } else {
                    "收起此讨论的回复"
                })
                .clicked()
            {
                control.folds.set(control.key, collapsed);
            }
        }
        ui.spacer();
        if ui
            .button("复制正文")
            .icon(Icon::Copy)
            .icon_only()
            .small()
            .ghost()
            .tooltip("复制正文")
            .clicked()
        {
            ui.copy_text(&c.body);
        }
        ui.button("详情")
            .icon_end(Icon::ChevronRight)
            .small()
            .ghost()
            .clicked()
    })
}
enum ThreadItem<'a> {
    Root(FoldControl<'a>),
    Reply(Option<&'a String>),
}
fn render_item(
    ui: &mut Ui<'_>,
    images: &mut images::Images,
    row: &Row,
    kind: ThreadItem<'_>,
    full: &mut HashSet<Key>,
    all_videos: bool,
    author: &mut Option<String>,
) -> bool {
    let (target, control) = match kind {
        ThreadItem::Root(control) => (None, Some(control)),
        ThreadItem::Reply(target) => (target, None),
    };
    let sub = !row.item.root.is_empty();
    ui.row()
        .w_fill()
        .items_start()
        .gap(if sub { 10 } else { 14 })
        .children(|ui| {
            let (_, hit) = ui.column().children_with_response(|ui| {
                avatar(ui, &row.item.uid, &row.item.name, if sub { 28 } else { 44 })
            });
            if hit.hovered() {
                ui.set_cursor(cpui::CursorIcon::Pointer);
            }
            if hit.clicked() {
                *author = Some(row.item.uid.clone());
            }
            ui.column()
                .w_fill()
                .gap(if sub { 3 } else { 6 })
                .children(|ui| {
                    if !sub || all_videos {
                        ui.row().w_fill().items_center().gap(9).children(|ui| {
                            if !sub
                                && ui
                                    .rich_text(|r| {
                                        r.link(&row.item.name, ()).font_bold();
                                    })
                                    .text_size(15)
                                    .truncate()
                                    .tooltip("查看该用户的发言")
                                    .clicked_key()
                                    .is_some()
                            {
                                *author = Some(row.item.uid.clone());
                            }
                            if all_videos {
                                ui.text("来自").text_sm().muted();
                                video_link(ui, &row.title, &row.bv, 12);
                            }
                        });
                    }
                    if paragraph(ui, images, row, target, full) {
                        *author = Some(row.item.uid.clone());
                    }
                    images.show(ui, &row.item.media, sub);
                    meta(ui, row, control)
                })
        })
}
fn render_threads(
    ui: &mut Ui<'_>,
    images: &mut images::Images,
    rows: &[Row],
    feed: &mut Feed,
    all_videos: bool,
    author: &mut Option<String>,
) -> Option<usize> {
    let theme = ui.theme();
    let mut picked = None;
    for group in &feed.groups {
        let count = group.replies.len();
        let requested = if group.main.is_none() {
            count
        } else {
            feed.folds.visible(&group.key, count)
        };
        let shown = requested.min(feed.folds.limit(&group.key));
        ui.key(&group.key, |ui| {
            ui.column().w_fill().py(17).gap(7).children(|ui| {
                if let Some(i) = group.main {
                    let control = FoldControl {
                        count,
                        shown,
                        key: &group.key,
                        folds: &mut feed.folds,
                    };
                    if render_item(
                        ui,
                        images,
                        &rows[i],
                        ThreadItem::Root(control),
                        &mut feed.full_text,
                        all_videos,
                        author,
                    ) {
                        picked = Some(i);
                    }
                } else {
                    ui.row().w_fill().gap(7).items_center().children(|ui| {
                        ui.icon(Icon::MessageCircle)
                            .size(15)
                            .text_color(theme.accent);
                        ui.text(format!("楼中楼  ·  主评论 {}", group.key.1))
                            .text_sm()
                            .muted();
                    });
                }
                if shown == 0 {
                    return;
                }
                ui.row().w_fill().items_start().children(|ui| {
                    ui.column()
                        .w(if group.main.is_some() { 58 } else { 20 })
                        .children(|_| {});
                    ui.column().w_fill().gap(4).children(|ui| {
                        {
                            ui.column()
                                .w_fill()
                                .bg(theme.muted)
                                .rounded(10)
                                .px(16)
                                .py(12)
                                .gap(10)
                                .children(|ui| {
                                    for (pos, &i) in group.replies.iter().take(shown).enumerate() {
                                        if pos > 0 {
                                            ui.separator();
                                        }
                                        let row = &rows[i];
                                        ui.key(&row.item.id, |ui| {
                                            if render_item(
                                                ui,
                                                images,
                                                row,
                                                ThreadItem::Reply(feed.targets.get(&i)),
                                                &mut feed.full_text,
                                                all_videos && group.main.is_none(),
                                                author,
                                            ) {
                                                picked = Some(i);
                                            }
                                        });
                                    }
                                });
                        }
                        if shown < requested
                            && ui
                                .button(format!(
                                    "继续显示 {} 条 · 已显示 {shown} / {count}",
                                    (requested - shown).min(50)
                                ))
                                .small()
                                .link()
                                .clicked()
                        {
                            feed.folds.more(&group.key);
                        }
                        if group.main.is_some() && count > 2 {
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                if requested < count {
                                    let label = format!("展开更多回复 · 余 {} 条", count - shown);
                                    if ui
                                        .button(label)
                                        .link()
                                        .small()
                                        .icon_end(Icon::ChevronDown)
                                        .clicked()
                                    {
                                        feed.folds.set(&group.key, true);
                                    }
                                }
                                {
                                    if ui
                                        .button("收起回复")
                                        .ghost()
                                        .small()
                                        .icon_end(Icon::ChevronUp)
                                        .clicked()
                                    {
                                        feed.folds.set(&group.key, false);
                                    }
                                }
                            });
                        }
                    });
                });
            });
            ui.separator();
        });
    }
    picked
}
impl Library {
    pub(super) fn discussion_controls(&mut self, ui: &mut Ui<'_>) {
        let (can_open, can_close) = if self.comments_view.discussions > PAGE_SIZE {
            (true, true)
        } else {
            self.comments_view.feed.fold_controls()
        };
        if ui
            .button("全部展开")
            .icon(Icon::ChevronDown)
            .small()
            .ghost()
            .disabled(!can_open)
            .clicked()
        {
            self.comments_view.feed.folds.all(true);
        }
        if ui
            .button("全部收起")
            .icon(Icon::ChevronUp)
            .small()
            .ghost()
            .disabled(!can_close)
            .clicked()
        {
            self.comments_view.feed.folds.all(false);
        }
        if ui
            .select(
                &mut self.comments_view.feed.order,
                &[(0u8, "最热"), (1, "最新"), (2, "回复最多")],
            )
            .aria_label("评论排序")
            .small()
            .w(104)
            .changed()
        {
            self.change_page(0);
        }
    }
    pub(super) fn comments(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        self.filters(ui);
        ui.separator();
        if self.comments_view.rows.is_empty()
            && (self.comments_view.query_failed || self.comments_view.pending.is_some())
        {
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .gap(10)
                .children(|ui| {
                    if self.comments_view.query_failed {
                        ui.text("评论查询未完成").muted();
                        if ui.button("重试查询").outline().clicked() {
                            self.change_page(self.comments_view.feed.page);
                        }
                    } else {
                        ui.spinner();
                        ui.text("正在整理讨论…").muted();
                        if ui.button("取消查询").small().ghost().clicked() {
                            self.comments_view.pager.cancel();
                            self.comments_view.pending = None;
                            self.comments_view.query_failed = true;
                        }
                    }
                });
            return;
        }
        if self.comments_view.rows.is_empty() {
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .gap(12)
                .children(|ui| {
                    ui.icon(Icon::Inbox).size(36).text_color(theme.accent);
                    ui.heading(if self.batch.running() {
                        "正在读取评论"
                    } else if self.catalog.videos.is_empty() {
                        "还没有评论"
                    } else {
                        "没有匹配的评论"
                    });
                    ui.text(if self.catalog.videos.is_empty() {
                        "在上方输入视频链接或 BV 号开始采集"
                    } else {
                        "可以调整筛选条件或重新采集"
                    })
                    .muted();
                });
            return;
        }
        let mut author = None;
        let selected = ui.key(
            (
                "feed",
                self.comments_view.feed.page,
                self.comments_view.feed.epoch,
            ),
            |ui| {
                let (picked, area) = ui
                    .scroll()
                    .fill()
                    .scrollbar_gutter()
                    .children_with_response(|ui| {
                        render_threads(
                            ui,
                            &mut self.images,
                            &self.comments_view.rows,
                            &mut self.comments_view.feed,
                            self.comments_view.filters.bv.is_empty(),
                            &mut author,
                        )
                    });
                self.comments_view.comment_position.track(ui, &area);
                picked
            },
        );
        if let Some(uid) = author {
            self.nav.link = Some(Link::Author(
                uid,
                self.comments_view.filters.bv.clone(),
                self.comments_view.filters.days,
            ));
        }
        if let Some(i) = selected {
            self.comments_view.selected = Some(i);
            self.comments_view.show_detail = true;
            self.report.open = false;
            if let Err(e) = self.update_parent() {
                self.error = e.to_string();
            }
        }
        let pages = self.comments_view.discussions.div_ceil(PAGE_SIZE);
        ui.separator();
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .py(5)
            .children(|ui| {
                ui.text(format!(
                    "{} 个讨论  ·  {} 条评论",
                    self.comments_view.discussions, self.comments_view.total
                ))
                .text_sm()
                .muted();
                ui.spacer();
                if pages > 1 {
                    if ui
                        .button("上一页")
                        .small()
                        .outline()
                        .icon(Icon::ChevronLeft)
                        .disabled(self.comments_view.feed.page == 0)
                        .clicked()
                    {
                        self.change_page(self.comments_view.feed.page - 1);
                    }
                    ui.text(format!("{} / {pages}", self.comments_view.feed.page + 1))
                        .text_sm()
                        .muted();
                    if ui
                        .button("下一页")
                        .small()
                        .outline()
                        .icon_end(Icon::ChevronRight)
                        .disabled(self.comments_view.feed.page + 1 >= pages)
                        .clicked()
                    {
                        self.change_page(self.comments_view.feed.page + 1);
                    }
                }
            });
    }
}

#[test]
fn strips_only_matching_mention() {
    assert_eq!(body_without_prefix("回复 @甲 : 你好", "甲"), "你好");
    assert_eq!(
        body_without_prefix("回复 @甲乙 : 你好", "甲"),
        "回复 @甲乙 : 你好"
    );
}
