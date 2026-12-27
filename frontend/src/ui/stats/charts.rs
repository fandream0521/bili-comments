use super::*;
fn center(p: &mut cpui::Painter<'_>, font: Font, x: f32, y: f32, text: &str, color: Color) {
    let left = x - p.measure(font, text) / 2.;
    p.text(font, (left, y), text, color);
}
pub(super) fn trend(ui: &mut Ui<'_>, data: &Stats, pick: &mut Option<(Date, Date)>) {
    let t = ui.theme();
    ui.row().w_fill().items_center().gap(14).children(|ui| {
        title(ui, "发言趋势");
        ui.text("点柱形查原文").text_sm().muted();
        ui.spacer();
        tag(ui, t.accent, "主评论");
        tag(ui, teal(t), "楼中楼");
    });
    let bars = &data.trend;
    if bars.is_empty() {
        ui.text("没有可用的发布时间").muted();
        return;
    }
    let max = bars
        .iter()
        .map(|v| v.counts.posts)
        .max()
        .unwrap_or(1)
        .max(1);
    let step = (max as f32 / 4.).log10().floor().max(0.);
    let base = 10usize.pow(step as u32);
    let tick = max.div_ceil(4 * base) * base;
    let ticks = max.div_ceil(tick);
    let mut hover = None;
    let pointer = ui.pointer();
    let chart = ui
        .canvas(Sizing::FILL, Sizing::FILL)
        .track_pointer()
        .aria_label("按发布时间堆叠的主评论与楼中楼柱状图")
        .paint(|p| {
            let (w, h) = p.size();
            let font = Font::ui(11.);
            let left = p.measure(font, &number(ticks * tick)) + 12.;
            let bottom = h - 21.;
            if w < left + 20. || bottom < 20. {
                return;
            }
            let scale = (bottom - 11.) / (ticks * tick) as f32;
            let spacing = (w - left - 6.) / bars.len() as f32;
            let bw = (spacing * 0.72).min(48.);
            for i in 0..=ticks {
                let y = bottom - (tick * i) as f32 * scale;
                p.line((left, y), (w - 4., y), 1., t.border);
                let label = number(i * tick);
                p.text(
                    font,
                    (left - 9. - p.measure(font, &label), y - 6.),
                    &label,
                    t.muted_foreground,
                );
            }
            let label_step = (54. / spacing).ceil() as usize;
            for (i, b) in bars.iter().enumerate() {
                let x = left + (i as f32 + 0.5) * spacing;
                let c = b.counts;
                let top = bottom - c.posts as f32 * scale;
                let y = bottom - c.roots() as f32 * scale;
                if let Some((mx, _)) = pointer.filter(|_| p.response().hovered())
                    && (mx - p.response().rect().x - x).abs() < spacing * 0.5
                {
                    hover = Some(b);
                    p.rounded(
                        Rect::new(x - spacing * 0.5, 3., spacing, bottom - 3.),
                        4.,
                        t.accent.alpha(0.12),
                    );
                }
                if c.roots() > 0 {
                    p.rect(Rect::new(x - bw / 2., y, bw, bottom - y), t.accent);
                }
                if c.replies > 0 {
                    p.rect(Rect::new(x - bw / 2., top, bw, y - top), teal(t));
                }
                if i % label_step == 0 {
                    let label = format!("{:02}/{:02}", b.start.month(), b.start.day());
                    center(
                        p,
                        font,
                        x.min(w - 19.),
                        bottom + 6.,
                        &label,
                        t.muted_foreground,
                    );
                }
            }
        });
    if let Some(b) = hover {
        ui.set_cursor(cpui::CursorIcon::Pointer);
        if chart.clicked() {
            *pick = Some((b.start, b.end));
        }
        let label = if b.start == b.end {
            b.start.to_string()
        } else {
            format!("{} 至 {}", b.start, b.end)
        };
        let c = b.counts;
        ui.tooltip(
            &chart,
            format!(
                "{label}   共 {} 条   主评论 {}   楼中楼 {}",
                c.posts,
                c.roots(),
                c.replies
            ),
        );
    }
    if let Some((day, n)) = data.peak {
        let span = bars[0].start.days_until(bars[0].end) + 1;
        let interval = if span == 1 {
            "每天一柱".into()
        } else {
            format!("每 {span} 天一柱")
        };
        note(
            ui,
            format!(
                "单日峰值  {day}  ·  {} 条，占全部发言的 {}    ·    {interval}",
                number(n),
                pct(n, data.counts.posts)
            ),
        );
    }
}

