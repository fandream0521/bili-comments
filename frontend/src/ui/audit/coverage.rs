use super::*;
use backend::{
    services::coverage::{Filter, eligible},
    store::audit::Quality,
};
use std::collections::HashSet;

const PAGE: usize = 30;
#[derive(Default)]
pub(in crate::ui) struct Panel {
    rows: Vec<Quality>,
    filter: Filter,
    visible: Vec<usize>,
    available: usize,
    choice: HashSet<String>,
    page: usize,
}
impl Panel {
    pub(in crate::ui) fn replace(&mut self, rows: Vec<Quality>) {
        self.rows = rows;
        self.visible = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| self.filter.matches(r).then_some(i))
            .collect();
        let mut previous = std::mem::take(&mut self.choice);
        self.available = 0;
        for &i in &self.visible {
            let row = &self.rows[i];
            if eligible(row) {
                self.available += 1;
                if let Some(bv) = previous.take(&row.bv) {
                    self.choice.insert(bv);
                }
            }
        }
        self.page = self.page.min(self.visible.len().saturating_sub(1) / PAGE);
    }
    fn change(&mut self, filter: Filter) {
        self.filter = filter;
        self.page = 0;
        self.choice.clear();
        let rows = std::mem::take(&mut self.rows);
        self.replace(rows);
    }
    fn select_all(&mut self, all: bool) {
        self.choice.clear();
        if all {
            self.choice.extend(
                self.visible
                    .iter()
                    .map(|&i| &self.rows[i])
                    .filter(|r| eligible(r))
                    .map(|r| r.bv.clone()),
            );
        }
    }
    fn toolbar(&mut self, ui: &mut Ui<'_>, enabled: bool) -> bool {
        let mut submit = false;
        ui.row().w_fill().items_center().gap(14).children(|ui| {
            let mut filter = self.filter;
            if ui
                .select(
                    &mut filter,
                    &[
                        (Filter::All, "全部视频"),
                        (Filter::Short, "站点总数有差额"),
                        (Filter::Replies, "楼中楼待核对"),
                        (Filter::Available, "可加入补采"),
                    ],
                )
                .aria_label("采集质量筛选")
                .w(170)
                .changed()
            {
                self.change(filter);
            }
            let available = self.available;
            let n = self.choice.len();
            let mut all = available > 0 && n == available;
            if ui
                .checkbox(&mut all, format!("跨页全选可补采项（{available}）"))
                .indeterminate(n > 0 && n < available)
                .disabled(!enabled || available == 0)
                .changed()
            {
                self.select_all(all);
            }
            ui.spacer();
            ui.text(format!("已选 {} 个视频", self.choice.len()))
                .muted();
            submit = ui
                .button("加入队列")
                .icon(Icon::Plus)
                .primary()
                .disabled(!enabled || self.choice.is_empty())
                .clicked();
        });
        submit
    }
    fn pagination(&mut self, ui: &mut Ui<'_>) {
        let total = self.visible.len();
        let pages = total.div_ceil(PAGE);
        ui.row()
            .w_fill()
            .pt(8)
            .gap(10)
            .items_center()
            .children(|ui| {
                ui.text(format!("共 {total} 个视频")).text_sm().muted();
                ui.spacer();
                if pages > 1 {
                    if ui
                        .button("上一页")
                        .small()
                        .disabled(self.page == 0)
                        .clicked()
                    {
                        self.page -= 1;
                    }
                    ui.text(format!("{} / {pages}", self.page + 1)).text_sm();
                    if ui
                        .button("下一页")
                        .small()
                        .disabled(self.page + 1 >= pages)
                        .clicked()
                    {
                        self.page += 1;
                    }
                }
            });
    }
}
impl Library {
    pub(in crate::ui) fn quality_panel(&mut self, ui: &mut Ui<'_>, enabled: bool) -> bool {
        let t = ui.theme();
        let panel = &mut self.ledger.quality;
        let submit = panel.toolbar(ui, enabled);
        let note = if self.collection.blocked.is_some() {
            "当前访问已暂停，请先在采集设置中检查状态。"
        } else if !enabled {
            "采集、登录或状态检查进行中，结束后可加入补采队列。"
        } else {
            "差额按站点最近统计计算，收录比可能超过 100%。仅加入当前身份的队列，需手动启动。"
        };
        ui.text(note).muted().text_sm().w_fill();
        ui.column()
            .fill()
            .p(14)
            .bg(t.surface)
            .bordered()
            .rounded(12)
            .children(|ui| {
                if panel.visible.is_empty() {
                    ui.text(if panel.rows.is_empty() {
                        "尚无已收录视频"
                    } else {
                        "没有符合筛选条件的视频"
                    })
                    .muted();
                }
                ui.key((panel.filter, panel.page), |ui| {
                    ui.scroll().fill().scrollbar_gutter().children(|ui| {
                        for &i in panel.visible.iter().skip(panel.page * PAGE).take(PAGE) {
                            let q = &panel.rows[i];
                            ui.key(&q.bv, |ui| {
                                let active = self.batch.active().is_some_and(|i| i.hit.bv == q.bv);
                                if quality_row(ui, q, active, enabled, &mut panel.choice) {
                                    self.nav.link = Some(Link::Comments(q.bv.clone(), 0));
                                }
                                ui.separator();
                            });
                        }
                    });
                });
                ui.separator();
                panel.pagination(ui);
            });
        submit
    }

