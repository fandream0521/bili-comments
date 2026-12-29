use super::*;
use jobs::history::{Change, Diff, History};

pub(super) struct Versions {
    pub(super) data: History,
    list_page: usize,
    page: usize,
    mode: u8,
    pub(super) confirming: bool,
}

impl Versions {
    pub(super) fn new(data: History) -> Self {
        let mode = if data.revisions().len() > 1 { 1 } else { 0 };
        Self {
            data,
            mode,
            list_page: 0,
            page: 0,
            confirming: false,
        }
    }
}
fn display(l: &Line) -> String {
    let mut text = l.label();
    if !l.scene.is_empty() {
        text.push_str(&format!(" · {}", l.scene));
    }
    text
}

pub(super) fn show_rows(ui: &mut Ui<'_>, old: &Document, new: &Document, rows: &[Change]) {
    let t = ui.theme();
    for row in rows {
        match *row {
            Change::Same(i) => {
                ui.text(new.lines[i].label()).w_fill().selectable();
            }
            Change::Added(i) => {
                ui.text(format!("新增  {}", display(&new.lines[i])))
                    .text_color(t.accent)
                    .w_fill()
                    .selectable();
            }
            Change::Removed(i) => {
                ui.text(format!("删除  {}", display(&old.lines[i])))
                    .text_color(t.danger)
                    .w_fill()
                    .selectable();
            }
            Change::Edited(j, i) => {
                let (a, b) = (&old.lines[j], &new.lines[i]);
                ui.column()
                    .w_fill()
                    .gap(6)
                    .p(10)
                    .bg(t.muted)
                    .rounded(8)
                    .children(|ui| {
                        ui.text(format!("原文  {}", display(a)))
                            .muted()
                            .w_fill()
                            .selectable();
                        ui.text(format!("新版  {}", display(b)))
                            .text_color(t.accent)
                            .w_fill()
                            .selectable();
                        if (a.source_line, &a.prev, &a.next) != (b.source_line, &b.prev, &b.next) {
                            ui.text("来源行号或上下文关系有变化")
                                .text_sm()
                                .muted()
                                .w_fill();
                        }
                    });
            }
        }
    }
}
pub(super) fn counts(d: &Diff) -> String {
    format!(
        "新增 {}  ·  修改 {}  ·  删除 {}",
        d.added, d.edited, d.removed
    )
}

fn metadata(ui: &mut Ui<'_>, doc: &Document) {
    ui.text(format!(
        "{}  ·  {}  ·  {} 个片段",
        doc.title,
        doc.chapter,
        doc.lines.len()
    ))
    .font_semibold()
    .w_fill();
    if !doc.tags.is_empty() {
        ui.text(format!("标签  {}", doc.tags))
            .text_sm()
            .muted()
            .w_fill()
            .selectable();
    }
    if let Some(Origin::Ebook { path, commit }) = &doc.origin {
        ui.text(format!(
            "{path}  ·  {}",
            commit.chars().take(8).collect::<String>()
        ))
        .text_sm()
        .muted()
        .w_fill()
        .selectable();
    }
}

