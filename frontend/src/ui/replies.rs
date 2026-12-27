use super::*;
use anyhow::{Context, Result, ensure};
use backend::reply::schedule::{self, CASES, MONDAY, Preview, Rules, WEEK, clock};
use backend::reply::send;
use backend::store::replies::{Entry, PAGE};

#[derive(Default)]
pub(super) struct Center {
    checked: Option<send::Proof>,
    trial: usize,
    outcome: Option<send::Report>,
    owner: String,
    name: String,
    pub(super) tab: u8,
    pub(super) dirty: bool,
    count: usize,
    page: usize,
    selected: usize,
    rows: Vec<Entry>,
    last: Option<String>,
    message: String,
    paused: bool,
    form: Form,
    saved: Rules,
    docs: Vec<backend::knowledge::Summary>,
    role: String,
    case: usize,
    weekday: usize,
    at: String,
}

impl Library {
    pub(super) fn reply_center(&mut self, ui: &mut Ui<'_>) {
        self.show_replies(ui, false)
    }
    pub(super) fn reply_settings(&mut self, ui: &mut Ui<'_>) {
        self.show_replies(ui, true)
    }
    fn show_replies(&mut self, ui: &mut Ui<'_>, settings: bool) {
        let owner = self.knowledge_owner();
        let name = self
            .session
            .accounts
            .current()
            .map(|a| a.identity.name.as_str())
            .unwrap_or("");
        let c = &mut self.replies;
        if let Err(e) = c.load(&self.db, &owner, name) {
            let danger = ui.theme().danger;
            ui.text(e.to_string()).text_color(danger);
            return;
        }
        let t = ui.theme();
        let mut result = Ok(());
        ui.column()
            .fill()
            .p(if settings { 0 } else { 18 })
            .gap(12)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.heading(if settings {
                        "自动回复"
                    } else {
                        "回复中心"
                    });
                    if !settings
                        && ui
                            .tabs(
                                &mut c.tab,
                                &[
                                    (0, "提及候选"),
                                    (1, "我的草稿"),
                                    (4, "已处理"),
                                    (2, "已跳过"),
                                    (3, "规则模拟"),
                                    (6, "发布演练"),
                                ],
                            )
                            .line()
                            .changed()
                    {
                        c.reset_page();
                        c.message.clear();
                    }
                    ui.spacer();
                    ui.text(if owner == "guest" {
                        "游客".into()
                    } else {
                        format!("UID {owner}")
                    })
                    .text_sm()
                    .muted();
                    if ui
                        .button(if c.paused {
                            "恢复模拟"
                        } else {
                            "暂停全部"
                        })
                        .small()
                        .outline()
                        .clicked()
                    {
                        match self.db.pause_replies(!c.paused) {
                            Ok(()) => c.paused = !c.paused,
                            Err(e) => c.message = e.to_string(),
                        }
                    }
                });
                if c.dirty {
                    ui.request_repaint_after(Duration::ZERO);
                    return;
                }
                if !c.message.is_empty() {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.text(&c.message).text_color(t.accent).w_fill();
                        if ui
                            .button("关闭提示")
                            .icon(Icon::Close)
                            .icon_only()
                            .small()
                            .ghost()
                            .clicked()
                        {
                            c.message.clear();
                        }
                    });
                }
                if !settings && c.tab == 6 {
                    result = c.rehearsal(ui, self.collection.blocked.is_some());
                } else if settings || c.tab == 3 {
                    result = c.rules_view(
                        ui,
                        &self.db,
                        &self.catalog.videos,
                        &self.report.model,
                        self.collection.blocked.is_some(),
                    );
                } else {
                    ui.key(c.tab, |ui| {
                        result = c.inbox(ui, &self.db, &mut self.nav.link);
                    });
                }
            });
        if let Err(e) = result {
            c.message = e.to_string();
            ui.request_repaint_after(Duration::ZERO);
        }
    }
}

fn panel(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    ui.column()
        .fill()
        .bg(t.surface)
        .rounded(12)
        .bordered()
        .gap(12)
        .p(17)
        .children(f);
}

