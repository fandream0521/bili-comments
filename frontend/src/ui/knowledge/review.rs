use super::*;
impl Workspace {
    pub(super) fn manage(&mut self, ui: &mut Ui<'_>, db: &mut Store) -> Result<()> {
        let t = ui.theme();
        let mut open = None;
        let mut batch = false;
        let mut apply = false;
        let mut disable = false;
        ui.row().fill().gap(14).children(|ui| {
            ui.column().w(300).h_fill().p(16).gap(10).bg(t.surface).bordered().rounded(12).children(|ui| {
                let was_confirming = self.bulk.confirming();
                open = self
                    .bulk
                    .list(ui, &self.docs, &mut self.review.doc_filter, self.review.current.as_ref().map(|(d, _)| d.key.as_str()), self.job.is_some());
                if !was_confirming && self.bulk.confirming() {
                    self.notice.clear();
                }
            });
            panel(ui, |ui| {
                if self.bulk.confirming() {
                    batch = self.bulk.confirm(ui, self.job.is_some());
                    return;
                }
                let Some((s, doc)) = &mut self.review.current else {
                    ui.heading("选择一份资料");
                    ui.text("导入后先查看正文和版本，再设置当前账号的检索与使用权限。").w_fill().muted();
                    if ui.button("导入原神剧情").outline().clicked() {
                        self.tab = 2;
                    }
                    if ui.button("导入原神资料").outline().clicked() {
                        self.tab = 4;
                    }
                    if ui.button("新建本地资料").outline().clicked() {
                        self.tab = 3;
                    }
                    return;
                };
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(&doc.title).font_bold().text_size(18).w_fill().truncate();
                    source(ui, doc.quest);
                    file_source(ui, doc.origin.as_ref(), None);
                    if doc.quest.is_none() && !doc.origin.as_ref().is_some_and(Origin::online) && ui.button("编辑").outline().small().clicked() {
                        self.local.format = doc.origin.as_ref().map_or(0, Origin::format);
                        self.local.title = doc.title.clone();
                        self.local.raw = doc.raw.clone();
                        self.local.tags = doc.tags.clone();
                        self.tab = 3;
                    }
                });
                ui.text(format!("{} · 最新 v{} · 已审核 v{} · {}", doc.chapter, s.head, s.live, doc.tags))
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate();
                let per_page = 30;
                let extent = doc.lines.len().max(self.review.old.as_ref().map_or(0, |d| d.lines.len()));
                let pages = extent.div_ceil(per_page).max(1);
                if pages > 1 {
                    ui.row().w_fill().items_center().gap(9).children(|ui| {
                        ui.text(format!("正文 {} 条 · 第 {} / {pages} 页", doc.lines.len(), self.review.review_page + 1)).muted().text_sm();
                        ui.spacer();
                        if ui.button("上页").small().outline().disabled(self.review.review_page == 0).clicked() {
                            self.review.review_page -= 1;
                        }
                        if ui.button("下页").small().outline().disabled(self.review.review_page + 1 >= pages).clicked() {
                            self.review.review_page += 1;
                        }
                    });
                }
                let skip = self.review.review_page * per_page;
                ui.key((&s.key, s.head, self.review.review_page), |ui| {
                    ui.scroll().fill().gap(9).children(|ui| {
                        if let Some(Origin::Ebook { path, commit }) = &doc.origin {
                            ui.text(format!("GI-Ebook · {path} · {}", commit.chars().take(8).collect::<String>())).text_sm().w_fill().selectable();
                            ui.text("仓库注明仅供个人学习、不可商用。公开引用、共享或交给模型前请确认使用权限。").text_sm().w_fill().muted();
                        }
                        ui.checkbox(&mut s.policy.publish, "允许用于公开回复");
                        ui.checkbox(&mut s.policy.remote, "允许发送给模型处理");
                        ui.text_input(&mut s.policy.reader).w_fill().placeholder("共享给一个本机账号 UID，留空仅自己");
                        ui.text_input(&mut s.policy.bv).w_fill().placeholder("限定 BV 号，留空适用所有视频");
                        ui.text("剩余有效天数 · 0 表示已过期，留空长期有效").text_sm().muted().w_fill();
                        ui.text_input(&mut self.review.expiry).w_fill().placeholder("长期有效");
                        ui.separator();
                        if let Some(old) = &self.review.old {
                            let prev: std::collections::HashMap<_, _> = old.lines.iter().map(|l| (l.id, l)).collect();
                            let ids: HashSet<_> = doc.lines.iter().map(|l| l.id).collect();
                            ui.text(format!(
                                "与 v{} 对比 · 新增或变更 {} 条，删除 {} 条",
                                s.head - 1,
                                doc.lines.iter().filter(|l| prev.get(&l.id).copied() != Some(l)).count(),
                                old.lines.iter().filter(|l| !ids.contains(&l.id)).count()
                            ))
                            .text_color(t.accent)
                            .w_fill();
                            for l in old.lines.iter().skip(skip).take(per_page) {
                                if !ids.contains(&l.id) {
                                    ui.text(format!("已删 · {}", l.label())).muted().w_fill();
                                }
                            }
                            for l in doc.lines.iter().skip(skip).take(per_page) {
                                if let Some(v) = prev.get(&l.id)
                                    && *v != l
                                {
                                    ui.text(format!("旧版 · {}", v.label())).w_fill().muted();
                                }
                                let color = if prev.get(&l.id).copied() == Some(l) { t.foreground } else { t.accent };
                                ui.text(l.label()).w_fill().text_color(color).selectable();
                            }
                        } else {
                            for l in doc.lines.iter().skip(skip).take(per_page) {
                                ui.text(l.label()).w_fill().selectable();
                            }
                        }
                    });
                });
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    disable = ui.button("停用并撤销共享").outline().disabled(s.live == 0 || self.job.is_some()).clicked();
                    ui.spacer();
                    apply = ui.button("审核并启用").primary().disabled(self.job.is_some()).clicked();
                });
            });
        });
        if batch {
            self.begin_review(db)?;
            ui.request_repaint_after(Duration::ZERO);
            return Ok(());
        }
        if let Some(d) = open {
            self.view(db, d)?;
        }
        if (apply || disable)
            && let Some((s, _)) = self.review.current.as_mut()
        {
            let key = s.key.clone();
            if apply {
                s.policy.active = true;
                s.policy.expires = if self.review.expiry.trim().is_empty() {
                    0
                } else if self.review.expiry == days_left(s.policy.expires)
                    && s.policy.expires > now()
                {
                    s.policy.expires
                } else {
                    let days: i64 = self
                        .review
                        .expiry
                        .trim()
                        .parse()
                        .context("请填写有效天数")?;
                    ensure!((1..=36500).contains(&days), "有效期为 1 至 36500 天");
                    now() + days * 86400
                };
                db.review(&self.owner, &key, s.head, &s.policy)?;
                self.notice = "已审核，可在查证页按关键词检索".into();
            } else {
                db.disable_doc(&self.owner, &key)?;
                self.notice = "已停用，旧版引用不再可用".into();
            }
            self.reload_review(db, Some(&key))?;
        }
        Ok(())
    }
    pub(super) fn reload_review(&mut self, db: &Store, key: Option<&str>) -> Result<()> {
        self.docs = db.documents(&self.owner)?;
        self.reset_search();
        self.writer.confirm = false;
        let w = &mut self.writer;
        let before = w.refs.len();
        let bv = w.bv().to_owned();
        w.refs.retain(|h| {
            db.resolve(&self.owner, &bv, h, h.line.id, false)
                .ok()
                .flatten()
                .as_ref()
                == Some(h)
        });
        w.stale |= w.refs.len() != before;
        if let Some(d) = self
            .docs
            .iter()
            .find(|s| Some(s.key.as_str()) == key)
            .cloned()
        {
            self.view(db, d)?;
        } else {
            self.review.current = None;
            self.review.old = None;
        }
        Ok(())
    }
}
