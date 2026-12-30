use super::*;
use jobs::qa::{self, Candidate, LIMIT, Pending, Preview, Turn};
use std::time::Instant;

const QUIET: Duration = Duration::from_millis(650);

#[derive(Default)]
enum Stage {
    #[default]
    Select,
    Review(Preview),
    Waiting(Pending),
    Source(Hit),
}

#[derive(Default)]
pub(super) struct Chat {
    lookup: Lookup,
    manual: bool,
    due: Option<Instant>,
    choices: Vec<Candidate>,
    selected: Vec<usize>,
    turns: Vec<Turn>,
    stage: Stage,
    message: String,
}

impl Chat {
    pub(super) fn busy(&self) -> bool {
        self.lookup.pending.is_some() || matches!(self.stage, Stage::Waiting(_))
    }

    pub(super) fn leave(&mut self) {
        self.reset();
        self.lookup.worker = Default::default();
    }

    fn reset(&mut self) {
        self.due = None;
        self.lookup.clear();
        self.choices.clear();
        self.selected.clear();
        self.stage = Stage::Select;
        self.message.clear();
    }

    fn edited(&mut self, now: Instant) {
        self.reset();
        if !self.manual && self.lookup.query.chars().any(char::is_alphanumeric) {
            self.due = Some(now + QUIET);
        }
    }

