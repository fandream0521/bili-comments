use super::*;
impl Library {
    pub(super) fn analysis(&mut self, ui: &mut Ui<'_>) {
        let a = &mut self.report;
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.heading("AI 分析");
                if ui.button("关闭分析").small().ghost().clicked() {
                    a.open = false;
                }
            });
        ui.scroll().fill().gap(10).children(|ui| {
            let n = self.comments_view.rows.len().min(100);
            let scope = format!(
                "样本 {n} / {} 条 · {} · 按入库顺序取最新",
                self.comments_view.rows.len(),
                if self.comments_view.filters.bv.is_empty() {
                    "全部视频"
                } else {
                    &self.comments_view.filters.bv
                }
            );
            ui.tabs(&mut a.remote, &[(false, "本地分析"), (true, "远程模型")])
                .line();
            ui.text(&scope).muted().text_sm().w_fill();
            if !a.remote {
                if ui
                    .button("分析词频与重复表达")
                    .outline()
                    .w_fill()
                    .disabled(n == 0 || a.task.is_some())
                    .clicked()
                {
                    a.sample = self.comments_view.rows[..n].to_vec();
                    a.scope = scope.clone();
                    a.report = ai::local(&a.sample);
                }
            } else {
                ui.select(
                    &mut a.template,
                    &[
                        (0usize, ai::TEMPLATES[0]),
                        (1, ai::TEMPLATES[1]),
                        (2, ai::TEMPLATES[2]),
                    ],
                )
                .w_fill()
                .aria_label("模型分析模板");
                Self::model_inputs(ui, a);
                ui.text(format!(
                    "仅发送当前筛选的前 {} 条正文与序号。正文可能含个人信息，请确认服务可信。",
                    self.comments_view.rows.len().min(100)
                ))
                .muted()
                .text_sm()
                .w_fill();
                if ui
                    .button(if a.task.is_none() {
                        "发送并分析"
                    } else {
                        "正在分析…"
                    })
                    .primary()
                    .w_fill()
                    .disabled(a.task.is_some() || self.comments_view.rows.is_empty())
                    .clicked()
                {
                    let template = a.template;
                    a.sample = self.comments_view.rows[..n].to_vec();
                    a.scope = format!("{} · {}", ai::TEMPLATES[template], scope);
                    a.task = Some(backend::services::analysis::analyze(
                        a.endpoint(),
                        template,
                        &a.sample,
                    ));
                    a.report.clear();
                }
            }
            if !a.report.is_empty() {
                ui.separator();
                ui.text(format!("已固定 · {}", a.scope))
                    .font_medium()
                    .w_fill();
                ui.text(&a.report).selectable().w_fill().line_height(22);
                let ids = ai::citations(&a.report, a.sample.len());
                if !ids.is_empty() {
                    ui.text("核对引用 · 点击查看原讨论").font_semibold();
                }
                for id in ids {
                    let row = &a.sample[id - 1];
                    ui.key(id, |ui| {
                        if ui
                            .button(format!(
                                "[{id}]  {}",
                                row.item
                                    .body
                                    .replace(['\n', '\r'], " ")
                                    .chars()
                                    .take(12)
                                    .collect::<String>()
                            ))
                            .link()
                            .small()
                            .tooltip(&row.item.body)
                            .clicked()
                        {
                            self.nav.link = Some(Link::Evidence(
                                row.bv.clone(),
                                row.item.id.clone(),
                                row.item.root.clone(),
                            ));
                        }
                    });
                }
            }
        });
    }
}
