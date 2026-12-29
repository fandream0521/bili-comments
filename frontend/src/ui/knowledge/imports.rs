use super::*;
use std::hash::Hash;
#[cfg(test)]
mod tests;

pub(super) trait Item: Clone + Send + 'static {
    type Key: Clone + Eq + Hash;
    const TAB: u8;
    fn key_ref(&self) -> &Self::Key;
    fn readable(&self) -> bool {
        true
    }
    fn label(&self) -> String;
    fn estimate(chosen: &[&Self]) -> String;
}

impl Item for Entry {
    type Key = String;
    const TAB: u8 = 4;
    fn key_ref(&self) -> &String {
        &self.path
    }
    fn label(&self) -> String {
        format!("{} · {}", self.category, self.name)
    }
    fn estimate(chosen: &[&Self]) -> String {
        let kb = chosen.iter().map(|e| e.bytes).sum::<usize>() as f64 / 1024.;
        if kb >= 1024. {
            format!("{:.1} MB", kb / 1024.)
        } else {
            format!("{kb:.1} KB")
        }
    }
}
impl Item for Quest {
    type Key = u64;
    const TAB: u8 = 2;
    fn key_ref(&self) -> &u64 {
        &self.id
    }
    fn readable(&self) -> bool {
        self.linked()
    }
    fn label(&self) -> String {
        self.title.clone()
    }
    fn estimate(chosen: &[&Self]) -> String {
        format!("预计 {} 行", chosen.iter().map(|q| q.lines).sum::<u64>())
    }
}

fn select<T: Item>(scope: &[&T], selected: &mut HashSet<T::Key>, on: bool) {
    for item in scope.iter().filter(|x| x.readable()) {
        if on {
            selected.insert(item.key_ref().clone());
        } else {
            selected.remove(item.key_ref());
        }
    }
}

pub(super) fn selection_bar<T: Item>(
    ui: &mut Ui<'_>,
    page: &[&T],
    matches: &[&T],
    selected: &mut HashSet<T::Key>,
    busy: bool,
) {
    ui.row().w_fill().items_center().gap(16).children(|ui| {
        for (scope, local) in [(page, true), (matches, false)] {
            let count = scope.iter().filter(|x| x.readable()).count();
            let mut all = count != 0
                && scope
                    .iter()
                    .all(|x| !x.readable() || selected.contains(x.key_ref()));
            let label = if local {
                "全选本页".to_owned()
            } else {
                format!("跨页全选（{count}）")
            };
            if ui
                .checkbox(&mut all, label)
                .disabled(busy || count == 0)
                .changed()
            {
                select(scope, selected, all);
            }
        }
    });
}

pub(super) fn checklist<T: Item>(
    ui: &mut Ui<'_>,
    items: &[T],
    selected: &mut HashSet<T::Key>,
    page: &mut usize,
    matches: impl Fn(&T) -> bool,
    busy: bool,
) -> Vec<T> {
    let all: Vec<_> = items.iter().filter(|x| x.readable()).collect();
    let t = ui.theme();
    ui.row().w_fill().items_center().gap(4).children(|ui| {
        if ui
            .button(format!("全选整个目录（{}）", all.len()))
            .small()
            .outline()
            .disabled(busy || all.len() == selected.len())
            .clicked()
        {
            select(&all, selected, true);
            *page = 0;
        }
        ui.spacer();
        if ui
            .button("清空选择")
            .small()
            .ghost()
            .disabled(busy || selected.is_empty())
            .clicked()
        {
            selected.clear();
            *page = 0;
        }
    });
    let chosen: Vec<_> = all
        .into_iter()
        .filter(|x| selected.contains(x.key_ref()))
        .collect();
    let n = chosen.len();
    let outside = chosen.iter().filter(|x| !matches(x)).count();
    ui.text(format!("已选 {n} 项 · {}", T::estimate(&chosen)))
        .font_semibold()
        .text_color(t.accent);
    let hint = if n == 0 {
        "跨页全选仅勾选筛选结果".to_owned()
    } else {
        let mut msg = format!("自动分 {} 批导入", n.div_ceil(materials::BATCH));
        if outside != 0 {
            msg.push_str(&format!(" · 含筛选外 {outside} 项"));
        }
        msg
    };
    ui.text(hint).text_sm().muted().w_fill();
    bulk::pager(ui, page, n);
    ui.key(("chosen", *page), |ui| {
        ui.scroll().fill().gap(6).scrollbar_gutter().children(|ui| {
            for item in chosen.iter().skip(*page * bulk::PAGE).take(bulk::PAGE) {
                ui.key(item.key_ref(), |ui| {
                    ui.row().w_fill().items_center().gap(5).children(|ui| {
                        let title = item.label();
                        ui.text(&title).w_fill().truncate().tooltip(&title);
                        if ui
                            .button("移除")
                            .icon(Icon::Close)
                            .icon_only()
                            .small()
                            .ghost()
                            .disabled(busy)
                            .clicked()
                        {
                            selected.remove(item.key_ref());
                        }
                    });
                });
            }
        });
    });
    if ui
        .button("导入待审核区")
        .w_fill()
        .primary()
        .disabled(busy || selected.is_empty())
        .clicked()
    {
        return chosen
            .into_iter()
            .filter(|x| selected.contains(x.key_ref()))
            .cloned()
            .collect();
    }
    Vec::new()
}

