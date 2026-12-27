use super::*;
use store::audit::{Quality, Revision};
#[derive(Default)]
pub(super) struct Ledger {
    pub selected: std::collections::HashSet<String>,
    pub quality: Vec<Quality>,
    pub detail: Option<(String, String, i64)>,
    pub page: usize,
}
impl Ledger {
    pub fn open(&mut self, bv: String, id: String, task: i64) {
        self.detail = Some((bv, id, task));
        self.page = 0;
    }
}
impl Library {
    pub(super) fn versions(&mut self, ui: &mut Ui<'_>) -> anyhow::Result<()> {
        let Some((bv, id, task)) = self.ledger.detail.clone() else {
            return Ok(());
        };
        let t = ui.theme();
        let m = self.db.metrics(task)?;
        let revisions = self.db.revisions(&bv, &id, task, self.ledger.page)?;
        let sources = if task == 0 {
            self.db.sources(&bv, &id)?
        } else {
            vec![]
        };
        let mut pick = None;
        ui.column().fill().p(18).gap(12).children(|ui| {
            ui.row().w_fill().items_center().gap(14).children(|ui| {
                if ui.button("返回").outline().icon(Icon::ArrowLeft).clicked() {
                    self.ledger.detail = None;
                }
                ui.heading(if task == 0 {
                    "评论版本"
                } else {
                    "同步明细"
                });
                ui.text(if task == 0 {
                    format!("{bv}  ·  评论 {id}")
                } else {
                    format!("{bv}  ·  任务 #{task}")
                })
                .muted()
                .selectable();
                ui.spacer();
                if ui
                    .button("上一页")
                    .small()
                    .disabled(self.ledger.page == 0)
                    .clicked()
                {
                    self.ledger.page -= 1;
                }
                ui.text(self.ledger.page + 1);
                if ui
                    .button("下一页")
                    .small()
                    .disabled(revisions.len() <= 20)
                    .clicked()
                {
                    self.ledger.page += 1;
                }
            });
            if let Some(m) = m {
                ui.text(m.line()).text_color(t.accent).w_fill();
                ui.text(m.timings()).muted().w_fill();
                ui.text(format!(
                    "{} · 本地 {} 条 · 站点 {} · {}",
                    m.result,
                    m.saved,
                    m.total
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "未知".into()),
                    m.stage
                ))
                .muted()
                .w_fill();
            }
            if task == 0 && sources.is_empty() {
                ui.text("尚无来源记录。升级前的首次采集时间未知。")
                    .muted()
                    .text_sm();
            }
            for s in sources {
                ui.text(s).text_sm().muted().selectable();
            }
            ui.column()
                .fill()
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .px(18)
                .py(12)
                .children(|ui| {
                    if revisions.is_empty() {
                        ui.text("暂无新增或变更记录。升级前未保存的版本无法追溯。")
                            .muted();
                    }
                    ui.key((task, &id, self.ledger.page), |ui| {
                        ui.scroll()
                            .fill()
                            .gap(10)
                            .scrollbar_gutter()
                            .children(|ui| {
                                for r in revisions.iter().take(20) {
                                    ui.key(r.seq, |ui| {
                                        if revision(ui, r, &mut self.images) {
                                            pick = Some(r.id.clone());
                                        }
                                    });
                                    ui.separator();
                                }
                            })
                    });
                });
        });
        if let Some(id) = pick
            && let Some(row) = self.db.find(&bv, &id)?
        {
            self.nav.link = Some(Link::Evidence(bv, id, row.item.root));
        }
        Ok(())
    }
    pub(super) fn quality_panel(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        ui.text("收录比按本地保留条数与站点最近统计计算，可能超过 100%。核对状态按当前身份显示。")
            .muted()
            .text_sm()
            .w_fill();
        ui.column()
            .fill()
            .p(14)
            .bg(t.surface)
            .bordered()
            .rounded(12)
            .children(|ui| {
                if self.ledger.quality.is_empty() {
                    ui.text("尚无已收录视频").muted();
                }
                ui.scroll().fill().scrollbar_gutter().children(|ui| {
                    for q in &self.ledger.quality {
                        ui.key(&q.bv, |ui| {
                            ui.row()
                                .w_fill()
                                .py(10)
                                .gap(16)
                                .items_center()
                                .children(|ui| {
                                    let state =
                                        if self.batch.active().is_some_and(|i| i.hit.bv == q.bv) {
                                            "进行中"
                                        } else {
                                            &q.state
                                        };
                                    ui.text(state).w(84).font_semibold().text_color(
                                        if state == "已核对" {
                                            t.accent
                                        } else {
                                            t.foreground
                                        },
                                    );
                                    ui.column().w_fill().gap(6).children(|ui| {
                                        video_link(ui, &q.title, &q.bv, 15);
                                        ui.text(&q.detail)
                                            .text_sm()
                                            .muted()
                                            .truncate()
                                            .tooltip(&q.detail)
                                            .w_fill();
                                    });
                                    ui.column().w(194).gap(5).children(|ui| {
                                        if let Some(total) = q.total.filter(|n| *n > 0) {
                                            let pct = q.saved as f64 * 100. / total as f64;
                                            ui.text(format!("{} / {total}  ·  {pct:.1}%", q.saved))
                                                .font_medium();
                                            ui.text(if total >= q.saved {
                                                format!("差额 {} 条", total - q.saved)
                                            } else {
                                                "含历史记录".into()
                                            })
                                            .muted()
                                            .text_sm();
                                        } else {
                                            ui.text(format!("本地 {} 条 · 收录比 —", q.saved))
                                                .muted();
                                        }
                                    });
                                    if ui.button("查看评论").small().outline().clicked() {
                                        self.nav.link = Some(Link::Comments(q.bv.clone(), 0));
                                    }
                                });
                            ui.separator();
                        });
                    }
                });
            });
    }
}
fn revision(ui: &mut Ui<'_>, r: &Revision, images: &mut images::Images) -> bool {
    let mut pick = false;
    ui.row().w_fill().gap(12).items_center().children(|ui| {
        ui.badge(&r.kind);
        ui.text(&r.stamp).muted().text_sm();
        ui.text(format!("{} · {} 赞", r.name, r.likes))
            .w_fill()
            .truncate()
            .font_medium();
        ui.text(format!("ID {}", r.id))
            .muted()
            .selectable()
            .text_sm();
        pick = ui.button("原讨论").small().link().clicked();
    });
    images.message(ui, &r.media, &r.body, images::Message::Main);
    images.show(ui, &r.media, true);
    pick
}