    fn select_recommended(&mut self) {
        self.selected = self
            .choices
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.recommended.then_some(i))
            .collect();
    }

    fn set_auto(&mut self, auto: bool, now: Instant) {
        self.manual = !auto;
        if self.choices.is_empty() {
            self.edited(now);
        } else if auto {
            self.select_recommended();
        } else {
            self.selected.clear();
        }
    }

    fn run_due(&mut self, db: &Store, owner: &str, now: Instant) {
        if self.due.is_some_and(|deadline| now >= deadline) {
            self.search(db, owner);
        }
    }

    fn search(&mut self, db: &Store, owner: &str) {
        self.reset();
        let l = &mut self.lookup;
        if !l.query.trim().is_empty() {
            l.pending = Some(
                l.worker
                    .query(db, owner, "", &l.scope, l.mode, l.query.trim()),
            );
        }
    }

    fn prepare(&mut self, db: &Store, owner: &str, model: &Analysis) -> Result<()> {
        let refs = self
            .selected
            .iter()
            .map(|&i| self.choices[i].hit.clone())
            .collect();
        self.stage = Stage::Review(Preview::prepare(
            db,
            owner,
            model.endpoint(),
            &self.lookup.query,
            self.turns.last(),
            refs,
        )?);
        self.message.clear();
        Ok(())
    }

    fn poll(&mut self, db: &Store, owner: &str, model: &Analysis) -> Result<()> {
        if let Some(result) = self.lookup.pending.as_ref().and_then(Task::poll) {
            self.lookup.pending = None;
            self.choices = qa::candidates(
                db,
                owner,
                &self.lookup.scope,
                &self.lookup.query,
                self.turns.last(),
                result?,
            )?;
            if !self.manual {
                self.select_recommended();
            }
            if self.choices.is_empty() {
                self.message = "没有找到可用原文，请换个关键词或检查资料是否已启用。".into();
            } else if !self.choices.iter().any(|c| c.allowed) {
                self.message = "这些原文仅供本机查阅。可在「资料管理」核对模型处理授权。".into();
            }
        }
        if let Stage::Waiting(job) = &self.stage
            && let Some(result) = job.poll(db, owner, model.endpoint())
        {
            self.reset();
            let answer = result?;
            self.turns.push(answer);
            if self.turns.len() > 20 {
                self.turns.remove(0);
            }
            self.lookup.query.clear();
        }
        Ok(())
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        owner: &str,
        model: &Analysis,
        docs: &[Summary],
    ) {
        if let Err(e) = self.poll(db, owner, model) {
            self.message = format!("{e:#}");
        }
        let t = ui.theme();
        let width = (ui.window_size().0 * 0.39).clamp(334., 680.);
        ui.row().fill().gap(14).children(|ui| {
            ui.column()
                .w(width)
                .h_fill()
                .p(18)
                .gap(10)
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.heading("知识问答");
                        let mut auto = !self.manual;
                        if ui
                            .checkbox(&mut auto, "自动选材")
                            .disabled(!matches!(self.stage, Stage::Select))
                            .changed()
                        {
                            self.set_auto(auto, Instant::now());
                        }
                        ui.spacer();
                        if !self.turns.is_empty()
                            && ui
                                .button("新对话")
                                .small()
                                .outline()
                                .disabled(self.busy())
                                .clicked()
                        {
                            self.reset();
                            self.lookup.query.clear();
                            self.turns.clear();
                        }
                    });
                    if matches!(self.stage, Stage::Waiting(_)) {
                        ui.text(&self.lookup.query).w_fill().font_semibold();
                    } else {
                        let old = self.lookup.query.clone();
                        let (run, _) = self.lookup.controls(ui, docs, false);
                        if run {
                            self.search(db, owner);
                        } else if self.lookup.query != old {
                            self.edited(Instant::now());
                        }
                        self.run_due(db, owner, Instant::now());
                    }
                    if !self.message.is_empty() {
                        ui.text(&self.message)
                            .text_color(t.danger)
                            .w_fill()
                            .text_sm();
                    }
                    ui.separator();
                    self.history(ui, db, owner);
                });
            panel(ui, |ui| {
                if let Err(e) = self.evidence(ui, db, owner, model) {
                    self.message = format!("{e:#}");
                }
            });
        });
        if let Some(due) = self.due {
            ui.request_repaint_after(due.saturating_duration_since(Instant::now()));
        }
        if self.busy() {
            ui.request_repaint_after(Duration::from_millis(75));
        }
    }

    fn history(&mut self, ui: &mut Ui<'_>, db: &Store, owner: &str) {
        let t = ui.theme();
        if self.turns.is_empty() {
            ui.text("从资料里找答案").font_semibold();
            ui.text(if self.manual {
                "输入问题后按回车查找。勾选依据并预览，确认后才会请求模型。"
            } else {
                "输入停顿后自动查找，最多勾选 3 条相关原文。可手动调整，确认后才会请求模型。"
            })
            .w_fill()
            .muted();
            if !self.busy()
                && self.lookup.query.is_empty()
                && ui.button("安柏送了什么？").outline().clicked()
            {
                self.lookup.query = "安柏送了什么？".into();
                self.search(db, owner);
            }
            return;
        }
        ui.text("追问会带上上一问。引文已逐字匹配，请核对结论。")
            .muted()
            .text_sm()
            .w_fill();
        let busy = self.busy() || self.due.is_some();
        ui.key(
            (
                "history",
                self.turns.len(),
                &self.turns.last().unwrap().question,
            ),
            |ui| {
                ui.scroll().fill().gap(9).scrollbar_gutter().children(|ui| {
                    for (i, turn) in self.turns.iter().enumerate().rev() {
                        ui.key(i, |ui| {
                            ui.text(&turn.question)
                                .w_fill()
                                .font_semibold()
                                .text_color(t.accent)
                                .selectable();
                            if turn.claims.is_empty() {
                                ui.text("所选资料不足以回答这个问题，请补充原文。")
                                    .w_fill()
                                    .muted();
                            }
                            for claim in &turn.claims {
                                ui.text(&claim.text).w_fill().selectable();
                                ui.column()
                                    .w_fill()
                                    .bg(t.muted)
                                    .p(10)
                                    .gap(6)
                                    .rounded(8)
                                    .children(|ui| {
                                        ui.text(format!("“{}”", claim.quote)).w_fill().selectable();
                                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                                            ui.text(format!(
                                                "[{}] {}",
                                                claim.source, claim.hit.title
                                            ))
                                            .w_fill()
                                            .muted()
                                            .text_sm();
                                            if ui
                                                .button("定位原文")
                                                .small()
                                                .outline()
                                                .disabled(busy)
                                                .clicked()
                                            {
                                                match qa::readable(db, owner, &claim.hit) {
                                                    Ok(true) => {
                                                        self.stage =
                                                            Stage::Source(claim.hit.clone())
                                                    }
                                                    _ => {
                                                        self.message =
                                                            "该版本已不可用，请重新查找。".into()
                                                    }
                                                }
                                            }
                                        });
                                    });
                            }
                            ui.separator();
                        });
                    }
                });
            },
        );
    }

    fn evidence(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        owner: &str,
        model: &Analysis,
    ) -> Result<()> {
        let t = ui.theme();
        if self.busy() {
            let sending = matches!(self.stage, Stage::Waiting(_));
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.spinner();
                ui.text(if sending {
                    "正在生成回答"
                } else {
                    "正在查找原文"
                })
                .font_semibold();
                ui.spacer();
                if ui
                    .button(if sending {
                        "停止等待"
                    } else {
                        "停止查找"
                    })
                    .small()
                    .outline()
                    .clicked()
                {
                    self.reset();
                    if sending {
                        self.message = "已停止接收，无法撤回已发出的请求。".into();
                    }
                }
            });
            if !sending && let Some((n, total)) = self.lookup.worker.progress() {
                ui.text(format!("已处理 {n} / {total} 条")).muted();
            }
            return Ok(());
        }
        match &self.stage {
            Stage::Source(h) => {
                ui.heading("引用原文");
                ui.scroll().fill().gap(10).children(|ui| {
                    ui.text(format!("{} · {}", h.chapter, h.title))
                        .w_fill()
                        .font_semibold()
                        .text_color(t.accent);
                    let line = h
                        .line
                        .source_line
                        .map(|n| format!(" · 第 {n} 行"))
                        .unwrap_or_default();
                    ui.text(format!("版本 {} · 节点 #{}{line}", h.rev, h.line.id))
                        .muted()
                        .text_sm()
                        .w_fill();
                    if !h.line.scene.is_empty() {
                        ui.text(&h.line.scene).w_fill().muted();
                    }
                    ui.text(h.line.label()).w_fill().selectable();
                    source(ui, h.quest);
                    file_source(ui, h.origin.as_ref(), h.line.source_line);
                });
                if ui.button("返回选材").outline().clicked() {
                    self.stage = Stage::Select;
                }
            }
            Stage::Review(p) => {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.heading("发送预览");
                    ui.spacer();
                    ui.text("请核对隐私与费用").text_sm().muted();
                });
                ui.scroll().fill().scrollbar_gutter().gap(8).children(|ui| {
                    ui.text(format!("{} · {}", model.model, model.url))
                        .w_fill()
                        .font_semibold()
                        .text_color(t.accent);
                    ui.text("问题与原文").font_semibold();
                    ui.text(p.input()).w_fill().selectable();
                    ui.separator();
                    ui.text("系统指令").font_semibold();
                    ui.text(qa::PROMPT).w_fill().text_sm().muted().selectable();
                });
                let mut send = false;
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    if ui.button("返回选材").outline().clicked() {
                        self.stage = Stage::Select;
                    }
                    ui.spacer();
                    send = ui.button("确认发送给模型").primary().clicked();
                });
                if send && let Stage::Review(p) = std::mem::take(&mut self.stage) {
                    self.stage = Stage::Waiting(p.confirm(db, owner, model.endpoint())?);
                }
            }
            Stage::Select => {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.heading("参考原文");
                    if !self.choices.is_empty() {
                        if ui
                            .button("使用推荐")
                            .small()
                            .outline()
                            .disabled(!self.choices.iter().any(|c| c.recommended))
                            .clicked()
                        {
                            self.select_recommended();
                        }
                        if ui
                            .button("清空")
                            .small()
                            .ghost()
                            .disabled(self.selected.is_empty())
                            .clicked()
                        {
                            self.selected.clear();
                        }
                    }
                    ui.spacer();
                    ui.text(format!("已选 {} / {LIMIT}", self.selected.len()))
                        .text_sm()
                        .muted();
                });
                if self.due.is_some() {
                    ui.text("等待输入完成，可按回车立即查找。").muted().w_fill();
                    return Ok(());
                }
                if self.choices.is_empty() {
                    ui.text(
                        "仅查找已审核、未限定视频的资料。未授权模型处理的原文也可以在这里阅读。",
                    )
                    .muted()
                    .w_fill();
                    ui.separator();
                    ui.text("准备资料").font_semibold();
                    ui.text("在「文本与数据」导入笔记，或从「原神剧情」「原神资料」选取内容。到「资料管理」审核启用。").w_fill().muted();
                    return Ok(());
                }
                if self.choices.iter().any(|c| c.allowed)
                    && !self.choices.iter().any(|c| c.recommended)
                {
                    ui.text("没有足够相关的授权原文，请手动勾选或调整问题。")
                        .text_sm()
                        .muted()
                        .w_fill();
                }
                ui.scroll()
                    .fill()
                    .scrollbar_gutter()
                    .gap(10)
                    .children(|ui| {
                        for (i, c) in self.choices.iter().enumerate() {
                            let h = &c.hit;
                            ui.key((&h.owner, &h.key, h.rev, h.line.id), |ui| {
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    let mut on = self.selected.contains(&i);
                                    let disabled =
                                        !c.allowed || !on && self.selected.len() >= LIMIT;
                                    if ui
                                        .checkbox(&mut on, "")
                                        .aria_label(&h.title)
                                        .disabled(disabled)
                                        .changed()
                                    {
                                        if on {
                                            self.selected.push(i);
                                        } else {
                                            self.selected.retain(|&n| n != i);
                                        }
                                    }
                                    ui.text(format!("{} · {}", h.chapter, h.title))
                                        .text_color(t.accent)
                                        .w_fill()
                                        .font_semibold();
                                    if !c.allowed {
                                        ui.text("仅本机").text_sm().muted();
                                    } else if c.recommended {
                                        ui.text("推荐").text_sm().text_color(t.accent);
                                    }
                                });
                                ui.text(h.line.label()).selectable().w_fill();
                                ui.text(format!("v{} · #{}  {}", h.rev, h.line.id, c.reason))
                                    .text_sm()
                                    .muted()
                                    .w_fill();
                                ui.separator();
                            });
                        }
                    });
                if ui
                    .button("预览发送内容")
                    .primary()
                    .disabled(self.selected.is_empty())
                    .clicked()
                {
                    self.prepare(db, owner, model)?;
                }
            }
            Stage::Waiting(_) => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
