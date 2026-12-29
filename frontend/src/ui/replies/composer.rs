use super::*;
use backend::services::publishing::{Check, Submission};

enum Stage {
    Edit,
    Inspect(Box<Check>),
    Confirm(Box<Check>),
    Sending(Submission),
    Finished,
}

pub(in crate::ui) struct Composer {
    proof: send::Proof,
    original: String,
    author: String,
    title: String,
    account: String,
    limit: usize,
    text: String,
    stage: Stage,
    message: String,
    reviewed: bool,
    rewrite: bool,
}

impl Composer {
    pub(super) fn new(db: &Store, p: send::Proof, account: String) -> Result<Self> {
        let row = db.find(&p.bv, &p.id)?.context("原评论已移除")?;
        Ok(Self {
            limit: db.reply_rules(&p.owner)?.max_len as usize,
            title: row.title,
            original: row.item.body,
            author: row.item.name,
            account,
            text: p.body.clone(),
            proof: p,
            stage: Stage::Edit,
            message: String::new(),
            reviewed: false,
            rewrite: false,
        })
    }

    fn save(&mut self, db: &Store) -> Result<()> {
        if self.proof.body != self.text {
            self.proof = db.revise_manual(&self.proof, &self.text)?;
        }
        Ok(())
    }

    fn poll(&mut self, db: &Store) -> Result<()> {
        match &mut self.stage {
            Stage::Inspect(job) => {
                if job.poll(db)?
                    && let Stage::Inspect(done) = std::mem::replace(&mut self.stage, Stage::Edit)
                {
                    self.reviewed = false;
                    self.stage = Stage::Confirm(done);
                }
            }
            Stage::Confirm(job) => {
                job.poll(db)?;
            }
            Stage::Sending(job) => {
                if let Some(result) = job.poll(db) {
                    self.message = result.unwrap_or_else(|e| e.to_string());
                    self.stage = Stage::Finished;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn show(&mut self, ui: &mut Ui<'_>, db: &Store, accounts: &Accounts) -> Result<bool> {
        self.poll(db)?;
        let t = ui.theme();
        let count = self.text.chars().count();
        let invalid = self.text.trim().is_empty() || count > self.limit;
        let mut close = false;
        let mut save = false;
        let mut inspect = false;
        let mut confirm = false;
        let mut back = false;
        let edit = matches!(self.stage, Stage::Edit);
        let width = (ui.window_size().0 - 64.).clamp(320., 850.);
        let height = (ui.window_size().1 - 44.).min(560.);
        let lines = if ui.window_size().1 < 660. { 4 } else { 6 };
        ui.column().fill().items_center().p(22).children(|ui| {
            ui.spacer();
            ui.column().w(width).h(height).gap(14).children(|ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.heading("回复评论");
                    ui.badge(match self.stage {
                        Stage::Edit => "编辑草稿",
                        Stage::Inspect(_) => "核对中",
                        Stage::Confirm(_) => "待确认",
                        Stage::Sending(_) => "提交中",
                        Stage::Finished => "提交结果",
                    });
                    ui.spacer();
                    ui.text(format!("{}  ·  UID {}", self.account, self.proof.owner))
                        .text_sm()
                        .muted();
                });
                panel(ui, |ui| {
                    ui.text(&self.title).font_semibold().w_fill().truncate();
                    ui.text(format!(
                        "{}  ·  主楼 {}  ·  目标 {}",
                        self.proof.bv, self.proof.root, self.proof.id
                    ))
                    .text_sm()
                    .muted()
                    .w_fill();
                    ui.separator();
                    ui.scroll().fill().gap(10).children(|ui| {
                        ui.text(format!(
                            "回复 @{}   ·   UID {}",
                            self.author, self.proof.author
                        ))
                        .text_color(t.accent)
                        .font_semibold()
                        .w_fill();
                        ui.text(&self.original).w_fill().selectable();
                        if !edit {
                            ui.separator();
                            ui.text("回复正文").font_semibold().w_fill();
                            ui.text(&self.text).w_fill().selectable();
                        }
                    });
                    if edit {
                        ui.textarea(&mut self.text)
                            .multiline(lines)
                            .w_fill()
                            .placeholder("输入回复内容");
                    }
                    ui.row().w_fill().items_center().gap(10).children(|ui| {
                        ui.text(match self.stage {
                            Stage::Edit => "保存后核对站内原文，确认后才会发送。",
                            Stage::Inspect(_) => "正在核对账号、原文和楼层，尚未发送。",
                            Stage::Confirm(_) => "身份与目标已核对。确认后将公开回复一次。",
                            Stage::Sending(_) => "请勿关闭软件。结果不明时不会自动重试。",
                            Stage::Finished => "请查看下方站点结果。",
                        })
                        .muted()
                        .text_sm()
                        .w_fill();
                        let c = ui.text(format!("{count} / {}", self.limit)).text_sm();
                        if invalid {
                            c.text_color(t.danger);
                        } else {
                            c.muted();
                        }
                    });
                    if !self.message.is_empty() {
                        ui.text(&self.message)
                            .text_color(t.accent)
                            .w_fill()
                            .selectable();
                    }
                });
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    if matches!(self.stage, Stage::Finished) {
                        ui.spacer();
                        close = ui.button("返回回复中心").primary().clicked();
                    } else if edit {
                        close = ui
                            .button(if self.text == self.proof.body {
                                "返回"
                            } else {
                                "放弃修改"
                            })
                            .ghost()
                            .clicked();
                        ui.spacer();
                        if ui
                            .button("AI 起草与引用")
                            .outline()
                            .disabled(self.text != self.proof.body)
                            .tooltip("保存后返回知识库，核对资料与角色再起草")
                            .clicked()
                        {
                            self.rewrite = true;
                            close = true;
                        }
                        save = ui.button("保存草稿").outline().disabled(invalid).clicked();
                        inspect = ui
                            .button("保存并核对")
                            .primary()
                            .disabled(invalid)
                            .clicked();
                    } else if !matches!(self.stage, Stage::Sending(_)) {
                        back = ui.button("返回编辑").outline().clicked();
                        ui.spacer();
                        if matches!(self.stage, Stage::Confirm(_)) {
                            ui.checkbox(&mut self.reviewed, "已核对账号、对象和正文");
                            confirm = ui
                                .button("确认公开发送")
                                .disabled(!self.reviewed)
                                .primary()
                                .clicked();
                        }
                    }
                });
            });
            ui.spacer();
        });
        if save || inspect {
            self.save(db)?;
            self.message = "草稿已保存".into();
            if inspect {
                self.stage =
                    Stage::Inspect(Box::new(Check::start(db, accounts, self.proof.clone())?));
                self.message.clear();
            }
        } else if back {
            self.stage = Stage::Edit;
        } else if confirm
            && let Stage::Confirm(job) = std::mem::replace(&mut self.stage, Stage::Edit)
        {
            ensure!(
                self.reviewed && job.proof() == &self.proof && self.text == self.proof.body,
                "草稿已变化，请重新检查"
            );
            self.stage = Stage::Sending(job.confirm(db, accounts)?);
        }
        if !matches!(self.stage, Stage::Edit | Stage::Finished) {
            ui.request_repaint_after(Duration::from_millis(150));
        }
        Ok(close)
    }
}

impl Library {
    pub(in crate::ui) fn manual_reply_window(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(editor) = &mut self.session.editor else {
            return false;
        };
        match editor.show(ui, &self.db, &self.session.accounts) {
            Ok(false) => {}
            Ok(true) => {
                if editor.rewrite {
                    self.nav.link = Some(Link::Draft(
                        editor.proof.bv.clone(),
                        editor.proof.id.clone(),
                    ));
                }
                self.session.editor = None;
                self.replies.dirty = true;
                self.replies.paused = self.db.replies_paused().unwrap_or(true);
                if let Ok(block) = self.db.blocked() {
                    self.collection.blocked = block;
                }
                ui.request_repaint_after(Duration::ZERO);
            }
            Err(e) => {
                editor.stage = Stage::Edit;
                editor.message = e.to_string();
                ui.request_repaint_after(Duration::ZERO);
            }
        }
        true
    }
}