pub(super) fn structure(ui: &mut Ui<'_>, data: &Stats) {
    let t = ui.theme();
    let c = data.counts;
    title(ui, "评论构成");
    let share = pct(c.replies, c.posts);
    let size = (ui.window_size().0 * 0.123).clamp(130., 156.);
    ui.row()
        .w_fill()
        .h_fill()
        .gap(16)
        .items_center()
        .justify_center()
        .children(|ui| {
            ui.canvas(size, size)
                .aria_label(format!("楼中楼占比 {share}"))
                .paint(|p| {
                    let r = size / 2.;
                    for (start, count, ink) in
                        [(0, c.replies, teal(t)), (c.replies, c.roots(), t.accent)]
                    {
                        if count == 0 {
                            continue;
                        }
                        let mut path = Path::new();
                        let n = (count * 160).div_ceil(c.posts).max(2);
                        for i in 0..=n {
                            let angle = std::f32::consts::TAU
                                * (start as f32 + count as f32 * i as f32 / n as f32)
                                / c.posts as f32;
                            let (x, y) = (r + (r - 10.) * angle.sin(), r - (r - 10.) * angle.cos());
                            if i == 0 {
                                path.move_to(x, y);
                            } else {
                                path.line_to(x, y);
                            }
                        }
                        p.stroke_path(&path, StrokeStyle::new(16.), ink);
                    }
                    center(p, Font::ui(21.).bold(), r, r - 21., &share, t.foreground);
                    center(
                        p,
                        Font::ui(12.),
                        r,
                        r + 7.,
                        "楼中楼占比",
                        t.muted_foreground,
                    );
                });
            ui.column().gap(14).children(|ui| {
                for (label, n, ink) in [
                    ("主评论", c.roots(), t.accent),
                    ("楼中楼", c.replies, teal(t)),
                ] {
                    ui.column().gap(4).children(|ui| {
                        tag(ui, ink, label);
                        ui.text(format!("{} 条", number(n)))
                            .font_semibold()
                            .text_size(17);
                    });
                }
            });
        });
    note(
        ui,
        if data.busy_threads > 0 {
            format!(
                "{} 个讨论各有至少 10 条回复，占全部回复的 {}",
                number(data.busy_threads),
                pct(data.busy_replies, c.replies)
            )
        } else if c.replies == 0 {
            "所选范围内只有主评论".into()
        } else {
            "所选范围内每个讨论的回复均少于 10 条".into()
        },
    );
}

pub(super) fn heatmap(ui: &mut Ui<'_>, data: &Stats) {
    let t = ui.theme();
    let labels = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
    let max = *data.heat.iter().flatten().max().unwrap();
    let shade = |n: usize| t.muted.mix(teal(t), (n as f32 / max.max(1) as f32).sqrt());
    ui.row().w_fill().items_center().gap(6).children(|ui| {
        title(ui, "活跃时段");
        ui.spacer();
        ui.text("少").text_sm().muted();
        ui.canvas(75, 12).paint(|p| {
            for i in 0..5 {
                p.rounded(
                    Rect::new(i as f32 * 15., 0., 12., 12.),
                    3.,
                    t.muted.mix(teal(t), i as f32 / 4.),
                );
            }
        });
        ui.text("多").text_sm().muted();
    });
    let pointer = ui.pointer();
    let mut hover = None;
    let chart = ui
        .canvas(Sizing::FILL, Sizing::FILL)
        .track_pointer()
        .aria_label("一周七天每小时发言量热力图")
        .paint(|p| {
            let (w, h) = p.size();
            if w < 100. || h < 60. {
                return;
            }
            let dx = (w - 36.) / 24.;
            let dy = (h - 20.) / 7.;
            let font = Font::ui(11.);
            for (d, line) in data.heat.iter().enumerate() {
                let y = d as f32 * dy;
                p.text(font, (0., y + dy / 2. - 7.), labels[d], t.muted_foreground);
                for (hour, &n) in line.iter().enumerate() {
                    let x = 36. + hour as f32 * dx;
                    let mut ink = shade(n);
                    if let Some((px, py)) = pointer.filter(|_| p.response().hovered()) {
                        let rect = p.response().rect();
                        if (x..x + dx).contains(&(px - rect.x))
                            && (y..y + dy).contains(&(py - rect.y))
                        {
                            hover = Some((d, hour, n));
                            ink = ink.mix(t.foreground, 0.25);
                        }
                    }
                    p.rounded(Rect::new(x, y, dx - 3., dy - 3.), 3., ink);
                    if d == 6 && hour % 3 == 0 {
                        center(
                            p,
                            font,
                            x + dx / 2. - 1.,
                            h - 16.,
                            &format!("{hour:02}"),
                            t.muted_foreground,
                        );
                    }
                }
            }
        });
    if let Some((d, hour, n)) = hover {
        ui.tooltip(
            &chart,
            format!("{}  {hour:02}:00–{hour:02}:59   {n} 条", labels[d]),
        );
    }
    let (hour, n) = (0..24)
        .map(|h| (h, data.heat.iter().map(|line| line[h]).sum::<usize>()))
        .max_by_key(|x| x.1)
        .unwrap();
    note(
        ui,
        if n == 0 {
            "没有有效的发言时间".into()
        } else {
            format!(
                "按小时汇总，{hour:02}:00–{hour:02}:59 发言最多，共 {} 条",
                number(n)
            )
        },
    );
}
