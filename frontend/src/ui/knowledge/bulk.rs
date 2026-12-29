use super::*;
use backend::services::review::{Review, Running};
pub(super) const PAGE: usize = 40;
#[derive(Default)]
pub(super) struct Batch {
    only_pending: bool,
    page: usize,
    selected: HashSet<String>,
    preview: Option<Preview>,
    running: Option<Running>,
}

#[derive(Default)]
struct Preview {
    docs: Vec<Summary>,
    page: usize,
    publish: bool,
    remote: bool,
}

pub(super) fn pager(ui: &mut Ui<'_>, page: &mut usize, count: usize) {
    let pages = count.div_ceil(PAGE).max(1);
    *page = (*page).min(pages - 1);
    if pages == 1 {
        return;
    }
    ui.row().w_fill().gap(6).items_center().children(|ui| {
        ui.text(format!("{} / {} 页", *page + 1, pages))
            .muted()
            .text_sm();
        ui.spacer();
        if ui
            .button("上页")
            .small()
            .outline()
            .disabled(*page == 0)
            .clicked()
        {
            *page -= 1;
        }
        if ui
            .button("下页")
            .small()
            .outline()
            .disabled(*page + 1 >= pages)
            .clicked()
        {
            *page += 1;
        }
    });
}

impl Batch {
    fn visible<'a>(&self, docs: &'a [Summary], filter: &str) -> Vec<&'a Summary> {
        let q = filter.trim();
        docs.iter()
            .filter(|d| {
                (!self.only_pending || d.head > d.live)
                    && (d.title.contains(q) || d.chapter.contains(q))
            })
            .collect()
    }
    fn choose(&self, visible: &[&Summary], time: i64) -> Vec<Summary> {
        visible
            .iter()
            .copied()
            .filter(|d| {
                d.batch_eligible(time)
                    && (self.selected.is_empty() || self.selected.contains(&d.key))
            })
            .cloned()
            .collect()
    }
    fn preview_selection(&mut self, visible: &[&Summary], time: i64) {
        let docs = self.choose(visible, time);
        self.selected = docs.iter().map(|d| d.key.clone()).collect();
        self.preview = Some(Preview {
            docs,
            ..Default::default()
        });
    }
    pub(super) fn forget(&mut self, key: &str) {
        self.selected.remove(key);
        self.preview = None;
    }
    pub(super) fn list(
        &mut self,
        ui: &mut Ui<'_>,
        docs: &[Summary],
        filter: &mut String,
        current: Option<&str>,
        busy: bool,
    ) -> Option<Summary> {
        let time = now();
        let mut open = None;
        let t = ui.theme();
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            ui.text(format!("我的资料 · {}", docs.len()))
                .font_semibold();
            ui.spacer();
            ui.badge(format!(
                "待审核 {}",
                docs.iter().filter(|d| d.head > d.live).count()
            ));
        });
        let changed = ui
            .text_input(filter)
            .w_fill()
            .icon(Icon::Search)
            .placeholder("筛选标题或章节")
            .changed();
        let toggled = ui.checkbox(&mut self.only_pending, "仅看待审核").changed();
        if changed || toggled {
            self.page = 0;
            self.selected.clear();
            self.preview = None;
        }
        let visible = self.visible(docs, filter);
        let available = visible.iter().filter(|d| d.batch_eligible(time)).count();
        let manual = visible.iter().filter(|d| d.head > d.live).count() - available;
        if !self.selected.is_empty() {
            let eligible = visible
                .iter()
                .filter(|d| d.batch_eligible(time))
                .map(|d| d.key.as_str())
                .collect::<HashSet<_>>();
            self.selected.retain(|key| eligible.contains(key.as_str()));
        }
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            let mut all = available > 0 && self.selected.len() == available;
            if ui
                .checkbox(&mut all, format!("全选待审核（{available}）"))
                .disabled(available == 0)
                .changed()
            {
                self.preview = None;
                self.selected.clear();
                if all {
                    self.selected.extend(
                        visible
                            .iter()
                            .filter(|d| d.batch_eligible(time))
                            .map(|d| d.key.clone()),
                    );
                }
            }
            ui.spacer();
            if !self.selected.is_empty() && ui.button("清空").small().ghost().clicked() {
                self.selected.clear();
                self.preview = None;
            }
        });
        if manual > 0 {
            ui.text(format!("另有 {manual} 份已停用或过期，请单独审核"))
                .text_sm()
                .muted()
                .w_fill();
        }
        pager(ui, &mut self.page, visible.len());
        ui.separator();
        ui.key((filter.as_str(), self.only_pending, self.page), |ui| {
            ui.scroll().fill().gap(6).scrollbar_gutter().children(|ui| {
                if visible.is_empty() {
                    ui.text("没有符合条件的资料").muted().text_sm();
                }
                for d in visible.iter().skip(self.page * PAGE).take(PAGE) {
                    let active = current == Some(&d.key) && self.preview.is_none();
                    ui.key(&d.key, |ui| {
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            let mut on = self.selected.contains(&d.key);
                            if ui
                                .checkbox(&mut on, "")
                                .aria_label(format!("选择 {}", d.title))
                                .disabled(!d.batch_eligible(time))
                                .changed()
                            {
                                if on {
                                    self.selected.insert(d.key.clone());
                                } else {
                                    self.selected.remove(&d.key);
                                }
                                self.preview = None;
                            }
                            let b = ui.button(&d.title).w_fill().tooltip(&d.title);
                            if (if active { b.primary() } else { b.ghost() }).clicked() {
                                open = Some((*d).clone());
                                self.preview = None;
                            }
                        });
                        let state = if d.head > d.live && !d.batch_eligible(time) {
                            "单独审核"
                        } else if d.head > d.live {
                            "待审核"
                        } else if !d.policy.active {
                            "已停用"
                        } else if d.policy.expires > 0 && d.policy.expires <= time {
                            "已过期"
                        } else {
                            "已启用"
                        };
                        ui.text(format!(
                            "{state} · {} · v{} · {} 条",
                            d.chapter, d.head, d.count
                        ))
                        .text_sm()
                        .text_color(if d.head > d.live {
                            t.accent
                        } else {
                            t.muted_foreground
                        })
                        .w_fill()
                        .truncate();
                        ui.separator();
                    });
                }
            });
        });
        let label = if self.selected.is_empty() {
            if filter.trim().is_empty() {
                format!("批量审核（全部 {available} 份）")
            } else {
                format!("批量审核（筛选结果 {available} 份）")
            }
        } else {
            format!("批量审核（已选 {} 份）", self.selected.len())
        };
        if ui
            .button(label)
            .primary()
            .w_fill()
            .disabled(busy || available == 0 || self.preview.is_some())
            .clicked()
        {
            self.preview_selection(&visible, time);
        }
        open
    }
    pub(super) fn confirming(&self) -> bool {
        self.preview.is_some()
    }
    pub(super) fn confirm(&mut self, ui: &mut Ui<'_>, busy: bool) -> bool {
        let Some(p) = &mut self.preview else {
            return false;
        };
        let n = p.docs.len();
        let updates = p.docs.iter().filter(|d| d.live > 0).count();
        let lines = p.docs.iter().map(|d| d.count).sum::<usize>();
        let shared = p
            .docs
            .iter()
            .filter(|d| {
                !d.policy.reader.is_empty() || d.policy.publish || d.policy.remote || d.policy.auto
            })
            .count();
        let t = ui.theme();
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.heading(format!("批量审核 · {n} 份"));
            ui.spacer();
            ui.badge(format!("共 {lines} 条"));
        });
        ui.text(format!(
            "首次启用 {} 份，替换旧版 {updates} 份。确认后整批加入本机检索。",
            n - updates
        ))
        .w_fill()
        .muted();
        pager(ui, &mut p.page, n);
        ui.key(("summary", p.page), |ui| {
            ui.scroll().fill().gap(8).scrollbar_gutter().children(|ui| {
                for d in p.docs.iter().skip(PAGE * p.page).take(PAGE) {
                    ui.row().w_fill().items_center().gap(10).children(|ui| {
                        ui.text(&d.title)
                            .font_semibold()
                            .w_fill()
                            .truncate()
                            .tooltip(&d.title);
                        ui.text(if d.live == 0 {
                            format!("新增 v{}", d.head)
                        } else {
                            format!("v{} → v{}", d.live, d.head)
                        })
                        .text_color(t.accent)
                        .text_sm();
                        ui.text(format!("{} 条", d.count)).text_sm().muted();
                    });
                    ui.text(&d.chapter).text_sm().muted().w_fill().truncate();
                    ui.separator();
                }
            });
        });
        ui.column()
            .w_fill()
            .p(12)
            .gap(8)
            .rounded(10)
            .bg(t.muted)
            .children(|ui| {
                ui.text("整批权限 · 默认仅本机检索").font_semibold();
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.checkbox(&mut p.publish, "允许用于公开回复");
                    ui.checkbox(&mut p.remote, "允许发送给模型处理");
                });
                ui.text("保留各自的视频范围和有效期，不向其他账号共享。审核不会发送资料。")
                    .w_fill()
                    .text_sm()
                    .muted();
                if shared > 0 {
                    ui.text(format!("{shared} 份旧版有额外授权，将按上方选择重新设置。"))
                        .text_sm()
                        .w_fill()
                        .text_color(t.accent);
                }
                if p.publish || p.remote {
                    ui.text("请确认所有选中资料都允许所选用途，包括第三方来源。")
                        .text_sm()
                        .w_fill()
                        .text_color(t.danger);
                }
            });
        let mut cancel = false;
        let mut apply = false;
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            ui.spacer();
            cancel = ui.button("返回选择").outline().clicked();
            apply = ui
                .button(format!("确认启用 {n} 份"))
                .primary()
                .disabled(busy || n == 0)
                .clicked();
        });
        if cancel {
            self.preview = None;
        }
        apply
    }

    pub(super) fn progress(&self, ui: &mut Ui<'_>) {
        let Some(r) = &self.running else { return };
        let done = r.progress();
        panel(ui, |ui| {
            ui.heading("正在批量审核");
            ui.text(format!(
                "已建立索引 {done} / {} 份 · 完成后统一生效",
                r.total()
            ))
            .w_fill();
            ui.progress(done as f64 / r.total() as f64).w_fill();
            let stopping = r.stopping();
            if ui
                .button(if stopping {
                    "正在取消…"
                } else {
                    "取消整批"
                })
                .outline()
                .disabled(stopping || done >= r.total())
                .clicked()
            {
                r.stop();
            }
        });
    }
}

