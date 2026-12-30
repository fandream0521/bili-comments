use super::*;

enum DraftAction {
    Close,
    Confirm,
    Generate,
    Save,
    Copy,
}

impl Workspace {
    pub(super) fn search(&mut self, ui: &mut Ui<'_>, db: &Store, model: &Analysis) -> Result<()> {
        let mut run = false;
        let mut recommend = false;
        let mut action = None;
        let mut role_change = None;
        let mut new_hit = None;
        let mut steps = None;
        let t = ui.theme();
        let width = (ui.window_size().0 * 0.39).clamp(340., 540.);
        ui.row().fill().gap(14).children(|ui| {
            panel(ui, |ui| {
                (run, recommend) = self.lookup.controls(ui, &self.docs, !self.writer.path.is_empty());
                if self.lookup.pending.is_some() {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.spinner();
                        let status = match self.lookup.worker.progress() {
                            Some((n,total)) => format!("已处理 {n} / {total} · 新算 {}", self.lookup.worker.computed()),
                            None => "正在检索本机资料…".into(),
                        };
                        ui.text(status).muted();
                        if ui.button("停止").small().outline().clicked() { self.lookup.clear(); }
                    });
                } else if self.lookup.hits.is_empty() {
                    ui.text(if !self.lookup.feedback.is_empty() {
                        &self.lookup.feedback
                    } else if self.docs.is_empty() {
                        "选择剧情、原神资料，或导入本地文本与数据。审核启用后可以搜索。"
                    } else if self.lookup.mode == Mode::Fusion {
                        "同时查找关键词和语义相近的原文。适合带有人名、地点和专有名词的问题。"
                    } else if self.lookup.mode == Mode::Semantic {
                        "输入完整问题，本机 BGE 模型会查找意思相近的原文。首次计算较慢，可先限定章节。"
                    } else if self.lookup.mode == Mode::Hybrid {
                        "试试「安柏送了什么？」。优先完整匹配，也查短词和个人词表中的同义词。"
                    } else {
                        "用空格分隔关键词，每个词都要命中。可按章节缩小范围。"
                    })
                    .muted()
                    .w_fill();
                    if matches!(self.lookup.mode, Mode::Semantic | Mode::Fusion) {
                        ui.text("向量分批保存在本机，重启可复用。大库首次计算可能耗时较长，可先选章节。")
                            .w_fill().muted().text_sm();
                    }
                    if self.lookup.mode == Mode::Hybrid {
                        ui.text("添加同义词　到「文本与数据」新建纯文本「检索词表」，每行一组，如 侦察骑士=安柏，审核启用后生效。")
                            .w_fill().muted().text_sm();
                    }
                    if ui.button("导入原神资料").icon(Icon::Layers).outline().clicked() {
                        self.tab = 4;
                    }
                    if ui.button("导入原神剧情").icon(Icon::Layers).outline().clicked() {
                        self.tab = 2;
                    }
                    if ui.button("管理资料").outline().clicked() {
                        self.tab = 1;
                    }
                } else {
                    self.lookup.counts(ui);
                    ui.scroll().fill().gap(12).children(|ui| {
                        for (h, reason) in self.lookup.visible() {
                            ui.key((&h.owner, &h.key, h.rev, h.line.id), |ui| {
                                ui.text(format!("{} · {}", h.chapter, h.title)).text_color(t.accent).w_fill().font_semibold();
                                ui.text(format!("{}  #{} · v{}", h.line.scene, h.line.id, h.rev)).muted().text_sm().w_fill();
                                if !reason.is_empty() {
                                    ui.text(reason).text_sm().muted().w_fill();
                                }
                                ui.text(h.line.label()).w_fill().selectable();
                                ui.row().w_fill().gap(6).items_center().children(|ui| {
                                    source(ui, h.quest);
                                    file_source(ui, h.origin.as_ref(), h.line.source_line);
                                    if self.lookup.focus.is_none() && (h.quest.is_some() || !h.line.prev.is_empty() || !h.line.next.is_empty()) && ui.button("上下文").small().outline().clicked() {
                                        new_hit = Some(h.clone());
                                    }
                                    if !self.writer.path.is_empty()
                                        && ui
                                            .button("选作依据")
                                            .small()
                                            .primary()
                                            .disabled(self.generating || self.writer.refs.contains(h) || self.writer.refs.len() >= 5)
                                            .clicked()
                                    {
                                        self.writer.refs.push(h.clone());
                                        self.writer.confirm = false;
                                        self.writer.notes.clear();
                                    }
                                });
                                if self.lookup.focus.is_some() {
                                    for (name, ids) in [("上文", &h.line.prev), ("后续", &h.line.next)] {
                                        if ids.len() > 1 {
                                            ui.text(format!("{name}有 {} 条路径，分别查看", ids.len())).text_sm().text_color(t.accent);
                                        }
                                        for id in ids {
                                            match db.resolve(&self.owner, self.writer.bv(), h, *id, false) {
                                                Ok(Some(adj)) => {
                                                    ui.text(format!("{name} · {}", adj.line.label())).w_fill().selectable();
                                                    if ui.button(format!("转到 #{id}")).small().ghost().clicked() {
                                                        steps = Some(adj);
                                                    }
                                                }
                                                _ => {
                                                    ui.text(format!("{name} #{id} 暂无可读文本")).muted();
                                                }
                                            }
                                        }
                                    }
                                }
                                ui.separator();
                            });
                        }
                    });
                }
            });
            ui.column().w(width).h_fill().p(18).bg(t.surface).bordered().rounded(12).gap(10).children(|ui| {
                let w = &mut self.writer;
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.heading("回复草稿");
                    ui.spacer();
                    if !w.path.is_empty() && ui.button("结束查证").small().ghost().disabled(self.generating).clicked() {
                        action = Some(DraftAction::Close);
                    }
                });
                let (change, manage) = self.personas.picker(ui, self.generating);
                role_change = change;
                if manage {
                    self.tab = 5;
                    if self.job.is_none() {
                        self.notice.clear();
                    }
                }
                let Some(row) = w.path.last() else {
                    ui.text(&self.personas.current().style.tone).w_fill().text_sm().text_color(t.accent);
                    ui.text("打开评论详情，点击「查证与回复草稿」即可带入视频、评论和逐级上文。").w_fill().muted();
                    ui.separator();
                    ui.text("试试搜索").font_semibold();
                    for s in ["应急食品", "安柏 风之翼", "侦察骑士"] {
                        if ui.button(s).outline().clicked() {
                            self.lookup.query = s.into();
                            run = true;
                        }
                    }
                    return;
                };
                video_link(ui, &row.title, &row.bv, 14);
                if !w.complete || w.stale {
                    ui.text(if w.stale {
                        "上文或引用已失效，请重新核对资料并保存"
                    } else {
                        "缺少完整上文，仅可手写草稿"
                    })
                    .text_color(t.danger)
                    .w_fill();
                }
                ui.scroll().fill().gap(8).children(|ui| {
                    for (i, r) in w.path.iter().enumerate() {
                        let title = if i + 1 == w.path.len() { "目标" } else { "上文" };
                        ui.text(format!("{title} · {}", r.item.body)).w_fill().selectable();
                    }
                    ui.separator();
                    ui.text(format!("已选依据 · {} / 5", w.refs.len())).font_semibold();
                    let mut remove = None;
                    for (i, h) in w.refs.iter().enumerate() {
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            ui.text(format!("[{}] {} #{}", i + 1, h.title, h.line.id)).w_fill().text_color(t.accent);
                            if ui.button("移除").ghost().small().disabled(self.generating).clicked() {
                                remove = Some(i);
                            }
                        });
                        ui.text(h.line.label()).w_fill().selectable();
                    }
                    if let Some(i) = remove {
                        w.refs.remove(i);
                        w.confirm = false;
                        w.notes.clear();
                    }
                    if !w.notes.is_empty() {
                        ui.text(&w.notes).text_sm().muted().w_fill();
                    }
                    if w.confirm {
                        ui.text(format!("将向 {} 发送所选角色设定、上文和目标正文、资料与出处，替换现有草稿。请先核对隐私。", model.model))
                            .text_sm()
                            .w_fill();
                        ui.text(&model.url).muted().w_fill().truncate();
                    }
                });
                if let Some(origin) = &w.origin {
                    let different = *origin != self.personas.current().stamp();
                    let suffix = if different { " · 再次起草才会更换" } else { "" };
                    ui.text(format!("原稿 · {} v{}{suffix}", origin.name, origin.rev)).text_sm().muted().w_fill().truncate();
                }
                let lines = if ui.window_size().1 < 660. { 2 } else { 4 };
                ui.textarea(&mut w.body).multiline(lines).w_fill().disabled(self.generating).placeholder("输入回复，或选好依据后用 AI 起草");
                if w.body.trim().is_empty() {
                    w.origin = None;
                }
                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    if ui
                        .button(if w.confirm { "确认发送给模型" } else { "AI 起草" })
                        .small()
                        .outline()
                        .disabled(self.job.is_some() || w.refs.is_empty() || !w.complete)
                        .clicked()
                    {
                        action = Some(if w.confirm { DraftAction::Generate } else { DraftAction::Confirm });
                    }
                    if w.confirm {
                        if ui.button("取消").small().ghost().clicked() {
                            w.confirm = false;
                        }
                    } else {
                        ui.spacer();
                        if ui.button("保存").small().outline().disabled(self.generating).clicked() {
                            action = Some(DraftAction::Save);
                        }
                        if ui.button("复制").small().primary().disabled(w.body.trim().is_empty() || self.generating || w.stale).clicked() {
                            action = Some(DraftAction::Copy);
                        }
                    }
                });
            });
        });
        if let Some(id) = role_change {
            return self.pick_role(db, id);
        }
        if recommend {
            self.suggestions(db);
        } else if run {
            self.find(db);
        }
        if self.lookup.pending.is_none()
            && let Some(h) = new_hit.or(steps)
        {
            self.lookup.focus = Some(h);
        }
        if let Some(a) = action {
            self.write(ui, db, model, a)?;
        }
        Ok(())
    }
    fn write(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        model: &Analysis,
        action: DraftAction,
    ) -> Result<()> {
        let w = &mut self.writer;
        match action {
            DraftAction::Close => {
                *w = Writer::default();
                self.reset_search();
                self.notice.clear();
            }
            DraftAction::Confirm => {
                w.context().verify(db, &self.owner, true)?;
                ensure!(
                    !model.url.trim().is_empty() && !model.model.trim().is_empty(),
                    "请先在 设置 → AI 模型 填写地址与模型名"
                );
                w.confirm = true;
                w.endpoint = (model.url.clone(), model.model.clone());
                self.notice = format!(
                    "将向 {} 发送「{}」的全部设定、{} 条评论和 {} 条依据，生成后替换现有草稿。",
                    model.model,
                    self.personas.current().style.name,
                    w.path.len(),
                    w.refs.len(),
                );
            }
            DraftAction::Generate => {
                ensure!(
                    w.confirm && w.endpoint.0 == model.url && w.endpoint.1 == model.model,
                    "请重新确认起草"
                );
                w.confirm = false;
                self.job = Some(w.context().generate(
                    db,
                    &self.owner,
                    self.personas.current(),
                    model.endpoint(),
                )?);
                self.generating = true;
                self.notice = "模型正在起草，请稍候…".into();
            }
            DraftAction::Save => {
                w.context().verify(db, &self.owner, false)?;
                let (bv, id) = w.target().context("缺少回复目标")?;
                db.save_reply(
                    &self.owner,
                    (bv, id),
                    &w.body,
                    &w.refs,
                    &reply::version(&w.path),
                    w.origin.as_ref(),
                )?;
                w.stale = false;
                self.notice = "草稿已保存，再次打开该评论可继续编辑".into();
            }
            DraftAction::Copy => {
                w.context().verify(db, &self.owner, false)?;
                ui.copy_text(&w.body);
                self.notice = "已复制草稿，请核对后自行决定是否发布".into();
            }
        }
        Ok(())
    }
}
