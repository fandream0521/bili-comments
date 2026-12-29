use super::*;
impl Workspace {
    pub(super) fn editor(&mut self, ui: &mut Ui<'_>, db: &mut Store) -> Result<()> {
        let mut save = false;
        panel(ui, |ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.heading("本地资料");
                ui.spacer();
                ui.select(&mut self.local.format, &materials::FORMATS)
                    .w(174)
                    .aria_label("资料格式");
                if ui.button("打开本地文件").outline().clicked() {
                    ui.show_file_dialog(
                        "kb-file",
                        cpui::FileDialog::open_file().filter(
                            "UTF-8 文本与数据",
                            &["txt", "md", "markdown", "csv", "json"],
                        ),
                    );
                }
            });
            if let Some([path]) = ui.file_dialog_result("kb-file") {
                match materials::LocalInput::read(path) {
                    Ok(v) => self.local = v,
                    Err(e) => self.notice = format!("{} · {e:#}", path.display()),
                }
            }
            ui.text_input(&mut self.local.title)
                .w_fill()
                .placeholder("资料标题 · 相同格式和标题会新增版本");
            ui.text_input(&mut self.local.tags)
                .w_fill()
                .placeholder("关键词和别名，以空格分隔");
            let hint = match self.local.format {
                1 => "Markdown · 按标题保留章节，按段落检索，同一小节可查看前后文。",
                2 => {
                    "CSV · 首行填写不重复的字段名，可带单位。每行一条记录，例如 名称,等级,倍率(%)。"
                }
                3 => "JSON · 支持对象或对象数组，每个对象一条记录，保留字段名与数值。",
                _ if self.local.title.trim() == "检索词表" => {
                    "每行一组，例如「侦察骑士=安柏」。每个词 2–32 字，审核后用于本账号混合检索。"
                }
                _ => "纯文本 · 按换行分段。也可从本地打开 UTF-8 文件，大小不超过 1 MiB。",
            };
            ui.text(hint).text_sm().muted().w_fill();
            ui.textarea(&mut self.local.raw)
                .placeholder("输入正文，或打开本地文件后在这里预览、编辑")
                .w_fill()
                .h_fill();
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.text(format!(
                    "{} 字 · 保存后需审核启用",
                    self.local.raw.chars().count()
                ))
                .muted();
                ui.spacer();
                save = ui
                    .button("保存至待审核区")
                    .primary()
                    .disabled(
                        self.local.title.trim().is_empty()
                            || self.local.raw.trim().is_empty()
                            || self.job.is_some(),
                    )
                    .clicked();
            });
        });
        if save {
            let d = self.local.parse()?;
            let key = d.key();
            let n = db.stage_docs(&self.owner, &[d])?;
            self.after_stage(
                db,
                if n == 0 {
                    "内容未变，已保留原版本"
                } else {
                    "已保存，请确认内容与使用权限"
                }
                .into(),
            )?;
            if let Some(s) = self.docs.iter().find(|s| s.key == key).cloned() {
                self.view(db, s)?;
            }
            self.local = Default::default();
        }
        Ok(())
    }
}
