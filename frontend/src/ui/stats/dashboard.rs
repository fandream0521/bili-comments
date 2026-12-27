use super::*;
impl Dashboard {
    pub(super) fn render(
        &mut self,
        ui: &mut Ui<'_>,
        videos: &[Video],
        syncing: bool,
        link: &mut Option<Link>,
    ) {
        let t = ui.theme();
        let dash = self;
        let data = &dash.data;
        let mut video = None;
        let mut thread = None;
        let side = (ui.window_size().0 * 0.345).clamp(325., 550.);
        let active = syncing;
        let mut people = None;
        let mut user = None;
        let mut comments = false;
        let mut period_pick = None;
        ui.key((&dash.bv, dash.days, dash.tab), |ui| {
            let (_, area) = ui.scroll().fill().scrollbar_gutter().children_with_response(|ui| {
                ui.column().w_fill().px(18).py(14).gap(12).children(|ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.icon(Icon::Database).size(14).text_color(t.muted_foreground);
                        let scope = videos.iter().find(|v| v.bv == dash.bv).map(|v| v.title.as_str()).unwrap_or("全部视频");
                        let dates = match (data.trend.first(), data.trend.last()) {
                            (Some(a), Some(b)) => format!("{} 至 {}", a.start, b.end),
                            _ => "无有效时间".into(),
                        };
                        if dash.bv.is_empty() {
                            note(ui, format!("{scope}   ·   {dates}   ·   北京时间"));
                        } else {
                            video_link(ui, scope, &dash.bv, 13);
                            ui.text(format!("{dates}   ·   北京时间")).text_sm().muted();
                        }
                        if active {
                            ui.spinner();
                            ui.text("同步中").text_sm().muted();
                        }
                        ui.text("仅统计本地已收录数据").text_sm().muted();
                    });
                    if let Some(idx) = summary(ui, data) {
                        match idx {
                            0 => comments = true,
                            1 => people = Some(0),
                            2 => people = Some(2),
                            _ => people = Some(4),
                        }
                    }
                    if let Some((a, b, n)) = data.previous {
                        let change = if n > 0 { format!("{:+.1}%", (data.counts.posts as f64 / n as f64 - 1.) * 100.) } else { "—".into() };
                        note(ui, format!("上一时段 {a} 至 {b}   ·   {n} 条   ·   本期 {} 条   ·   环比 {change}", data.counts.posts));
                    }
                    match dash.tab {
                        1 => {
                            ui.row().w_fill().h(302).gap(12).children(|ui| {
                                panel(ui, None, |ui| {
                                    ui.row().w_fill().items_center().gap(10).children(|ui| {
                                        title(ui, "用户排行");
                                        ui.spacer();
                                        if ui.select(&mut dash.by_likes, &[(false, "发言最多"), (true, "获赞最多")]).small().w(118).aria_label("用户排行指标").changed() {
                                            sort_people(&mut dash.people, dash.by_likes);
                                        }
                                    });
                                    let metric = |u: &store::User| {
                                        if dash.by_likes { u.likes.max(0) as usize } else { u.total }
                                    };
                                    let max = dash.people.first().map(metric).unwrap_or(0);
                                    for (i, u) in dash.people.iter().take(6).enumerate() {
                                        if ui.key(&u.uid, |ui| rank_row(ui, i, &u.name, None, metric(u), max)) {
                                            user = Some(u.uid.clone());
                                        }
                                    }
                                    ui.spacer();
                                    ui.row().w_fill().items_center().gap(12).children(|ui| {
                                        if ui.button("全部用户").small().link().clicked() {
                                            people = Some(0);
                                        }
                                        let cross = dash.people.iter().filter(|u| u.videos > 1).count();
                                        if ui.button(format!("跨视频用户 {cross}")).small().link().clicked() {
                                            people = Some(1);
                                        }
                                        if ui.button("仅发言一次").small().link().clicked() {
                                            people = Some(3);
                                        }
                                    });
                                });
                                panel(ui, Some(side), |ui| frequency(ui, data));
                            });
                            ui.row().w_fill().h(255).children(|ui| panel(ui, None, |ui| heatmap(ui, data)));
                        }
                        2 => {
                            ui.row().w_fill().h(318).gap(12).children(|ui| {
                                panel(ui, None, |ui| {
                                    if dash.bv.is_empty() {
                                        video = ranking(ui, data, videos, &mut dash.metric);
                                    } else {
                                        thread = discussions(ui, data);
                                    }
                                });
                                panel(ui, Some(side), |ui| structure(ui, data));
                            });
                            ui.row().w_fill().h(254).children(|ui| panel(ui, None, |ui| trend(ui, data, &mut period_pick)));
                        }
                        3 => {
                            ui.row().w_fill().h(285).gap(12).children(|ui| {
                                panel(ui, None, |ui| heatmap(ui, data));
                                panel(ui, Some(side), |ui| depth(ui, data));
                            });
                            ui.row().w_fill().h(310).gap(12).children(|ui| {
                                panel(ui, None, |ui| {
                                    if dash.bv.is_empty() {
                                        video = ranking(ui, data, videos, &mut dash.metric);
                                    } else {
                                        thread = discussions(ui, data);
                                    }
                                });
                                panel(ui, Some(side), |ui| structure(ui, data));
                            });
                        }
                        _ => {
                            ui.row().w_fill().h(254).gap(12).children(|ui| {
                                panel(ui, None, |ui| trend(ui, data, &mut period_pick));
                                panel(ui, Some(side), |ui| structure(ui, data));
                            });
                            ui.row().w_fill().h(306).children(|ui| {
                                panel(ui, None, |ui| {
                                    if dash.bv.is_empty() {
                                        video = ranking(ui, data, videos, &mut dash.metric);
                                    } else {
                                        thread = discussions(ui, data);
                                    }
                                })
                            });
                        }
                    }
                    if let Some((avg, median)) = data.depth_summary {
                        note(ui, format!("本期主评论平均收到 {avg:.2} 条回复，中位数 {median:.1} 条   ·   只计同一时段内的回复"));
                    }
                    if dash.bv.is_empty() && matches!(dash.tab, 1 | 2) {
                        title(ui, "跨视频参与");
                        note(
                            ui,
                            format!(
                                "{} 人在多个视频发言，占 {}   ·   按参与人数前 20 个视频比较，共同发言人数最多的 5 组",
                                data.cross_video,
                                pct(data.cross_video, data.counts.users)
                            ),
                        );
                        if data.overlap.is_empty() {
                            ui.text("没有可比较的共同发言用户").muted();
                        }
                        for (a, b, n, union) in &data.overlap {
                            ui.key((a, b), |ui| {
                                ui.row().w_fill().items_center().gap(12).children(|ui| {
                                    for bv in [a, b] {
                                        let name = videos.iter().find(|v| v.bv == *bv).map_or(bv.as_str(), |v| &v.title);
                                        ui.column().w_fill().children(|ui| video_link(ui, name, bv, 14));
                                    }
                                    ui.text(format!("{n} 人  ·  占并集 {}", pct(*n, *union))).font_medium();
                                })
                            });
                        }
                    }
                    let mut foot = "按评论发布时间统计，获赞为这些评论最后一次同步时的累计值。".to_owned();
                    if data.unknown > 0 {
                        foot.push_str(&format!("{} 条发言缺少有效 UID，未计入用户统计。", data.unknown));
                    }
                    if data.undated > 0 {
                        foot.push_str(&format!("{} 条发言缺少有效日期，未计入时间图表。", data.undated));
                    }
                    ui.text(&foot).w_fill().text_sm().muted();
                });
            });
            dash.position.track(ui, &area);
        });
        if let Some((a, b)) = period_pick {
            *link = Some(Link::Period(
                dash.bv.clone(),
                picker_date(a),
                picker_date(b),
            ));
        }
        if let Some(bv) = video {
            *link = Some(Link::VideoStats(bv));
        }
        if let Some(id) = thread {
            *link = Some(Link::Thread(dash.bv.clone(), id));
        }
        if comments {
            *link = Some(Link::Comments(dash.bv.clone(), dash.days));
        }
        if let Some(kind) = people {
            *link = Some(Link::People(dash.bv.clone(), dash.days, kind));
        }
        if let Some(uid) = user {
            *link = Some(Link::Author(uid, dash.bv.clone(), dash.days));
        }
    }
}
