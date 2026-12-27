use super::*;

#[derive(Default)]
pub(super) struct Browser {
    pub(super) entries: Vec<Entry>,
    pub(super) selected: HashSet<String>,
    chosen_page: usize,
    category: String,
    query: String,
    page: usize,
}
impl Browser {
    pub(super) fn replace(&mut self, entries: Vec<Entry>) {
        self.selected.clear();
        self.page = 0;
        self.chosen_page = 0;
        self.entries = entries;
    }
}
impl Workspace {
    pub(super) fn ebook_page(&mut self, ui: &mut Ui<'_>) {
        let busy = self.job.is_some();
        let mut refresh = false;
        let mut load = Vec::new();
        let t = ui.theme();
        let b = &mut self.books;
        let keys = self
            .docs
            .iter()
            .map(|d| (d.key.as_str(), d))
            .collect::<std::collections::HashMap<_, _>>();
        let mut options = vec![(String::new(), "全部分类".to_string())];
        for (_, name) in materials::CATEGORIES {
            let count = b.entries.iter().filter(|e| e.category == name).count();
            options.push((
                name.to_owned(),
                if count == 0 {
                    name.to_owned()
                } else {
                    format!("{name} · {count}")
                },
            ));
        }
        let side = (ui.window_size().0 * 0.29).clamp(265., 365.);
        ui.row().fill().gap(14).children(|ui| {
            panel(ui, |ui| {
                ui.row().w_fill().items_center().gap(9).children(|ui| {
                    if ui
                        .select(&mut b.category, &options)
                        .w(140)
                        .aria_label("资料分类")
                        .changed()
                    {
                        b.page = 0;
                    }
                    if ui
                        .text_input(&mut b.query)
                        .w_fill()
                        .icon(Icon::Search)
                        .placeholder("名称、地区、类别、版本")
                        .response()
                        .changed()
                    {
                        b.page = 0;
                    }
                    refresh = ui
                        .button(if b.entries.is_empty() {
                            "读取目录"
                        } else {
                            "刷新目录"
                        })
                        .primary()
                        .disabled(busy || !b.selected.is_empty())
                        .clicked();
                });
                if b.entries.is_empty() {
                    ui.column()
                        .fill()
                        .justify_center()
                        .items_center()
                        .gap(14)
                        .children(|ui| {
                            ui.icon(Icon::Layers).size(38).text_color(t.accent);
                            ui.heading("原神游戏文本");
                            ui.text("角色故事、书籍、圣遗物、武器、生物、杂项")
                                .muted()
                                .text_sm();
                            ui.text("点击「读取目录」从 GitHub 查看可选资料")
                                .muted()
                                .text_sm();
                        });
                    return;
                }
                let entries = b
                    .entries
                    .iter()
                    .filter(|e| e.matches(&b.category, b.query.trim()))
                    .collect::<Vec<_>>();
                const PAGE: usize = 12;
                let pages = entries.len().div_ceil(PAGE).max(1);
                b.page = b.page.min(pages - 1);
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(format!(
                        "共 {} 份 · 第 {} / {} 页",
                        entries.len(),
                        b.page + 1,
                        pages
                    ))
                    .text_sm()
                    .muted();
                    ui.spacer();
                    if ui
                        .button("上页")
                        .small()
                        .outline()
                        .disabled(b.page == 0)
                        .clicked()
                    {
                        b.page -= 1;
                    }
                    if ui
                        .button("下页")
                        .small()
                        .outline()
                        .disabled(b.page + 1 >= pages)
                        .clicked()
                    {
                        b.page += 1;
                    }
                });
                let page = entries
                    .iter()
                    .copied()
                    .skip(b.page * PAGE)
                    .take(PAGE)
                    .collect::<Vec<_>>();
                if page.is_empty() {
                    ui.text("未找到匹配项，请修改分类或关键词。").muted();
                    return;
                }
                selection_bar(ui, &page, &entries, &mut b.selected, busy);
                ui.separator();
                ui.key((&b.query, &b.category, b.page), |ui| {
                    ui.scroll().fill().gap(9).scrollbar_gutter().children(|ui| {
                        for e in page {
                            ui.key(&e.path, |ui| {
                                let mut on = b.selected.contains(&e.path);
                                ui.row().w_fill().items_center().gap(9).children(|ui| {
                                    if ui
                                        .checkbox(&mut on, "")
                                        .aria_label(&e.name)
                                        .disabled(busy)
                                        .changed()
                                    {
                                        if on {
                                            b.selected.insert(e.path.clone());
                                        } else {
                                            b.selected.remove(&e.path);
                                        }
                                    }
                                    ui.column().w_fill().gap(4).children(|ui| {
                                        ui.text(&e.name)
                                            .font_semibold()
                                            .w_fill()
                                            .truncate()
                                            .tooltip(&e.path);
                                        let mut meta = e.category.clone();
                                        if !e.attributes.is_empty() {
                                            meta.push_str(&format!(" · {}", e.attributes));
                                        }
                                        ui.text(format!(
                                            "{meta} · {:.1} KB",
                                            e.bytes as f64 / 1024.
                                        ))
                                        .muted()
                                        .text_sm()
                                        .w_fill()
                                        .truncate();
                                    });
                                    if let Some(d) = keys.get(e.key().as_str()) {
                                        ui.text(if d.head > d.live {
                                            "待审核"
                                        } else if d.policy.active {
                                            "已收录"
                                        } else {
                                            "已停用"
                                        })
                                        .text_sm()
                                        .text_color(t.accent);
                                    }
                                    file_source(ui, Some(&e.origin()), None);
                                });
                                ui.separator();
                            });
                        }
                    });
                });
            });
            ui.column()
                .w(side)
                .h_fill()
                .gap(12)
                .p(16)
                .rounded(12)
                .bordered()
                .bg(t.surface)
                .children(|ui| {
                    ui.heading("GI-Ebook");
                    ui.text("MIN-121 / GI-Ebook · GitHub").text_sm().muted();
                    ui.text("仓库注明仅供个人学习、不可商用。仅选取 Markdown 正文，审核后可查证。")
                        .text_sm()
                        .muted()
                        .w_fill();
                    ui.separator();
                    load = checklist(
                        ui,
                        &b.entries,
                        &mut b.selected,
                        &mut b.chosen_page,
                        |e| e.matches(&b.category, b.query.trim()),
                        busy,
                    );
                });
        });
        if refresh {
            self.notice = "正在读取 GI-Ebook 目录…".into();
            self.job = Some(jobs::ebook_catalog());
        } else if !load.is_empty() {
            self.begin_import(load, jobs::ebook_import);
        }
    }
}
