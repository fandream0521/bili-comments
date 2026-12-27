use super::*;
pub(super) fn colors(dark: bool) -> [Color; 6] {
    (if dark {
        [0x4ccab1, 0xff8796, 0x80a5ff, 0xf2bd6e, 0xb49bea, 0x8696af]
    } else {
        [0x078375, 0xd74159, 0x4376db, 0xc5801a, 0x8258c1, 0x8391a8]
    })
    .map(Color::hex)
}
fn stacked(ui: &mut Ui<'_>, values: [usize; 6], height: i32) {
    let palette = colors(ui.theme().is_dark());
    let total = values.iter().sum::<usize>();
    let empty = ui.theme().muted;
    ui.canvas(Sizing::FILL, height)
        .pointer_events_none()
        .paint(move |p| {
            let (width, h) = p.size();
            if width <= 0. || h <= 0. {
                return;
            }
            p.rounded(Rect::new(0., 0., width, h), 3., empty);
            if total == 0 {
                return;
            }
            let mut start = 0.;
            for (i, n) in values.iter().enumerate() {
                if *n == 0 {
                    continue;
                }
                let w = width * (*n as f32) / (total as f32);
                p.rounded(Rect::new(start, 0., (w - 1.).max(1.), h), 2., palette[i]);
                start += w;
            }
        });
}
fn composition(c: Counts) -> [usize; 6] {
    [c.0[0], c.0[1], c.0[2], c.0[3], c.0[4], c.total() - c.done()]
}
fn section(ui: &mut Ui<'_>, draw: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    ui.column()
        .w_fill()
        .p(16)
        .gap(10)
        .bg(t.surface)
        .bordered()
        .rounded(12)
        .children(draw);
}
pub(super) fn charts(ui: &mut Ui<'_>, m: &Metrics, view: &mut View, link: &mut Option<Link>) {
    let t = ui.theme();
    let palette = colors(t.is_dark());
    let c = m.counts;
    let (p, n, done, total) = (c.0[0], c.0[1], c.done(), c.total());
    let job = view.id;
    ui.row().w_fill().gap(12).children(|ui| {
        for (title, num, sub, color) in [
            (
                "覆盖率",
                ratio(done, total),
                format!("已分类 {done} / {total}"),
                t.accent,
            ),
            (
                "正面占比",
                ratio(p, done),
                format!("正面 {p} / 已分类 {done}"),
                palette[0],
            ),
            (
                "负面占比",
                ratio(n, done),
                format!("负面 {n} / 已分类 {done}"),
                palette[1],
            ),
            (
                "净正面率",
                c.net(),
                format!("差值 {} / 已分类 {done}", p as i64 - n as i64),
                t.foreground,
            ),
        ] {
            ui.column()
                .w_fill()
                .gap(5)
                .p(14)
                .bg(t.surface)
                .bordered()
                .rounded(11)
                .children(|ui| {
                    ui.text(title).muted().text_sm();
                    ui.text(num).font_bold().text_size(23).text_color(color);
                    ui.text(&sub)
                        .muted()
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .tooltip(&sub);
                });
        }
    });
    section(ui, |ui| {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text("五类构成").font_bold().text_size(16);
            ui.text(format!("已分类 {done} 条 · 点击类别查看原文"))
                .text_sm()
                .muted();
            ui.spacer();
            ui.text(format!("未完成 {} 条", total - done)).font_medium();
            for (i, &name) in NAMES.iter().enumerate().take(STALE + 1).skip(PENDING) {
                if ui
                    .button(format!("{} {}", name, c.0[i]))
                    .small()
                    .outline()
                    .disabled(c.0[i] == 0)
                    .clicked()
                {
                    *link = Some(Link::Sentiment(job, Filter::category(i)));
                }
            }
        });
        let mut parts = composition(c);
        parts[5] = 0;
        stacked(ui, parts, 16);
        ui.row().w_fill().gap(6).children(|ui| {
            for i in 0..5 {
                ui.column().gap(2).w_fill().children(|ui| {
                    if ui
                        .button(format!("{}  {}", NAMES[i], c.0[i]))
                        .ghost()
                        .small()
                        .w_fill()
                        .disabled(c.0[i] == 0)
                        .clicked()
                    {
                        *link = Some(Link::Sentiment(job, Filter::category(i)));
                    }
                    ui.row().w_fill().justify_center().children(|ui| {
                        ui.text(ratio(c.0[i], done))
                            .font_bold()
                            .text_color(palette[i]);
                    });
                });
            }
        });
        ui.separator();
        ui.row().w_fill().items_center().gap(14).children(|ui| {
            ui.text(format!("仅看正负 · {} 条", p + n)).font_semibold();
            ui.text(format!("正面 {}", ratio(p, p + n)))
                .text_color(palette[0]);
            stacked(ui, [p, n, 0, 0, 0, 0], 10);
            ui.text(format!("负面 {}", ratio(n, p + n)))
                .text_color(palette[1]);
        });
    });
    section(ui, |ui| {
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            if ui
                .tabs(
                    &mut view.metric,
                    &[(0u8, "每日趋势"), (1, "分视频对比"), (2, "人工复核")],
                )
                .line()
                .changed()
            {
                view.chart_page = 0;
            }
            ui.spacer();
            let size = if view.metric == 0 {
                m.days.len()
            } else {
                m.videos.len()
            };
            let pages = size.div_ceil(20).max(1);
            view.chart_page = view.chart_page.min(pages - 1);
            if pages > 1 && view.metric != 2 {
                if ui
                    .button("上页")
                    .small()
                    .outline()
                    .disabled(view.chart_page == 0)
                    .clicked()
                {
                    view.chart_page -= 1;
                }
                ui.text(format!("{} / {pages}", view.chart_page + 1))
                    .muted();
                if ui
                    .button("下页")
                    .small()
                    .outline()
                    .disabled(view.chart_page + 1 >= pages)
                    .clicked()
                {
                    view.chart_page += 1;
                }
            }
        });
        if view.metric == 2 {
            let n: usize = m.matrix.iter().flatten().sum();
            ui.text(format!("已对照 {n} 条 · 每行是原分类，每列是人工标签。仅统计两种标签都存在的记录，不能代表全库准确率。")).muted().text_sm().w_fill();
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.text("原分类 / 人工").font_semibold().w_fill();
                for name in &NAMES[..5] {
                    ui.text(name).font_semibold().w_fill();
                }
            });
            for (i, row) in m.matrix.iter().enumerate() {
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    ui.text(NAMES[i]).w_fill().text_color(palette[i]);
                    for (j, v) in row.iter().enumerate() {
                        let color = if *v == 0 {
                            t.muted_foreground
                        } else if i == j {
                            palette[0]
                        } else {
                            palette[1]
                        };
                        ui.text(*v).w_fill().text_color(color);
                    }
                });
            }
            return;
        }
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            for (i, color) in palette.iter().enumerate() {
                ui.row().items_center().gap(4).children(|ui| {
                    ui.canvas(9, 9)
                        .paint(|p| p.rounded(Rect::new(0., 0., 9., 9.), 2., *color));
                    ui.text(if i == 5 { "未完成" } else { NAMES[i] })
                        .muted()
                        .text_sm();
                });
            }
            ui.spacer();
            ui.text("正 / 负").muted().text_sm().w(108);
            ui.text("已分类 / 总数").muted().text_sm().w(112);
        });
        let mut line = |ui: &mut Ui<'_>, label: &str, c: Counts, filter: Filter| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                let short: String = label.chars().take(12).collect();
                if ui
                    .button(short)
                    .small()
                    .outline()
                    .w(178)
                    .tooltip(label)
                    .clicked()
                {
                    *link = Some(Link::Sentiment(job, filter));
                }
                stacked(ui, composition(c), 15);
                ui.text(format!("{} / {}", c.0[0], c.0[1])).text_sm().w(108);
                ui.text(format!("{} / {}", c.done(), c.total()))
                    .text_sm()
                    .w(112);
            });
        };
        if view.metric == 0 {
            for (day, counts) in m.days.iter().rev().skip(view.chart_page * 20).take(20) {
                line(
                    ui,
                    day,
                    *counts,
                    Filter {
                        day: day.clone(),
                        ..Filter::category(ALL)
                    },
                );
            }
        } else {
            for (bv, (title, counts)) in m.videos.iter().skip(view.chart_page * 20).take(20) {
                line(
                    ui,
                    &format!("{title} · {bv}"),
                    *counts,
                    Filter {
                        video: bv.clone(),
                        ..Filter::category(ALL)
                    },
                );
            }
        }
    });
}