    pub(in crate::ui) fn queue_quality_selection(&mut self) -> anyhow::Result<()> {
        let account = self
            .session
            .accounts
            .current()
            .map(|a| a.identity.uid.as_str());
        let panel = &mut self.ledger.quality;
        let hits =
            backend::services::coverage::enqueue(&self.db, account, panel.filter, &panel.choice)?;
        panel.choice.clear();
        self.reload_queue()?;
        self.ledger.selected = hits.into_iter().map(|h| h.bv).collect();
        Ok(())
    }
}

fn quality_row(
    ui: &mut Ui<'_>,
    q: &Quality,
    active: bool,
    enabled: bool,
    choice: &mut HashSet<String>,
) -> bool {
    let t = ui.theme();
    let mut open = false;
    ui.row()
        .w_fill()
        .py(10)
        .gap(12)
        .items_center()
        .children(|ui| {
            let mut checked = choice.contains(&q.bv);
            if ui
                .checkbox(&mut checked, "")
                .aria_label(format!("补采 {}", q.bv))
                .disabled(!enabled || !eligible(q))
                .changed()
            {
                if checked {
                    choice.insert(q.bv.clone());
                } else {
                    choice.remove(&q.bv);
                }
            }
            let state = if active {
                "进行中"
            } else if q.queued {
                "已在队列"
            } else {
                &q.state
            };
            ui.text(state)
                .w(84)
                .font_semibold()
                .text_color(if state == "已核对" {
                    t.accent
                } else {
                    t.foreground
                });
            ui.column().w_fill().gap(6).children(|ui| {
                video_link(ui, &q.title, &q.bv, 15);
                let reason = if q.needs_login {
                    "需登录后手动复查"
                } else if q.pending_threads > 0 {
                    "有待核对的回复"
                } else {
                    ""
                };
                let detail = if reason.is_empty() {
                    q.detail.clone()
                } else {
                    format!("{reason} · {}", q.detail)
                };
                ui.text(&detail)
                    .text_sm()
                    .muted()
                    .truncate()
                    .tooltip(&detail)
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
                    ui.text(format!("本地 {} 条 · 收录比 —", q.saved)).muted();
                }
            });
            if ui.button("查看评论").small().outline().clicked() {
                open = true;
            }
        });

    open
}

#[cfg(test)]
mod tests;
