use super::*;
use backend::store::reports::{Listing, PAGE, Search};

#[derive(Default)]
pub(super) struct Archive {
    term: String,
    page: usize,
    search: Search,
    pending: Option<Task<Listing>>,
    list: Listing,
    remove: Option<i64>,
    stopped: bool,
}
impl Archive {
    pub(super) fn cancel(&mut self) {
        self.search.cancel();
        self.pending = None;
        self.stopped = true;
        self.remove = None;
    }
    pub(super) fn reload(&mut self, db: &Store, owner: &str) {
        self.remove = None;
        self.stopped = false;
        self.pending = Some(
            self.search
                .request(db, owner.into(), self.term.clone(), self.page),
        );
    }
}
pub(super) fn pages(ui: &mut Ui<'_>, page: &mut usize, count: usize) -> bool {
    let old = *page;
    if count > 1 {
        ui.row().items_center().w_fill().gap(6).children(|ui| {
            if ui
                .button("上一页")
                .outline()
                .small()
                .disabled(*page == 0)
                .clicked()
            {
                *page -= 1;
            }
            ui.spacer();
            ui.text(format!("{} / {count}", *page + 1)).text_sm();
            ui.spacer();
            if ui
                .button("下一页")
                .outline()
                .small()
                .disabled(*page + 1 >= count)
                .clicked()
            {
                *page += 1;
            }
        });
    }
    old != *page
}

impl Workspace {
    pub(super) fn saved_reports(&mut self, ui: &mut Ui<'_>, db: &Store, owner: &str) {
        let a = &mut self.archive;
        ui.text("当前身份保存的报告").font_semibold();
        if ui
            .text_input(&mut a.term)
            .w_fill()
            .icon(Icon::Search)
            .placeholder("搜索标题、范围或报告正文")
            .aria_label("搜索分析报告")
            .changed()
        {
            a.page = 0;
            a.reload(db, owner);
            self.notice.clear();
        }
        if let Some(r) = a.pending.as_ref().and_then(Task::poll) {
            a.pending = None;
            match r {
                Ok(list) => {
                    a.page = a.page.min(list.0.saturating_sub(1) / PAGE);
                    a.list = list;
                }
                Err(e) => {
                    self.notice = e.to_string();
                    a.stopped = true;
                    a.list = Default::default();
                }
            }
        }
        if a.pending.is_some() {
            if ui.button("取消查询").outline().small().clicked() {
                a.cancel();
                self.notice = "已停止查询".into();
            }
            ui.request_repaint_after(Duration::from_millis(40));
            return;
        }
        if a.stopped {
            if ui.button("重新查询").small().outline().clicked() {
                a.reload(db, owner);
                self.notice.clear();
                ui.request_repaint_after(Duration::ZERO);
            }
            return;
        }
        if a.list.0 == 0 {
            ui.text(if a.term.is_empty() {
                "还没有保存的报告"
            } else {
                "没有匹配的报告"
            })
            .muted();
        }
        if pages(ui, &mut a.page, a.list.0.div_ceil(PAGE)) {
            a.reload(db, owner);
            ui.request_repaint_after(Duration::ZERO);
            return;
        }
        let mut delete = None;
        for entry in &a.list.1 {
            let id = entry.id;
            ui.key(id, |ui| {
                ui.separator();
                ui.text(&entry.title).font_medium().w_fill();
                ui.text(&entry.scope).w_fill().text_sm().muted();
                ui.text(&entry.stamp).text_sm().muted();
                if a.remove == Some(id) {
                    ui.text("删除这份报告及保存的样本文字？").text_sm().w_fill();
                    ui.row().w_fill().gap(8).children(|ui| {
                        if ui.button("取消").small().outline().clicked() {
                            a.remove = None;
                        }
                        if ui.button("确认删除").small().primary().clicked() {
                            delete = Some(id);
                        }
                    });
                } else {
                    ui.row().w_fill().gap(8).children(|ui| {
                        if ui.button("查看报告").outline().small().clicked() {
                            match db.report(owner, id) {
                                Ok(r) => {
                                    self.source_error = None;
                                    self.result = Some(r);
                                    self.saved = Some(id);
                                    self.panel = Panel::Result;
                                    self.notice.clear();
                                }
                                Err(e) => self.notice = e.to_string(),
                            }
                        }
                        if ui.button("删除").ghost().small().clicked() {
                            a.remove = Some(id);
                        }
                    });
                }
            });
        }
        if let Some(id) = delete {
            match db.delete_report(owner, id) {
                Ok(()) => {
                    if self.saved == Some(id) {
                        self.saved = None;
                        self.result = None;
                    }
                    a.reload(db, owner);
                    self.notice = "已删除报告".into();
                    ui.request_repaint_after(Duration::ZERO);
                }
                Err(e) => self.notice = e.to_string(),
            }
        }
    }

    pub(super) fn show_result(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        owner: &str,
        link: &mut Option<Link>,
    ) {
        let Some(r) = &self.result else {
            self.panel = Panel::Setup;
            return;
        };
        ui.text(&r.title).font_semibold().w_fill();
        ui.text(&r.scope).text_sm().muted().w_fill();
        ui.row().w_fill().gap(5).items_center().children(|ui| {
            if ui.button("新分析").small().outline().clicked() {
                self.notice.clear();
                self.panel = Panel::Setup;
            }
            if ui
                .button("复制")
                .small()
                .outline()
                .tooltip("复制报告与引用的样本文字")
                .clicked()
            {
                ui.copy_text(r.plain_text());
                self.notice = "已复制报告及引用".into();
            }
            if ui
                .button(if self.saved.is_some() {
                    "已保存"
                } else {
                    "保存"
                })
                .small()
                .primary()
                .disabled(self.saved.is_some())
                .clicked()
            {
                match db.save_report(owner, r) {
                    Ok(id) => {
                        self.saved = Some(id);
                        self.notice = "报告已保存在本机".into();
                    }
                    Err(e) => self.notice = e.to_string(),
                }
            }
        });
        if self.saved.is_none() {
            ui.text("保存会在本机记录报告和全部样本文字。")
                .muted()
                .text_sm()
                .w_fill();
        }
        let (ids, bad) = r.checked_references();
        let t = ui.theme();
        if !bad.is_empty() {
            ui.text(format!("以下编号不在样本中，无法核对：{}", bad.join("、")))
                .w_fill()
                .text_color(t.danger)
                .text_sm();
        } else if ids.is_empty() {
            ui.text("暂无可核对的样本编号").muted().text_sm();
        } else {
            ui.text(format!("可定位 {} 条样本，结论仍需人工核对", ids.len()))
                .text_sm()
                .text_color(t.accent)
                .w_fill();
        }
        ui.separator();
        ui.text(&r.text).selectable().w_fill().line_height(22);
        for i in ids {
            let source = &r.sources[i - 1];
            ui.key(i, |ui| {
                ui.separator();
                ui.text(format!("[{i}] {}", source.text))
                    .selectable()
                    .text_sm()
                    .w_fill();
                if ui.button("核对原讨论").link().small().clicked() {
                    self.source_error = None;
                    match db.verify_source(source) {
                        Ok(()) => {
                            *link = Some(Link::Evidence(
                                source.bv.clone(),
                                source.id.clone(),
                                source.root.clone(),
                            ))
                        }
                        Err(e) => self.source_error = Some((i, e.to_string())),
                    }
                }
                if let Some((id, why)) = &self.source_error
                    && *id == i
                {
                    ui.text(why).text_color(t.danger).text_sm().w_fill();
                }
            });
        }
    }
}