pub(super) struct Import {
    tab: u8,
    total: usize,
    done: usize,
    changed: usize,
    lines: usize,
}

impl Workspace {
    #[cfg(test)]
    pub(super) fn start_import<T: Item>(
        &mut self,
        load: Vec<T>,
        fetch: impl FnMut(Vec<T>, &dyn Fn(usize) -> bool) -> Result<Vec<Document>> + Send + 'static,
    ) {
        self.begin_import(load, |owner, items| jobs::import(owner, items, fetch));
    }
    pub(super) fn begin_import<T: Item>(
        &mut self,
        load: Vec<T>,
        start: impl FnOnce(String, Vec<T>) -> Task<Event>,
    ) {
        let total = load.len();
        if total == 0 {
            return;
        }
        self.importing = Some(Import {
            tab: T::TAB,
            total,
            done: 0,
            changed: 0,
            lines: 0,
        });
        self.notice = format!(
            "准备导入 {total} 项 · 共 {} 批",
            total.div_ceil(materials::BATCH)
        );
        self.job = Some(start(self.owner.clone(), load));
    }

    pub(super) fn stop_import(&mut self, reason: &str) {
        self.job = None;
        self.notice = reason.to_owned();
        if let Some(task) = self.importing.take() {
            self.notice = format!(
                "{reason} · 已完成 {}/{} 项，剩余 {} 项仍勾选，可重新导入",
                task.done,
                task.total,
                task.total - task.done
            );
        }
    }

    pub(super) fn progress(&mut self, n: usize) {
        if let Some(task) = &self.importing {
            let label = if task.tab == Entry::TAB {
                "原神资料"
            } else {
                "原神剧情"
            };
            self.notice = format!(
                "{label} · 第 {} / {} 批 · 正在读取第 {} / {} 项 · 已完成 {} 项",
                task.done / materials::BATCH + 1,
                task.total.div_ceil(materials::BATCH),
                task.done + n + 1,
                task.total,
                task.done
            );
        }
    }

    pub(super) fn commit_import(&mut self, db: &mut Store, receipt: jobs::Receipt) -> Result<()> {
        let jobs::Receipt {
            changed,
            docs,
            finished: finish,
        } = receipt;
        let task = self.importing.as_mut().context("找不到导入任务")?;
        task.changed += changed;
        for doc in &docs {
            if let Some(Origin::Ebook { path, .. }) = &doc.origin {
                self.books.selected.remove(path);
            } else if let Some(id) = doc.quest {
                self.quests.selected.remove(&id);
            }
            task.lines += doc.lines.len();
        }
        task.done += docs.len();

        let open = finish && self.tab == task.tab;
        let detail = if task.tab == Quest::TAB {
            format!(" · {} 条对白", task.lines)
        } else {
            String::new()
        };
        let message = format!(
            "已读取 {} 项{detail} · {} 项新增或变更，{} 项未变",
            task.done,
            task.changed,
            task.done - task.changed
        );
        if open {
            self.after_stage(db, message)?;
            let keys = docs.iter().map(Document::key).collect::<HashSet<_>>();
            if let Some(s) = self.docs.iter().find(|s| keys.contains(&s.key)).cloned() {
                self.view(db, s)?;
            }
        } else {
            self.docs = db.documents(&self.owner)?;
            if self
                .review
                .current
                .as_ref()
                .is_some_and(|(s, _)| docs.iter().any(|d| d.key() == s.key))
            {
                self.review.current = None;
                self.review.old = None;
                self.review.history = None;
            }
            self.bulk = Default::default();
            if finish {
                self.notice = message;
            }
        }
        if finish {
            self.job = None;
            self.importing = None;
        }
        Ok(())
    }
}
