use super::*;
#[derive(Default)]
pub(super) struct Form {
    pub(super) data: Rules,
    start: String,
    end: String,
    values: [String; 9],
}
const NAMES: [&str; 9] = [
    "检查间隔",
    "触发延迟",
    "有效期",
    "最小间隔",
    "用户冷却",
    "讨论冷却",
    "每小时上限",
    "每日上限",
    "最长回复",
];
impl Form {
    pub(super) fn new(r: &Rules) -> Self {
        let fmt = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
        Self {
            data: r.clone(),
            start: fmt(r.start),
            end: fmt(r.end),
            values: [
                r.check, r.delay, r.ttl, r.gap, r.user, r.thread, r.hour, r.daily, r.max_len,
            ]
            .map(|n| n.to_string()),
        }
    }
    fn read(&self) -> Result<Rules> {
        let mut r = self.data.clone();
        r.start = clock(&self.start)?;
        r.end = clock(&self.end)?;
        let mut v = [0; 9];
        for (i, s) in self.values.iter().enumerate() {
            v[i] = s
                .trim()
                .parse()
                .with_context(|| format!("{}请填写整数", NAMES[i]))?;
        }
        [
            r.check, r.delay, r.ttl, r.gap, r.user, r.thread, r.hour, r.daily, r.max_len,
        ] = v;
        r.validate()?;
        Ok(r)
    }
    fn fields(
        &mut self,
        ui: &mut Ui<'_>,
        videos: &[Video],
        docs: &[backend::knowledge::Summary],
        model: &str,
    ) {
        let r = &mut self.data;
        let t = ui.theme();
        ui.text("允许时间 · 北京时间")
            .font_semibold()
            .text_color(t.accent);
        ui.row().w_fill().gap(9).items_center().children(|ui| {
            ui.checkbox(&mut r.all_day, "全天");
            ui.text_input(&mut self.start)
                .aria_label("开始时间")
                .w(78)
                .disabled(r.all_day);
            ui.text("至").muted();
            ui.text_input(&mut self.end)
                .aria_label("结束时间")
                .w(78)
                .disabled(r.all_day);
        });
        for group in [0..4, 4..7] {
            ui.row().w_fill().gap(10).items_center().children(|ui| {
                for i in group {
                    ui.key(i, |ui| {
                        ui.checkbox(&mut r.days[i], WEEK[i]);
                    });
                }
            });
        }
        ui.select(
            &mut r.defer,
            &[(false, "时段外转人工复核"), (true, "时段外顺延至下个窗口")],
        )
        .aria_label("时段外处理")
        .w_fill();
        ui.text("支持跨午夜，星期按窗口开始日判断。起止相同表示关闭。")
            .muted()
            .text_sm()
            .w_fill();
        ui.separator();
        ui.text("时机与冷却 · 分钟")
            .font_semibold()
            .text_color(t.accent);
        for j in [0, 2, 4, 6] {
            if j == 6 {
                ui.separator();
                ui.text("额度与长度").font_semibold().text_color(t.accent);
            }
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                for (i, &name) in NAMES.iter().enumerate().skip(j).take(2) {
                    ui.key(name, |ui| {
                        ui.text(name).text_sm().w(64);
                        ui.text_input(&mut self.values[i]).aria_label(name).w_fill();
                    });
                }
            });
        }
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            ui.text(NAMES[8]).text_sm().w(64);
            ui.text_input(&mut self.values[8])
                .aria_label(NAMES[8])
                .w(82);
            ui.text("字").muted();
        });
        ui.separator();
        ui.text("模拟范围 · 不读取资料正文")
            .font_semibold()
            .text_color(t.accent);
        let mut video = vec![("模拟视频".to_owned(), "模拟视频".to_owned())];
        video.extend(
            videos
                .iter()
                .map(|v| (v.bv.clone(), format!("{} · {}", v.bv, v.title))),
        );
        let mut knowledge = vec![("模拟资料".to_owned(), "模拟资料".to_owned())];
        knowledge.extend(
            docs.iter()
                .map(|d| (d.key.clone(), format!("{} · {}", d.chapter, d.title))),
        );
        let mut models = vec![("模拟模型".to_owned(), "模拟模型")];
        if !model.trim().is_empty() && model != "模拟模型" {
            models.push((model.to_owned(), model));
        }
        ui.select(&mut r.video, &video)
            .aria_label("视频范围")
            .w_fill();
        ui.select(&mut r.knowledge, &knowledge)
            .aria_label("资料范围")
            .w_fill();
        ui.select(&mut r.model, &models)
            .aria_label("模型名称")
            .w_fill();
        ui.text(
            "选择本机资料时检查启用、公开视频回复、模型处理、适用视频及有效期。模拟不调用模型。",
        )
        .text_sm()
        .muted()
        .w_fill();
    }
}