impl Center {
    fn load(&mut self, db: &Store, owner: &str, name: &str) -> Result<()> {
        if self.owner != owner || self.name != name {
            let saved = db.reply_rules(owner)?;
            *self = Self {
                owner: owner.into(),
                name: name.into(),
                tab: self.tab,
                dirty: true,
                at: "10:00".into(),
                paused: db.replies_paused()?,
                form: Form::new(&saved),
                saved,
                ..Default::default()
            };
        }
        if self.dirty {
            self.checked = None;
            self.docs = db.documents(owner)?;
            let (roles, id) = db.roles(owner)?;
            self.role = roles
                .iter()
                .find(|r| r.id == id)
                .context("请重新选择角色")?
                .style
                .name
                .clone();
            self.last = db.last_scan(owner, name)?;
            if self.tab < 3 || self.tab == 4 {
                (self.count, self.rows) = db.inbox(owner, name, self.tab, self.page)?;
                if self.rows.is_empty() && self.page > 0 {
                    self.page = self.count.saturating_sub(1) / PAGE;
                    (self.count, self.rows) = db.inbox(owner, name, self.tab, self.page)?;
                }
                self.selected = self.selected.min(self.rows.len().saturating_sub(1));
            }
            self.dirty = false;
        }
        Ok(())
    }
    fn reset_page(&mut self) {
        self.checked = None;
        self.page = 0;
        self.selected = 0;
        self.dirty = true;
    }
    fn inbox(&mut self, ui: &mut Ui<'_>, db: &Store, link: &mut Option<Link>) -> Result<()> {
        let t = ui.theme();
        let guest = self.owner == "guest";
        let mut scan = false;
        let mut skip = None;
        let mut inspect = false;
        let mut copy = false;
        let mut handled = None;
        let drafts = matches!(self.tab, 1 | 4);
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            if drafts {
                ui.text(if self.tab == 4 {
                    "仅记录你的本机标记，没有平台回执。撤销后回到我的草稿。"
                } else {
                    "在本机核对草稿后，可复制并打开视频。请自行确认浏览器账号和目标楼层。"
                })
                .text_sm()
                .muted()
                .w_fill();
                if ui.button("刷新草稿").outline().small().clicked() {
                    self.reset_page();
                }
            } else {
                ui.text(if guest {
                    "登录后可按昵称扫描已收录的评论。游客可查看自己的草稿或试用规则模拟。".into()
                } else {
                    format!(
                        "仅匹配本机正文中的 @{}，可能同名或引用，不能触发自动回复。",
                        self.name
                    )
                })
                .muted()
                .text_sm()
                .w_fill();
                if let Some(stamp) = &self.last {
                    ui.text(format!("上次扫描 {stamp}")).text_sm().muted();
                }
                scan = ui
                    .button("扫描本机评论")
                    .primary()
                    .small()
                    .disabled(guest)
                    .clicked();
            }
        });
        let width = (ui.window_size().0 * 0.36).clamp(300., 470.);
        ui.row().fill().gap(14).children(|ui| {
            ui.column().w(width).h_fill().p(14).bg(t.surface).rounded(12).bordered().gap(10).children(|ui| {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text(format!("共 {} 条", self.count)).font_semibold();
                    ui.spacer();
                    if ui.button("上页").small().outline().disabled(self.page == 0).clicked() {
                        self.page -= 1;
                        self.selected = 0;
                        self.dirty = true;
                    }
                    ui.text(format!("{} / {}", self.page + 1, self.count.div_ceil(PAGE).max(1))).text_sm().muted();
                    if ui.button("下页").small().outline().disabled((self.page + 1) * PAGE >= self.count).clicked() {
                        self.page += 1;
                        self.selected = 0;
                        self.dirty = true;
                    }
                });
                ui.separator();
                if self.rows.is_empty() {
                    ui.text(match self.tab {
                        1 => "还没有保存过回复草稿",
                        4 => "暂无已处理的草稿",
                        2 => "暂无已跳过的评论",
                        _ => "暂无待复核的提及候选",
                    })
                    .text_sm()
                    .muted()
                    .w_fill();
                }
                ui.key(self.page, |ui| {
                    ui.scroll().fill().gap(8).children(|ui| {
                        for (i, entry) in self.rows.iter().enumerate() {
                            let row = &entry.target;
                            ui.key((&row.bv, &row.item.id), |ui| {
                                let line = format!("{}  ·  {}", row.item.name.chars().take(10).collect::<String>(), row.item.time);
                                let b = ui.button(line).w_fill();
                                if (if self.selected == i { b.primary() } else { b.outline() }).clicked() {
                                    self.selected = i;
                                    self.checked = None;
                                    self.message.clear();
                                }
                                ui.text(&row.item.body).w_fill().truncate();
                                ui.text(&row.title).muted().text_sm().w_fill().truncate();
                                ui.separator();
                            });
                        }
                    });
                });
            });
            panel(ui, |ui| {
                let Some(entry) = self.rows.get(self.selected) else {
                    ui.heading("从评论到回复");
                    ui.text("在评论详情点「查证与回复草稿」，选择资料和回复角色，保存后就能在「我的草稿」继续编辑。").w_fill();
                    ui.separator();
                    ui.text("当前未接入 B 站提及通知。你可以用模拟事件检查哪些情况会被拦截，以及何时满足时间和额度要求。").w_fill().muted();
                    if ui.button("试用规则模拟").outline().clicked() {
                        self.tab = 3;
                        self.dirty = true;
                        self.message.clear();
                    }
                    return;
                };
                let row = &entry.target;
                let c = &row.item;
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text(&c.name).w_fill().font_semibold().truncate();
                    ui.badge(if self.tab == 1 {
                        "本机草稿"
                    } else if self.tab == 4 {
                        "手动标记"
                    } else if self.tab == 2 {
                        "已跳过"
                    } else {
                        "待人工复核"
                    });
                });
                video_link(ui, &row.title, &row.bv, 15);
                ui.text(format!("UID {}  ·  {}  ·  {}", c.uid, row.kind(), c.time)).text_sm().muted().w_fill();
                ui.separator();
                ui.key((&row.bv, &c.id), |ui| {
                    ui.scroll().fill().gap(10).children(|ui| {
                        if let Some(parent) = &entry.parent {
                            ui.column().w_fill().gap(6).p(12).bg(t.muted).rounded(8).children(|ui| {
                                ui.text(format!("上文 · {}", parent.item.name)).text_sm().muted().w_fill();
                                ui.text(&parent.item.body).w_fill().selectable();
                            });
                        } else if !c.root.is_empty() {
                            ui.text("未收录直接上文，请先检查原讨论。").muted().text_sm().w_fill();
                        }
                        ui.text("原评论").text_color(t.accent).font_semibold();
                        ui.text(&c.body).w_fill().selectable();
                        if drafts {
                            ui.separator();
                            ui.text(entry.role.as_ref().map(|r| format!("草稿 · {} v{}", r.name, r.rev)).unwrap_or_else(|| "草稿".into()))
                                .text_color(t.accent)
                                .font_semibold();
                            ui.text(&entry.draft).w_fill().selectable();
                        } else {
                            ui.text("本机昵称匹配 · 提及身份与来源未核验，仅供手动处理。").text_sm().muted().w_fill();
                        }
                    });
                });
                if let Some(p) = &self.checked {
                    ui.column().w_fill().gap(5).p(10).rounded(8).bg(t.muted).children(|ui| {
                        ui.text(format!("本机检查通过 · {} 字 · {} 条引用", p.body.chars().count(), p.refs.len()))
                            .font_semibold()
                            .text_color(t.accent)
                            .w_fill();
                        ui.text(format!("主楼 {} · 回复目标 {} · 站内状态待核实", p.root, p.id)).text_sm().muted().w_fill();
                    });
                    ui.row().w_fill().gap(6).children(|ui| {
                        if ui.button("返回").small().ghost().clicked() {
                            self.checked = None;
                        }
                        ui.spacer();
                        if ui.button("我已处理").small().outline().clicked() {
                            handled = Some(true);
                        }
                        if ui.button("复制并打开视频").primary().small().clicked() {
                            copy = true;
                        }
                    });
                    return;
                }
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    if !drafts && ui.button(if self.tab == 2 { "恢复" } else { "跳过" }).ghost().clicked() {
                        skip = Some(self.tab == 0);
                    }
                    if self.tab == 4 && ui.button("撤销标记").outline().clicked() {
                        handled = Some(false);
                    }
                    if self.tab == 1 && ui.button("我已处理").small().ghost().clicked() {
                        handled = Some(true);
                    }
                    ui.spacer();
                    if ui.button("原讨论").outline().clicked() {
                        *link = Some(Link::Evidence(row.bv.clone(), c.id.clone(), c.root.clone()));
                    }
                    if self.tab != 4 && ui.button(if self.tab == 1 { "继续编辑" } else { "查证与回复草稿" }).outline().clicked() {
                        *link = Some(Link::Draft(row.bv.clone(), c.id.clone()));
                    }
                    if self.tab == 1 && ui.button("发布前检查").primary().clicked() {
                        inspect = true;
                    }
                });
            });
        });
        if inspect || copy || handled.is_some() {
            let entry = &self.rows[self.selected];
            let row = &entry.target;
            if inspect || copy {
                let prior = self.checked.take();
                let proof = db.check_draft(&self.owner, &row.bv, &row.item.id)?;
                ensure!(
                    entry.draft == proof.body && row.item.uid == proof.author,
                    "正文或作者发生变化，请刷新草稿"
                );
                if copy {
                    ensure!(prior.as_ref() == Some(&proof), "确认内容已变化，请重新检查");
                    ui.copy_text(&proof.body);
                    self.checked = Some(proof);
                    video_link::open(&row.bv)?;
                    self.message =
                        "已复制并打开视频，程序没有发送评论。处理完毕后可手动标记。".into();
                } else {
                    self.message.clear();
                    self.checked = Some(proof);
                }
            } else if let Some(done) = handled {
                db.mark_handled(&self.owner, &row.bv, &row.item.id, done)?;
                self.message = if done {
                    "已移到「已处理」，可撤销本机标记"
                } else {
                    "已撤销，草稿已恢复"
                }
                .into();
                self.dirty = true;
            }
            ui.request_repaint_after(Duration::ZERO);
        }
        if scan {
            let n = db.scan_candidates(&self.owner, &self.name)?;
            self.tab = 0;
            self.reset_page();
            self.message = format!("扫描完成 · 新匹配 {n} 条，已保存草稿和跳过的项目单独列出");
        }
        if let Some(skip) = skip {
            db.skip_candidate(&self.owner, &self.rows[self.selected].target, skip)?;
            self.dirty = true;
            self.message = if skip {
                "已跳过，可在「已跳过」恢复"
            } else {
                "已恢复至提及候选"
            }
            .into();
        }
        if self.dirty {
            ui.request_repaint_after(Duration::ZERO);
        }
        Ok(())
    }
}

