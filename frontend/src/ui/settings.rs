use super::*;
use cpui::CursorIcon;

enum Choice {
    Switch(Option<i64>),
    Login(Option<String>),
    Remove(i64),
}

impl Library {
    fn switch(&mut self, id: Option<i64>) -> anyhow::Result<()> {
        let old = self.session.accounts.current().map(|a| a.id);
        self.session.accounts.select(id)?;
        if old != id {
            let interrupted = self.identity_changed()?;
            self.status = if interrupted {
                "切换身份已停止原采集，请重新采集".into()
            } else {
                String::new()
            };
            self.error.clear();
        }
        let name = self
            .session
            .accounts
            .current()
            .map(|a| a.identity.name.as_str())
            .unwrap_or("游客");
        self.session.account_notice = format!("已切换到{name}，下次采集将使用此身份。");
        Ok(())
    }
    fn choose(&mut self, action: Choice) -> anyhow::Result<()> {
        self.session.confirm_remove = None;
        match action {
            Choice::Switch(id) => self.switch(id)?,
            Choice::Login(expected) => {
                if self.session.login.is_none() {
                    let id = self.session.accounts.reserve()?;
                    self.session.login =
                        Some(Login::start(id, self.session.accounts.dir(id), expected));
                    self.session.account_notice.clear();
                }
            }
            Choice::Remove(id) => {
                if self.session.accounts.current().is_some_and(|a| a.id == id) {
                    self.switch(None)?;
                }
                self.session.accounts.remove(id)?;
                self.session.account_notice = "已从本机移除账号，已收录的评论不受影响。".into();
            }
        }
        Ok(())
    }
    pub(super) fn poll_login(&mut self) {
        let Some(login) = self.session.login.as_ref() else {
            return;
        };
        let result = match login.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("登录窗口意外关闭")),
            Ok(result) => result,
        };
        let login = self.session.login.take().unwrap();
        let id = login.id;
        let outcome = (|| -> anyhow::Result<String> {
            if let Some(who) = result? {
                anyhow::ensure!(
                    login.expected.as_ref().is_none_or(|uid| uid == &who.uid),
                    "登录的 UID 与待更新账号不同，原账号未变更。请使用添加账号。"
                );
                let name = who.name.clone();
                self.session.accounts.save(id, who)?;
                self.identity_changed()?;
                Ok(format!("登录成功，已切换到 {name}。"))
            } else {
                Ok("已取消登录，当前身份未改变。".into())
            }
        })();
        if self.session.accounts.current().is_none_or(|a| a.id != id)
            && let Err(e) = self.session.accounts.remove(id)
        {
            self.session.account_notice = e.to_string();
            return;
        }
        self.session.account_notice = outcome.unwrap_or_else(|err| err.to_string());
    }
    pub(super) fn model_inputs(ui: &mut Ui<'_>, a: &mut Analysis) {
        use backend::services::analysis::{DEEPSEEK_URL, FLASH};
        let mut changed = ui
            .select(
                &mut a.deepseek,
                &[(false, "手动配置"), (true, "DeepSeek · 环境配置")],
            )
            .aria_label("模型来源")
            .w_fill()
            .changed();
        if changed {
            a.key.clear();
            if a.deepseek {
                a.url = DEEPSEEK_URL.into();
                a.model = FLASH.into();
            } else {
                a.url.clear();
                a.model.clear();
            }
        }
        if a.deepseek {
            ui.text("仅使用本机 DEEPSEEK_API_KEY，固定发送至 api.deepseek.com。")
                .text_sm()
                .muted()
                .w_fill();
        } else {
            ui.text("兼容 Chat Completions 的完整接口地址")
                .muted()
                .text_sm()
                .w_fill();
            if ui
                .text_input(&mut a.url)
                .placeholder("https://…/v1/chat/completions")
                .w_fill()
                .changed()
            {
                a.key.clear();
                changed = true;
            }
        }
        changed |= ui
            .text_input(&mut a.model)
            .placeholder("模型名称")
            .w_fill()
            .changed();
        if !a.deepseek {
            changed |= ui
                .text_input(&mut a.key)
                .placeholder("API Key（仅本次运行）")
                .password()
                .w_fill()
                .changed();
        }
        if changed {
            a.connection.clear();
            a.probe = None;
            a.invalidate_preview();
        }
    }
    fn model_test(&mut self, ui: &mut Ui<'_>) {
        let a = &mut self.report;
        ui.text("测试只发送一条虚构评论，可能产生少量模型费用。不会发送本机评论或知识库资料。")
            .text_sm()
            .muted()
            .w_fill();
        ui.row().w_fill().gap(12).items_center().children(|ui| {
            if a.probe.is_some() {
                ui.spinner();
                if ui.button("停止等待").outline().clicked() {
                    a.probe = None;
                    a.connection = "已停止等待，已发出的请求可能仍会计费".into();
                }
            } else if ui
                .button("测试连接")
                .primary()
                .disabled(a.model.trim().is_empty() || a.url.trim().is_empty())
                .clicked()
            {
                a.connection.clear();
                a.probe = Some(backend::services::analysis::probe(a.endpoint()));
            }
            ui.text(&a.connection).w_fill().text_sm();
        });
    }
    pub(super) fn settings_page(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let margin = ((ui.window_size().0 - 900.) / 2.).max(24.);
        ui.column().fill().px(margin).py(20).gap(16).children(|ui| {
            if ui.tabs(&mut self.nav.tab, &[(0, "账号信息"), (1, "AI 模型"),(2,"采集设置"),(5,"自动回复"),(3,"数据管理"),(4,"运行诊断")]).line().changed(){self.data.reset();}
            if self.nav.tab==5 {
                self.reply_settings(ui);
                return;
            }
            ui.scroll().fill().gap(15).children(|ui| {
                if self.nav.tab == 0 {
                    self.account_page(ui);
                    let c=backend::reply::Capabilities::default();
                    if !c.manual() && !c.automatic(){
                        ui.text("回复权限未核实 · 提及通知、原评在线读取、指定回复、结果核验及自动发布均未启用。可在评论详情查证、写草稿、复制并前往视频。").muted().w_fill();
                        if ui.button("预览自动回复规则").outline().clicked(){self.nav.link=Some(Link::Rules);}
                    }
                } else if self.nav.tab>=3 {self.maintenance(ui);} else if self.nav.tab==2 {
                    self.collection_settings(ui);
                } else {
                    ui.column().p(24).w_fill().gap(15).bg(theme.surface).bordered().rounded(12)
                        .children(|ui| {
                            ui.heading("AI 模型");
                            Self::model_inputs(ui, &mut self.report);
                            self.model_test(ui);
                            ui.text("配置仅在本次运行中生效，换号后请重新选择。主动分析或确认生成草稿时才发送正文。正反面任务经确认后分批发送评论和精简上文，草稿还会发送选中的已授权资料。")
                                .muted().w_fill();
                        });
                }
            });
        });
    }
    fn account_page(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let mut action = None;
        let busy = self.session.login.is_some();
        ui.column()
            .w_fill()
            .bg(theme.surface)
            .bordered()
            .rounded(12)
            .p(22)
            .gap(15)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.column().w_fill().gap(5).children(|ui| {
                        ui.heading("采集身份");
                        ui.text(
                            "下次启动会沿用当前身份。点击账号或游客即可切换，切换时会停止正在运行的采集。",
                        )
                        .muted()
                        .text_sm()
                        .w_fill();
                    });
                    if let Some(login) = &self.session.login {
                        ui.spinner();
                        if ui.button("取消登录").outline().clicked() {
                            login.cancel();
                        }
                    } else if ui
                        .button("登录 B 站")
                        .icon(Icon::UserPlus)
                        .primary()
                        .clicked()
                    {
                        action = Some(Choice::Login(None));
                    }
                });
                if busy {
                    ui.text("请在 B 站官方窗口扫码或登录，验证通过后会自动添加账号。")
                        .text_color(theme.accent)
                        .w_fill();
                } else if !self.session.account_notice.is_empty() {
                    ui.text(&self.session.account_notice)
                        .text_color(theme.foreground)
                        .w_fill();
                }
                let active = self.session.accounts.current().map(|a| a.id);
                if account_row(ui, None, active.is_none(), busy) {
                    action = Some(Choice::Switch(None));
                }
                ui.separator();
                ui.text(format!("已保存的账号  ·  {}", self.session.accounts.saved.len()))
                    .font_semibold();
                if self.session.accounts.saved.is_empty() {
                    ui.column()
                        .w_fill()
                        .gap(9)
                        .items_center()
                        .py(20)
                        .children(|ui| {
                            ui.icon(Icon::Users).size(30).text_color(theme.accent);
                            ui.text("还没有登录过的账号").font_medium();
                            ui.text("登录后，这里会显示昵称和 UID。").text_sm().muted();
                        });
                }
                for account in &self.session.accounts.saved {
                    let id = account.id;
                    ui.key(id, |ui| {
                        ui.row().w_fill().gap(10).items_center().children(|ui| {
                            if account_row(ui, Some(&account.identity), active == Some(id), busy) {
                                action = Some(Choice::Switch(Some(id)));
                            }
                            if ui.button("重新登录").outline().disabled(busy).clicked() {
                                action = Some(Choice::Login(Some(account.identity.uid.clone())));
                            }
                            if ui
                                .button("移除")
                                .ghost()
                                .icon(Icon::Trash)
                                .disabled(busy)
                                .clicked()
                            {
                                self.session.confirm_remove = Some(id);
                            }
                        });
                        if self.session.confirm_remove == Some(id) {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text("移除此账号及本机登录数据？已收录的评论会保留。")
                                    .w_fill();
                                if ui.button("取消").outline().clicked() {
                                    self.session.confirm_remove = None;
                                }
                                if ui.button("确认移除").primary().clicked() {
                                    action = Some(Choice::Remove(id));
                                }
                            });
                        }
                    });
                }
            });
        ui.row()
            .w_fill()
            .gap(9)
            .px(5)
            .items_center()
            .children(|ui| {
                ui.icon(Icon::Shield).size(17).text_color(theme.accent);
                ui.text(
                    "登录窗口最多等待 10 分钟。各账号在本机分开保存，免登录时长由 B 站决定。采集前会核对身份，失效后请点“重新登录”。",
                )
                .muted()
                .text_sm()
                .w_fill();
            });
        if let Some(choice) = action
            && let Err(e) = self.choose(choice)
        {
            self.session.account_notice = e.to_string();
        }
    }
}
fn account_row(
    ui: &mut Ui<'_>,
    who: Option<&backend::accounts::Identity>,
    active: bool,
    busy: bool,
) -> bool {
    let name = who.map(|u| u.name.as_str()).unwrap_or("游客");
    let sub = who
        .map(|u| format!("UID  {}", u.uid))
        .unwrap_or_else(|| "仅采集无需登录即可查看的评论".into());
    let theme = ui.theme();
    let color = if active {
        layout::highlight(theme)
    } else {
        theme.muted
    };
    let (_, hit) = ui
        .row()
        .w_fill()
        .p(14)
        .gap(14)
        .items_center()
        .bg(color)
        .rounded(10)
        .hover(|s| s.bg(theme.surface.mix(theme.accent, 0.17)))
        .children_with_response(|ui| {
            if who.is_some() {
                ui.avatar(name)
                    .size(40)
                    .bg(theme.accent)
                    .text_color(theme.accent_foreground);
            } else {
                ui.row().p(10).rounded(22).bg(theme.surface).children(|ui| {
                    ui.icon(Icon::Globe).size(21).text_color(theme.accent);
                });
            }
            ui.column().gap(4).w_fill().children(|ui| {
                ui.text(name)
                    .font_semibold()
                    .text_size(16)
                    .truncate()
                    .w_fill();
                ui.text(sub).muted().text_sm();
            });
            if active {
                ui.badge("使用中").icon(Icon::Check).success();
            } else {
                ui.text("点击切换").text_color(theme.accent).text_sm();
            }
        });
    if hit.hovered() && !busy {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked() && !busy
}