impl Workspace {
    pub(super) fn open_history(&mut self, db: &Store) -> Result<()> {
        let (s, latest) = self.review.current.as_ref().context("请先选择资料")?;
        self.review.history = Some(Versions::new(History::open(db, &self.owner, s, latest)?));
        self.notice.clear();
        Ok(())
    }
    pub(super) fn history_page(&mut self, ui: &mut Ui<'_>, db: &mut Store) -> Result<()> {
        let busy = self.busy();
        let (s, latest) = self.review.current.as_ref().context("请重新选择资料")?;
        let state = self.review.history.as_mut().context("请重新打开历史")?;
        let data = &state.data;
        let rev = data.chosen();
        let mut select = None;
        let mut close = false;
        let mut restore = false;
        let t = ui.theme();
        ui.row().fill().gap(14).children(|ui| {
            ui.column()
                .w(248)
                .h_fill()
                .p(15)
                .gap(10)
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .children(|ui| {
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.text("版本历史").font_bold().text_size(18);
                        ui.spacer();
                        ui.badge(format!("共 {} 版", data.revisions().len()));
                    });
                    ui.text("保存时间按北京时间显示").text_sm().muted();
                    bulk::pager(ui, &mut state.list_page, data.revisions().len());
                    ui.separator();
                    ui.key(state.list_page, |ui| {
                        ui.scroll().fill().gap(7).children(|ui| {
                            for item in data
                                .revisions()
                                .iter()
                                .skip(state.list_page * bulk::PAGE)
                                .take(bulk::PAGE)
                            {
                                let n = item.number;
                                let label = match (n == s.head, n == s.live) {
                                    (true, true) => "最新 · 已审核",
                                    (true, false) => "最新 · 待审核",
                                    (false, true) => "已审核版本",
                                    _ => "历史版本",
                                };
                                let btn = ui.button(format!("v{n}   {label}")).w_fill();
                                if (if n == rev {
                                    btn.primary()
                                } else {
                                    btn.outline()
                                })
                                .clicked()
                                {
                                    select = Some(n);
                                }
                                ui.text(&item.saved).muted().text_sm();
                            }
                        });
                    });
                    close = ui.button("返回资料管理").outline().w_fill().clicked();
                });
            panel(ui, |ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(&latest.title)
                        .font_bold()
                        .text_size(18)
                        .truncate()
                        .w_fill();
                    source(ui, data.preview().quest);
                    file_source(ui, data.preview().origin.as_ref(), None);
                });
                if state.confirming {
                    ui.separator();
                    ui.heading(format!("将 v{rev} 另存为 v{}？", s.head + 1));
                    ui.text(format!(
                        "新版本进入待审核区。当前最新版 v{} 和所有历史记录都会保留。",
                        s.head
                    ))
                    .w_fill();
                    ui.text("当前检索结果不会变化。新版本需重新审核，共享和模型等权限需另行选择。")
                        .muted()
                        .w_fill();
                    ui.separator();
                    ui.text(format!(
                        "即将恢复的正文 · {} 个片段",
                        data.preview().lines.len()
                    ))
                    .font_semibold();
                    ui.scroll().fill().gap(7).children(|ui| {
                        for l in data.preview().lines.iter().take(6) {
                            ui.text(display(l)).w_fill().selectable();
                        }
                        if data.preview().lines.len() > 6 {
                            ui.text("仅预览前 6 个片段，取消后可查看全文。")
                                .text_sm()
                                .muted()
                                .w_fill();
                        }
                    });
                    ui.row().w_fill().gap(8).children(|ui| {
                        if ui.button("取消").outline().clicked() {
                            state.confirming = false;
                        }
                        ui.spacer();
                        restore = ui
                            .button("确认另存为待审核版")
                            .primary()
                            .disabled(busy)
                            .clicked();
                    });
                    return;
                }
                let old = data.preview();
                let diff = data.diff();
                if ui
                    .tabs(
                        &mut state.mode,
                        &[(0, "版本正文"), (1, "仅看变化"), (2, "完整对比")],
                    )
                    .line()
                    .changed()
                {
                    state.page = 0;
                }
                let compare = state.mode != 0;
                let rows = diff.rows(state.mode == 1);
                let count = if compare { rows.len() } else { old.lines.len() };
                if compare {
                    ui.text(format!("v{rev} → v{}   ·   {}", s.head, counts(diff)))
                        .font_semibold()
                        .text_color(t.accent)
                        .w_fill();
                }
                bulk::pager(ui, &mut state.page, count);
                let start = state.page * bulk::PAGE;
                ui.key((&s.key, rev, state.mode, state.page), |ui| {
                    ui.scroll().fill().gap(9).children(|ui| {
                        if !compare {
                            metadata(ui, old);
                            ui.separator();
                            for l in old.lines.iter().skip(start).take(bulk::PAGE) {
                                ui.text(display(l)).w_fill().selectable();
                            }
                        } else {
                            if diff.metadata {
                                ui.text(format!("资料信息 · v{rev}")).text_sm().muted();
                                metadata(ui, old);
                                ui.text(format!("资料信息 · v{}", s.head)).text_sm().muted();
                                metadata(ui, latest);
                                ui.separator();
                            }
                            if rows.is_empty() {
                                ui.text(if data.restorable() {
                                    "未发现片段差异，原始格式或资料信息有变化。"
                                } else {
                                    "当前选择与最新版相同。"
                                })
                                .muted()
                                .w_fill();
                            }
                            show_rows(
                                ui,
                                old,
                                latest,
                                &rows[start..(start + bulk::PAGE).min(count)],
                            );
                        }
                    });
                });
                ui.separator();
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text("恢复为待审核版，保留全部历史。")
                        .text_sm()
                        .muted()
                        .w_fill();
                    if ui
                        .button(format!("恢复 v{rev}"))
                        .primary()
                        .disabled(busy || !data.restorable())
                        .clicked()
                    {
                        state.confirming = true;
                    }
                });
            });
        });
        if close {
            self.review.history = None;
        } else if let Some(n) = select {
            state.confirming = false;
            state.data.select(db, latest, n)?;
            state.page = 0;
            if n == s.head {
                state.mode = 0;
            }
        } else if restore {
            state.confirming = false;
            ensure!(!busy, "请等待后台任务完成");
            let key = s.key.clone();
            let added = state.data.restore(db, &self.owner)?;
            self.review.history = None;
            self.bulk.forget(&key);
            self.reload_review(db, Some(&key))?;
            self.notice = format!("已将 v{rev} 另存为 v{added}，审核后才会生效。");
        } else {
            return Ok(());
        }
        ui.request_repaint_after(Duration::ZERO);
        Ok(())
    }
}