mod rules;
use rules::Form;
#[cfg(test)]
mod tests;
impl Center {
    fn rehearsal(&mut self, ui: &mut Ui<'_>, blocked: bool) -> Result<()> {
        let t = ui.theme();
        let mut run = false;
        ui.row().fill().gap(14).children(|ui| {
            panel(ui, |ui| {
                ui.heading("选择演练场景");
                ui.text("固定样例 · 虚构账号与楼中楼 · 独立内存库").text_sm().muted().w_fill();
                let choices = send::CASES.iter().copied().enumerate().collect::<Vec<_>>();
                if ui.select(&mut self.trial, &choices).w_fill().aria_label("发布演练场景").changed() {
                    self.outcome = None;
                }
                ui.scroll().fill().gap(10).children(|ui| {
                    ui.column().w_fill().bg(t.muted).p(14).rounded(10).gap(9).children(|ui| {
                        ui.text("主楼 #100  ·  甲").muted().text_sm();
                        ui.text("说说礼物吧");
                        ui.separator();
                        ui.text("回复目标 #101  ·  乙").text_sm().text_color(t.accent);
                        ui.text("送的是风之翼吗？");
                    });
                    ui.text("模拟草稿  ·  是风之翼。").w_fill().font_semibold();
                    ui.text("每次演练都会重新创建样例，使用固定权限和时间。不会读取真实草稿、调用模型或访问 B 站。").muted().text_sm().w_fill();
                });
                run = ui
                    .button(if blocked || self.paused { "演练已暂停" } else { "运行离线演练" })
                    .primary()
                    .w_fill()
                    .disabled(blocked || self.paused)
                    .clicked();
            });
            panel(ui, |ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.heading("演练结果");
                    ui.spacer();
                    ui.badge("离线 · 不发送");
                });
                ui.separator();
                ui.scroll().fill().gap(12).children(|ui| {
                    if let Some(r) = &self.outcome {
                        ui.text(&r.reason).font_semibold().text_color(t.accent).w_fill();
                        for (name, value) in [
                            ("模拟发送器调用", format!("{} 次", r.calls)),
                            ("重复处理保护", if r.blocked { "已占用" } else { "未占用" }.into()),
                            ("演练库暂停", if r.paused { "是" } else { "否" }.into()),
                        ] {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text(name).muted();
                                ui.spacer();
                                ui.text(value).font_semibold();
                            });
                            ui.separator();
                        }
                    } else {
                        ui.text("选择左侧场景并运行，查看检查结果和模拟调用次数。").w_fill();
                    }
                    ui.text("超时后先核对回执。若仍无法确定结果，保留目标占用，避免重复处理。").muted().w_fill();
                    ui.text("真实发布权限未核实。需要实际回复时，请在「我的草稿」检查并复制正文。").muted().w_fill();
                });
            });
        });
        if run {
            self.outcome = Some(send::rehearse(self.trial)?);
            ui.request_repaint_after(Duration::ZERO);
        }
        Ok(())
    }
}
