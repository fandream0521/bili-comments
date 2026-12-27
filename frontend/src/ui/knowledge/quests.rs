use super::*;
impl Workspace {
    pub(super) fn import(&mut self, ui: &mut Ui<'_>) {
        let busy = self.job.is_some();
        let mut load = Vec::new();
        let t = ui.theme();
        ui.row().fill().gap(14).children(|ui| {
            panel(ui, |ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    if ui
                        .text_input(&mut self.quests.filter)
                        .w_fill()
                        .placeholder("任务编号、分类或章节，空格分隔")
                        .icon(Icon::Search)
                        .response()
                        .changed()
                    {
                        self.quests.page = 0;
                    }
                    if ui
                        .button(if self.quests.catalog.is_empty() { "读取目录" } else { "刷新目录" })
                        .primary()
                        .disabled(busy || !self.quests.selected.is_empty())
                        .clicked()
                    {
                        self.notice = "正在读取公开任务目录…".into();
                        self.job = Some(jobs::quest_catalog());
                    }
                });
                let list: Vec<_> = self.quests.catalog.iter().filter(|q| q.matches(&self.quests.filter)).collect();
                let pages = list.len().div_ceil(16).max(1);
                self.quests.page = self.quests.page.min(pages - 1);
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text(format!("{} 项 · {}/{} 页", list.len(), self.quests.page + 1, pages)).muted().text_sm();
                    ui.spacer();
                    if ui.button("上页").small().outline().disabled(self.quests.page == 0).clicked() {
                        self.quests.page -= 1;
                    }
                    if ui.button("下页").small().outline().disabled(self.quests.page + 1 >= pages).clicked() {
                        self.quests.page += 1;
                    }
                });
                let page: Vec<_> = list.iter().copied().skip(self.quests.page * 16).take(16).collect();
                if page.is_empty() {
                    ui.text(if self.quests.catalog.is_empty() {
                        "点击「读取目录」预览剧情。默认筛选蒙德序章，可清空筛选查看全部任务。"
                    } else {
                        "没有匹配任务，请调整关键词。"
                    })
                    .w_fill()
                    .muted();
                    return;
                }
                selection_bar(ui, &page, &list, &mut self.quests.selected, busy);
                ui.scroll().fill().gap(8).children(|ui| {
                    for q in page {
                        ui.key(q.id, |ui| {
                            ui.row().w_fill().items_center().gap(10).children(|ui| {
                                let mut on = self.quests.selected.contains(&q.id);
                                if ui.checkbox(&mut on, "").aria_label(&q.title).disabled(busy || !q.linked()).changed() {
                                    if on {
                                        self.quests.selected.insert(q.id);
                                    } else {
                                        self.quests.selected.remove(&q.id);
                                    }
                                }
                                ui.column().w_fill().gap(3).children(|ui| {
                                    ui.text(&q.title).font_medium().truncate().w_fill();
                                    ui.text(format!("{} · #{}", q.chapter(), q.id)).text_sm().muted().truncate().w_fill();
                                });
                                ui.text(if q.linked() { format!("{} 行", q.lines) } else { "未关联".into() }).text_sm().muted();
                                source(ui, Some(q.id));
                            });
                            ui.separator();
                        });
                    }
                });
            });
            ui.column().w(300).h_fill().p(18).gap(12).bg(t.surface).rounded(12).bordered().children(|ui| {
                ui.heading("导入清单");
                ui.text("genshin.klusure.com · 仅选有关联对白的任务。请确认使用权限，审核后可检索。").w_fill().text_sm().muted();
                load = checklist(ui, &self.quests.catalog, &mut self.quests.selected, &mut self.quests.chosen_page, |q| q.matches(&self.quests.filter), busy);
            });
        });
        if !load.is_empty() {
            self.begin_import(load, jobs::quest_import);
        }
    }
}
