use super::*;
fn bar(ui: &mut Ui<'_>, n: usize, max: usize, ink: Color) {
    let bg = ui.theme().muted;
    ui.canvas(Sizing::FILL, 9)
        .pointer_events_none()
        .aria_label(format!("{n}"))
        .paint(|p| {
            let (w, h) = p.size();
            if w <= 0. || h <= 0. {
                return;
            }
            p.rounded(Rect::new(0., 0., w, h), h / 2., bg);
            if max > 0 && n > 0 {
                p.rounded(
                    Rect::new(0., 0., w * (n as f32 / max as f32), h),
                    h / 2.,
                    ink,
                );
            }
        });
}

pub(super) fn frequency(ui: &mut Ui<'_>, data: &Stats) {
    let t = ui.theme();
    ui.row().w_fill().items_center().gap(10).children(|ui| {
        title(ui, "发言频次");
        ui.spacer();
        tag(ui, violet(t), "用户占比");
        tag(ui, t.accent, "发言占比");
    });
    let c = data.counts;
    let identified = c.posts - data.unknown;
    if c.users == 0 {
        ui.text("没有有效 UID").muted();
        return;
    }
    ui.column()
        .w_fill()
        .h_fill()
        .justify_between()
        .children(|ui| {
            for (label, group) in ["1 条", "2–4 条", "5–9 条", "10 条以上"]
                .into_iter()
                .zip(data.frequency)
            {
                ui.row().w_fill().gap(9).items_center().children(|ui| {
                    ui.text(label).w(63).text_sm();
                    ui.column().w_fill().gap(4).children(|ui| {
                        bar(ui, group.users, c.users, violet(t));
                        bar(ui, group.posts, identified, t.accent);
                    });
                    let details = format!("{} 人，贡献 {} 条评论", group.users, group.posts);
                    ui.column().w(52).gap(1).children(|ui| {
                        ui.text(pct(group.users, c.users))
                            .text_sm()
                            .text_color(violet(t))
                            .tooltip(&details);
                        ui.text(pct(group.posts, identified))
                            .text_sm()
                            .text_color(t.accent)
                            .tooltip(&details);
                    });
                });
            }
        });
    let frequent = data.frequency[3];
    note(
        ui,
        if frequent.users > 0 {
            format!(
                "{} 人发言至少 10 次，合计 {} 条",
                number(frequent.users),
                number(frequent.posts)
            )
        } else {
            format!("{} 人只发言一次", number(data.frequency[0].users))
        },
    );
}

pub(super) fn depth(ui: &mut Ui<'_>, data: &Stats) {
    let t = ui.theme();
    let roots = data.counts.roots();
    title(ui, "讨论深度");
    if roots == 0 {
        ui.text("此范围内没有主评论").muted();
        return;
    }
    let answered = roots - data.depth[0];
    ui.row().w_fill().items_center().gap(10).children(|ui| {
        ui.text(pct(answered, roots))
            .font_bold()
            .text_size(24)
            .text_color(t.accent);
        ui.text("的主评论收到回复").muted().text_sm();
    });
    ui.column()
        .h_fill()
        .w_fill()
        .justify_between()
        .children(|ui| {
            for (label, n) in ["没有回复", "1–4 条回复", "5–9 条回复", "10 条及以上"]
                .into_iter()
                .zip(data.depth)
            {
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    ui.text(label).text_sm().w(78);
                    bar(ui, n, roots, t.accent);
                    ui.text(format!("{} 条", number(n)))
                        .text_sm()
                        .w(68)
                        .tooltip(pct(n, roots));
                });
            }
        });
    note(ui, "仅计算所选范围内的主评论及其同期回复".into());
}

fn metric(c: Counts, key: u8) -> usize {
    match key {
        1 => c.users,
        2 => c.replies,
        3 => c.likes,
        _ => c.posts,
    }
}

pub(super) fn rank_row(
    ui: &mut Ui<'_>,
    index: usize,
    label: &str,
    bv: Option<&str>,
    n: usize,
    max: usize,
) -> bool {
    let t = ui.theme();
    let width = (ui.window_size().0 * 0.2).clamp(158., 530.);
    let (_, hit) = ui
        .row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(9)
        .px(6)
        .rounded(6)
        .hover(|s| s.bg(layout::highlight(t)))
        .children_with_response(|ui| {
            ui.text(format!("{:02}", index + 1)).text_sm().muted();
            if let Some(bv) = bv {
                ui.column()
                    .w(width)
                    .children(|ui| video_link(ui, label, bv, 12));
            } else {
                ui.text(label).w(width).truncate().tooltip(label).text_sm();
            }
            bar(ui, n, max, teal(t));
            ui.text(number(n)).w(55).text_sm().font_semibold();
            ui.icon(Icon::ChevronRight)
                .size(14)
                .text_color(t.muted_foreground);
        });
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked()
}
pub(super) fn ranking(
    ui: &mut Ui<'_>,
    data: &Stats,
    videos: &[Video],
    choice: &mut u8,
) -> Option<String> {
    ui.row().w_fill().items_center().children(|ui| {
        title(ui, "视频对比");
        ui.spacer();
        ui.select(
            choice,
            &[
                (0u8, "评论数"),
                (1, "参与用户"),
                (2, "楼中楼"),
                (3, "评论获赞"),
            ],
        )
        .aria_label("视频对比指标")
        .small()
        .w(116);
    });
    let mut ranked: Vec<_> = videos
        .iter()
        .map(|v| {
            (
                v,
                metric(data.videos.get(&v.bv).copied().unwrap_or_default(), *choice),
            )
        })
        .collect();
    ranked.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let max = ranked.first().map_or(0, |v| v.1);
    let mut pick = None;
    ui.key(*choice, |ui| {
        ui.scroll().fill().scrollbar_gutter().gap(2).children(|ui| {
            for (i, (v, n)) in ranked.iter().enumerate() {
                if ui.key(&v.bv, |ui| rank_row(ui, i, &v.title, Some(&v.bv), *n, max)) {
                    pick = Some(v.bv.clone());
                }
            }
        });
    });
    note(ui, "点击标题打开视频，点击条形图查看该视频的统计".into());
    pick
}

pub(super) fn discussions(ui: &mut Ui<'_>, data: &Stats) -> Option<String> {
    title(ui, "回复最多的讨论");
    let mut pick = None;
    if let Some((_, _, max)) = data.threads.first() {
        ui.column().w_fill().h_fill().gap(2).children(|ui| {
            for (i, (id, body, n)) in data.threads.iter().enumerate() {
                if ui.key(id, |ui| rank_row(ui, i, body, None, *n, *max)) {
                    pick = Some(id.clone());
                }
            }
        });
        note(ui, "按同期回复数排列，点击查看已收录的完整讨论".into());
    } else {
        ui.text("没有在所选时间内收到回复的主评论").muted();
    }
    pick
}