impl Center {
    fn preview(
        &self,
        rule: &Rules,
        videos: &[Video],
        model: &str,
        blocked: bool,
    ) -> Result<Preview> {
        if blocked || self.paused || !rule.simulate {
            return Ok(schedule::simulate(
                rule,
                self.case,
                MONDAY,
                blocked || self.paused,
            ));
        }
        let created = MONDAY + self.weekday as i64 * 86400 + clock(&self.at)? * 60;
        ensure!(
            rule.video == "模拟视频" || videos.iter().any(|v| v.bv == rule.video),
            "指定视频已移除，请重新选择"
        );
        ensure!(
            rule.model == "模拟模型" || rule.model == model,
            "模型已变更，请重新选择"
        );
        if rule.knowledge != "模拟资料" {
            let doc = self
                .docs
                .iter()
                .find(|d| d.key == rule.knowledge)
                .context("资料已移除，请重新选择")?;
            let p = &doc.policy;
            ensure!(
                p.active && p.publish && p.remote,
                "所选资料未启用或缺少公开回复及模型处理授权"
            );
            ensure!(
                p.bv.is_empty() || p.bv == rule.video,
                "所选资料不适用于该视频"
            );
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs() as i64;
            ensure!(p.expires == 0 || p.expires > now, "所选资料已过期");
        }
        Ok(schedule::simulate(rule, self.case, created, false))
    }
    pub(super) fn rules_view(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        videos: &[Video],
        model: &str,
        blocked: bool,
    ) -> Result<()> {
        let t = ui.theme();
        let mut save = false;
        let side = (ui.window_size().0 * 0.45).clamp(390., 535.);
        ui.row().fill().gap(14).children(|ui| {
            ui.column().w(side).h_fill().gap(12).p(16).rounded(12).bordered().bg(t.surface).children(|ui| {
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    ui.heading("账号规则");
                    ui.spacer();
                    ui.select(&mut self.form.data.simulate, &[(false, "关闭"), (true, "仅模拟")]).w(118).aria_label("运行模式");
                });
                ui.scroll().fill().gap(11).children(|ui| {
                    self.form.fields(ui, videos, &self.docs, model);
                });
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if ui.button("恢复默认").ghost().clicked() {
                        self.form = Form::new(&Rules::default());
                        self.message.clear();
                    }
                    ui.spacer();
                    if ui.button("撤销修改").outline().clicked() {
                        self.form = Form::new(&self.saved);
                        self.message.clear();
                    }
                    save = ui.button("保存规则").primary().clicked();
                });
            });
            panel(ui, |ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.heading("模拟预览");
                    ui.spacer();
                    if self.form.read().ok().as_ref() != Some(&self.saved) {
                        ui.badge("未保存").warning();
                    }
                    ui.badge("不发送");
                });
                let options = CASES.iter().copied().enumerate().collect::<Vec<_>>();
                ui.select(&mut self.case, &options).aria_label("模拟场景").w_fill();
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    ui.text("提及时间").muted().text_sm();
                    ui.select(&mut self.weekday, &WEEK.iter().copied().enumerate().collect::<Vec<_>>()).w(100).aria_label("提及星期");
                    ui.text_input(&mut self.at).aria_label("提及时间").w(85);
                });
                let result = self.form.read().and_then(|r| self.preview(&r, videos, model, blocked));
                ui.key(self.case, |ui| {
                    ui.scroll().fill().gap(12).children(|ui| {
                        match result {
                            Ok(result) => {
                                ui.column().w_fill().p(14).gap(8).bg(t.muted).rounded(10).children(|ui| {
                                    ui.text(result.reason).w_fill().font_semibold().text_color(if result.at.is_some() { t.accent } else { t.foreground });
                                    for step in result.steps {
                                        ui.text(step).w_fill().text_sm().muted();
                                    }
                                });
                            }
                            Err(e) => {
                                ui.text(e.to_string()).w_fill().text_color(t.danger);
                            }
                        }
                        if !self.form.data.simulate && ui.button("开启仅模拟").primary().clicked() {
                            self.form.data.simulate = true;
                        }
                        ui.text(format!("当前起草角色 · {}", self.role)).font_semibold().w_fill();
                        ui.text("使用虚构账号和通知。默认在提及时立即检查，休眠和定时检查场景按检查间隔计算。额度与冷却采用模拟记录。")
                            .text_sm()
                            .muted()
                            .w_fill();
                        ui.text("预览随修改实时更新。不会读取站内消息、调用模型、创建待发项或消耗实际额度。").text_sm().muted().w_fill();
                    });
                });
            });
        });
        if save {
            let r = self.form.read()?;
            db.save_rules(&self.owner, &r)?;
            self.saved = r;
            self.message = "已保存当前身份的规则 · 无后台任务或自动发布".into();
            ui.request_repaint_after(Duration::ZERO);
        }
        Ok(())
    }
}