impl Workspace {
    pub(in crate::ui) fn reviewing(&self) -> bool {
        self.bulk.running.is_some()
    }
    pub(super) fn begin_review(&mut self, db: &mut Store) -> Result<()> {
        ensure!(
            self.job.is_none() && !self.reviewing(),
            "请先等待当前任务结束"
        );
        let p = self.bulk.preview.take().context("请先核对本次选择")?;
        self.writer.confirm = false;
        self.notice.clear();
        let total = p.docs.len();
        match Review::start(db, &self.owner, p.docs, p.publish, p.remote)? {
            Review::Complete(result) => self.finish_review(db, total, result),
            Review::Background(run) => {
                self.bulk.running = Some(run);
                Ok(())
            }
        }
    }
    pub(in crate::ui) fn poll_review(&mut self, ui: &mut Ui<'_>, db: &Store) {
        let Some(run) = self.bulk.running.as_ref() else {
            return;
        };
        let total = run.total();
        let Some(outcome) = run.poll() else {
            ui.request_repaint_after(Duration::from_millis(100));
            return;
        };
        self.bulk.running = None;
        if let Err(e) = self.finish_review(db, total, outcome) {
            self.notice = format!("{e:#}");
        }
        ui.request_repaint_after(Duration::ZERO);
    }
    fn finish_review(&mut self, db: &Store, total: usize, outcome: Result<()>) -> Result<()> {
        self.bulk.selected.clear();
        self.bulk.page = 0;
        self.notice = match outcome {
            Ok(()) => format!("已审核并启用 {total} 份资料，可在「查证与草稿」检索"),
            Err(e) => format!("本次批量审核未完成 · {e:#}"),
        };
        let current = self.review.current.as_ref().map(|(s, _)| s.key.clone());
        self.reload_review(db, current.as_deref())?;
        if self.bulk.only_pending {
            if let Some(d) = self
                .bulk
                .visible(&self.docs, &self.review.doc_filter)
                .first()
                .copied()
                .cloned()
            {
                self.view(db, d)?;
            } else {
                self.review.current = None;
                self.review.old = None;
                self.review.history = None;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
impl Batch {
    pub(super) fn test_preview(&mut self, docs: &[Summary], open: bool) {
        *self = Self::default();
        if open {
            let visible = self.visible(docs, "");
            self.preview_selection(&visible, now());
        }
    }
}

#[test]
fn batch_review_filter_selection_and_draft_refresh() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut docs = (0..85)
        .map(|i| Document::note(&format!("蒙德 {i}"), "", "旧资料"))
        .collect::<Vec<_>>();
    docs.push(Document::note("璃月", "", "璃月"));
    db.stage_docs("guest", &docs)?;
    let key = docs[0].key();
    db.review(
        "guest",
        &key,
        1,
        &Policy {
            active: true,
            ..Default::default()
        },
    )?;
    db.stage_docs("guest", &[Document::note(&docs[0].title, "", "新资料")])?;
    let mut ws = Workspace::default();
    ws.init(&db, "guest")?;
    ws.writer.refs = db.lookup("guest", "", "旧资料", "", false)?;
    assert_eq!(ws.writer.refs.len(), 1);
    ws.writer.confirm = true;
    let b = &mut ws.bulk;
    let visible = b.visible(&ws.docs, "蒙德");
    assert_eq!(b.choose(&visible, now()).len(), 85);
    b.preview_selection(&visible, now());
    assert_eq!(b.selected.len(), 85);
    assert!(!b.selected.contains(&docs[85].key()));
    b.selected.clear();
    b.selected.insert(key.clone());
    b.selected.insert(docs[84].key());
    let chosen = b.choose(&visible, now());
    assert_eq!(chosen.len(), 2);
    b.preview = Some(Preview {
        docs: chosen,
        ..Default::default()
    });
    ws.begin_review(&mut db)?;
    assert_eq!(ws.docs.iter().filter(|d| d.live == d.head).count(), 2);
    assert!(ws.writer.stale && ws.writer.refs.is_empty() && !ws.writer.confirm);
    assert_eq!(db.lookup("guest", "", "新资料", "", false)?.len(), 1);
    assert!(db.lookup("guest", "", "璃月", "", false)?.is_empty());
    let mut sample = ws.docs.iter().find(|s| s.key == key).unwrap().clone();
    sample.head += 1;
    sample.policy.active = false;
    assert!(!sample.batch_eligible(now()));
    sample.policy.active = true;
    sample.policy.expires = 1;
    assert!(!sample.batch_eligible(now()));
    Ok(())
}

#[test]
fn batch_review_background_commit() -> Result<()> {
    let tmp = std::env::temp_dir().join(format!(
        "bili-review-ui-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp)?;
    let mut db = Store::open(tmp.join("comments.db"))?;
    let notes = (0..92)
        .map(|i| Document::note(&format!("蒙德资料 {i}"), "", "正文片段"))
        .collect::<Vec<_>>();
    db.stage_docs("guest", &notes)?;
    let icon = cpui::Bitmap::from_png(include_bytes!("../../../assets/icon.png"))?;
    let mut app = Library::new(db, backend::services::storage::Storage::under(&tmp), icon)?;
    app.nav.screen = Screen::Knowledge;
    app.kb.init(&app.db, "guest")?;
    app.kb.tab = 1;
    app.kb.bulk.test_preview(&app.kb.docs, true);
    app.kb.begin_review(&mut app.db)?;
    assert!(app.kb.reviewing());
    let mut ctx = cpui::Context::new(theme(false));
    let mut target = cpui::Offscreen::new(900., 575., 1.)?;
    let start = std::time::Instant::now();
    while app.kb.reviewing() && start.elapsed() < Duration::from_secs(8) {
        ctx.frame(&mut target, &mut app);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!app.kb.reviewing());
    assert!(app.kb.notice.contains("启用 92 份"), "{}", app.kb.notice);
    assert!(
        app.kb
            .docs
            .iter()
            .all(|d| d.policy.active && d.live == d.head && !d.policy.publish && !d.policy.remote)
    );
    assert!(app.kb.bulk.selected.is_empty());
    Ok(())
}
