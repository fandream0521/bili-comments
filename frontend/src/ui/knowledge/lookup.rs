use super::*;
impl Lookup {
    pub(super) fn clear(&mut self) {
        self.worker.cancel();
        self.pending = None;
        self.hits.clear();
        self.focus = None;
        self.feedback.clear();
        self.show_repeats = false;
    }
    pub(super) fn poll(&mut self) {
        let Some(result) = self.pending.as_ref().and_then(Task::poll) else {
            return;
        };
        self.pending = None;
        match result {
            Err(e) => self.feedback = format!("{e:#}"),
            Ok(hits) if hits.is_empty() => {
                self.feedback = "没有匹配的已启用资料，试试更短的关键词或其他章节。".into()
            }
            Ok(hits) => self.hits = hits,
        }
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut Ui<'_>,
        docs: &[Summary],
        context: bool,
    ) -> (bool, bool) {
        let (mut run, mut recommend) = (false, false);
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            let r = ui
                .text_input(&mut self.query)
                .icon(Icon::Search)
                .placeholder("关键词或问题")
                .w_fill()
                .response();
            if r.changed() {
                self.clear();
            }
            let clicked = ui.button("查找").primary().clicked();
            run = r.submitted() || clicked;
            if context && ui.button("按上文推荐").outline().clicked() {
                recommend = true;
            }
        });
        let mut options = vec![(String::new(), "全部已启用资料".to_owned())];
        for d in docs {
            if d.policy.active && !options.iter().any(|(k, _)| k == &d.chapter) {
                options.push((d.chapter.clone(), d.chapter.clone()));
            }
        }
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            let mode = ui
                .select(
                    &mut self.mode,
                    &[
                        (Mode::Hybrid, "混合检索"),
                        (Mode::Exact, "精确检索"),
                        (Mode::Semantic, "语义检索"),
                        (Mode::Fusion, "融合检索"),
                    ],
                )
                .w(114)
                .aria_label("检索模式")
                .changed();
            let scope = ui
                .select(&mut self.scope, &options)
                .w_fill()
                .aria_label("限定章节")
                .changed();
            if mode || scope {
                recommend = self.query.trim().is_empty() && context;
                run = !recommend;
                self.clear();
            }
        });

        (run, recommend)
    }
    pub(super) fn counts(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            let repeats = self.hits.iter().filter(|h| h.repeated).count();
            let count = self.hits.len() - if self.show_repeats { 0 } else { repeats };
            let label = if self.query.is_empty() {
                "上文推荐"
            } else if self.hits.len() == 80 {
                "前 80 条"
            } else {
                "检索结果"
            };
            ui.text(format!("{label} · {count} 条")).text_sm().muted();
            if repeats != 0 && self.focus.is_none() {
                let toggle = if self.show_repeats {
                    "折叠重复".to_owned()
                } else {
                    format!("展开重复 {repeats} 条")
                };
                if ui.button(toggle).small().ghost().clicked() {
                    self.show_repeats = !self.show_repeats;
                }
            }
            ui.spacer();
            if self.focus.is_none()
                && let Some((_, total)) = self.worker.progress()
            {
                let new = self.worker.computed();
                ui.text(format!("复用 {} · 新算 {new}", total.saturating_sub(new)))
                    .muted()
                    .text_sm();
            }
            if self.focus.is_some() && ui.button("返回结果").small().outline().clicked() {
                self.focus = None;
            }
        });
    }
    pub(super) fn visible(&self) -> impl Iterator<Item = (&Hit, &str)> {
        let focused = self.focus.as_ref().map(|h| (h, ""));
        let lines = self
            .hits
            .iter()
            .filter(|m| self.focus.is_none() && (self.show_repeats || !m.repeated))
            .map(|m| (&m.hit, m.reason.as_str()));
        focused.into_iter().chain(lines)
    }
}
