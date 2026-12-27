use super::*;

#[derive(Default)]
pub(in crate::ui) struct Recent {
    key: Option<(Option<i64>, i64)>,
    rows: Vec<store::tasks::Record>,
}

impl Library {
    pub(super) fn recent_settings_activity(&mut self, ui: &mut Ui<'_>) {
        let account = self.session.accounts.current();
        let active = self.batch.active().map_or(0, |a| a.attempt);
        let key = (account.map(|a| a.id), active);
        let recent = &mut self.session.recent;
        if recent.key != Some(key) {
            recent.key = Some(key);
            recent.rows.clear();
            let uid = account.map(|a| a.identity.uid.as_str());
            match self.db.history_page(uid, 3, 0, active) {
                Ok((_, mut rows)) => {
                    rows.truncate(4);
                    recent.rows = rows;
                }
                Err(e) => self.error = e.to_string(),
            }
        }
        if recent.rows.is_empty() {
            return;
        }
        let t = ui.theme();
        card(ui, |ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.heading("最近采集记录");
                ui.text("当前身份 · 北京时间").muted().text_sm();
                ui.spacer();
                if ui
                    .button("查看全部")
                    .icon(Icon::ChevronRight)
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.tasks.open_history();
                    self.nav.link = Some(Link::Tasks);
                }
            });
            for r in &recent.rows {
                ui.key(r.id, |ui| {
                    ui.separator();
                    ui.row().w_fill().gap(18).items_center().children(|ui| {
                        ui.text(&r.time).muted().w(150);
                        ui.text(&r.state)
                            .w(65)
                            .font_medium()
                            .text_color(match r.state.as_str() {
                                "已完成" => t.accent,
                                "失败" => t.danger,
                                _ => t.muted_foreground,
                            });
                        ui.row()
                            .w_fill()
                            .children(|ui| video_link(ui, &r.title, &r.bv, 14));
                        ui.text(&r.note)
                            .w_fill()
                            .muted()
                            .truncate()
                            .tooltip(&r.note);
                        if ui.button("同步明细").outline().small().clicked() {
                            self.ledger.open(r.bv.clone(), String::new(), r.id);
                        }
                    });
                });
            }
        });
    }
}
