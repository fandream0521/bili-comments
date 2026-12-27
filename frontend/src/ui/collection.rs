use super::*;
use backend::search::Hit;
use backend::store::policy::{Block, Policy};

#[derive(Default)]
pub(super) struct Collection {
    pub blocked: Option<Block>,
    pub checking: Option<Job>,
    pub queued: Vec<Hit>,
    limit: String,
    minutes: String,
    full: bool,
    message: String,
}
impl Collection {
    pub fn new(db: &Store) -> anyhow::Result<Self> {
        let p = db.policy()?;
        Ok(Self {
            limit: p.limit.to_string(),
            minutes: p.minutes.to_string(),
            full: p.full,
            blocked: db.blocked()?,
            ..Default::default()
        })
    }
    fn save(&self, db: &Store) -> anyhow::Result<()> {
        let limit = self.limit.trim().parse().unwrap_or_default();
        let minutes = self.minutes.trim().parse().unwrap_or_default();
        db.set_policy(Policy {
            limit,
            minutes,
            full: self.full,
        })
    }
}
impl Library {
    pub(super) fn collection_settings(&mut self, ui: &mut Ui<'_>) {
        settings::columns(ui, |ui, secondary| {
            if secondary {
                self.collection_status(ui)
            } else {
                self.collection_limits(ui)
            }
        });
    }
    fn collection_limits(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let c = &mut self.collection;
        ui.column()
            .p(24)
            .w_fill()
            .gap(14)
            .bg(theme.surface)
            .bordered()
            .rounded(12)
            .children(|ui| {
                ui.heading("单次采集上限");
                ui.text("批量同步共用额度。任一上限达到时暂停，已保存的评论不重复计数。")
                    .muted()
                    .w_fill();
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.text("最多新增");
                    ui.text_input(&mut c.limit)
                        .aria_label("最多新增条数")
                        .w(110);
                    ui.text("条").muted();
                    ui.spacer();
                    ui.text("最长运行");
                    ui.text_input(&mut c.minutes)
                        .aria_label("最长分钟数")
                        .w(110);
                    ui.text("分钟").muted();
                });
                ui.separator();
                ui.heading("同步方式");
                ui.checkbox(&mut c.full, "完整复查");
                ui.text(if c.full {
                    "逐页复查站点可见的评论与回复。已暂停的完整复查会沿用本轮进度。"
                } else {
                    "优先读取最新主评论，跳过数量未变的完整讨论。增量同步可能遗漏旧楼下的新回复。"
                })
                .muted()
                .w_fill();
                ui.row().w_fill().gap(12).items_center().children(|ui| {
                    if ui.button("保存设置").primary().clicked() {
                        c.message = match c.save(&self.db) {
                            Ok(()) => "已保存，下次启动采集时生效".into(),
                            Err(e) => e.to_string(),
                        };
                    }
                    if ui.button("恢复默认").outline().clicked() {
                        let p = Policy::default();
                        c.limit = p.limit.to_string();
                        c.minutes = p.minutes.to_string();
                        c.full = p.full;
                        c.message = "已填入默认值，点击保存后生效".into();
                    }
                    ui.text(&c.message).w_fill().text_color(theme.accent);
                });
            });
    }
    fn collection_status(&mut self, ui: &mut Ui<'_>) {
        self.schedule_settings(ui);
        let theme = ui.theme();
        let c = &self.collection;
        ui.column()
            .p(22)
            .w_fill()
            .gap(10)
            .bg(theme.surface)
            .bordered()
            .rounded(12)
            .children(|ui| {
                ui.heading("暂停与恢复");
                let hint =
                    "站点限制访问时会暂停全部采集。请等待站点恢复，在评论库手动检查访问状态。";
                ui.text(hint).muted().w_fill();
                ui.text(format!("当前身份有 {} 个视频待处理", c.queued.len()))
                    .font_medium();
                if ui.button("打开采集任务").outline().clicked() {
                    self.nav.link = Some(Link::Tasks);
                }
            });
    }
    pub(super) fn reload_queue(&mut self) -> anyhow::Result<()> {
        self.session.recent = Default::default();
        self.collection.queued = self.db.queue(
            self.session
                .accounts
                .current()
                .map(|a| a.identity.uid.as_str()),
        )?;
        self.ledger
            .selected
            .retain(|bv| self.collection.queued.iter().any(|h| &h.bv == bv));
        self.collection.blocked = self.db.blocked()?;
        Ok(())
    }
    pub(super) fn poll_check(&mut self) -> anyhow::Result<()> {
        if let Some(job) = &self.collection.checking {
            let result = match job.rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("检查已中断")),
                Err(TryRecvError::Empty) => return Ok(()),
            };
            self.collection.checking = None;
            match result {
                Ok(Update::Done(s)) => {
                    self.db.set_block(None)?;
                    let _ = self.db.diagnostic("状态检查", "通过，已解除暂停");
                    self.collection.blocked = None;
                    self.status = s;
                    self.error.clear();
                }
                _ => {
                    let _ = self.db.diagnostic("状态检查", "未通过，仍保持暂停");
                    self.error = format!(
                        "{}。仍保持暂停",
                        result
                            .err()
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "未能确认访问状态".into())
                    )
                }
            }
        }
        Ok(())
    }
    pub(super) fn collection_banner(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let uid = self
            .session
            .accounts
            .current()
            .map(|a| a.identity.uid.clone());
        if let Some(block) = self.collection.blocked.clone() {
            ui.row()
                .w_fill()
                .items_center()
                .gap(12)
                .px(20)
                .py(10)
                .bg(theme.surface)
                .children(|ui| {
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.text("站点暂时限制访问，采集已暂停")
                            .font_semibold()
                            .text_color(theme.danger)
                            .tooltip(&block.reason);
                        ui.text(format!(
                            "{} · 已保存的评论不会丢失，请等待站点恢复正常访问。",
                            block.bv
                        ))
                        .text_sm()
                        .muted()
                        .w_fill();
                    });
                    if ui.button("查看本地评论").outline().clicked() {
                        self.nav.link = Some(Link::Comments(
                            if self.catalog.videos.iter().any(|v| v.bv == block.bv) {
                                block.bv.clone()
                            } else {
                                String::new()
                            },
                            0,
                        ));
                    }
                    let checking = self.collection.checking.is_some();
                    if ui
                        .button(if checking {
                            "正在检查…"
                        } else {
                            "检查访问状态"
                        })
                        .primary()
                        .disabled(checking || self.session.login.is_some())
                        .clicked()
                    {
                        self.error.clear();
                        self.collection.checking = Some(capture::check(
                            block.bv,
                            self.session.accounts.profile(),
                            uid,
                        ));
                    }
                });
        }
    }
}
