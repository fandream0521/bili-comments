use super::{Analysis, Color, Icon, Link, Position, Ui, video_link};
#[cfg(test)]
use anyhow::ensure;
use anyhow::{Context, Result};
use backend::services::classification::{Request, Run};
use backend::{sentiment::*, store::Store};
use cpui::{Rect, Sizing};
use std::path::Path;
#[derive(Clone, Default)]
pub(super) struct View {
    id: i64,
    creating: bool,
    filter: Option<Filter>,
    page: usize,
    metric: u8,
    position: Position,
    detail: Position,
    chart_page: usize,
}
#[derive(Default)]
pub(super) struct Panel {
    view: View,
    jobs: Vec<Job>,
    loaded: bool,
    pub dirty: bool,
    pub notice: String,
    target: String,
    overall: bool,
    sample: usize,
    size: usize,
    range: (String, String, String),
    metrics: Metrics,
    rows: Vec<Item>,
    confirm: Option<Request>,
    run: Option<Run>,
    export: Option<String>,
}
impl Panel {
    pub fn busy(&self) -> bool {
        self.run.is_some()
    }
    pub fn view(&self) -> View {
        self.view.clone()
    }
    pub fn restore(&mut self, v: View) {
        self.view = v;
        self.view.position.resume();
        self.view.detail.resume();
        self.confirm = None;
        self.dirty = true;
    }
    pub fn open(&mut self, id: i64, f: Filter) {
        self.view.id = id;
        self.view.creating = false;
        self.view.filter = Some(f);
        self.view.page = 0;
        self.view.detail = Default::default();
        self.export = None;
        self.dirty = true;
    }
    pub fn showing_job(&self) -> bool {
        self.view.id != 0 && !self.view.creating
    }
    fn select(&mut self, id: i64) {
        self.view = View {
            id,
            creating: id == 0,
            ..Default::default()
        };
        self.notice.clear();
        self.export = None;
        self.confirm = None;
        self.dirty = true;
    }
    fn refresh(&mut self, db: &Store) -> Result<()> {
        if let Some(f) = &self.view.filter {
            self.rows = db.sentiment_rows(self.view.id, f, self.view.page)?;
            if self.rows.is_empty() && self.view.page > 0 {
                self.view.page -= 1;
                self.rows = db.sentiment_rows(self.view.id, f, self.view.page)?;
            }
        } else {
            self.metrics = db.sentiment_metrics(self.view.id)?;
        }
        self.dirty = false;
        Ok(())
    }
    pub fn poll(&mut self, db: &mut Store, a: &Analysis) {
        let Some(run) = self.run.as_mut() else { return };
        let id = run.job_id();
        let result = run.step(db, a.endpoint(), |items, answers, written| {
            if id == self.view.id && !self.dirty {
                self.dirty = written != items.len()
                    || self.view.filter.is_some()
                    || !items
                        .iter()
                        .zip(answers)
                        .all(|(item, answer)| self.metrics.record(item, answer));
            }
        });
        self.notice = match result {
            Ok(None) => return,
            Ok(Some(message)) => message,
            Err(e) => format!("分类已暂停 · {e}"),
        };
        self.run = None;
        self.dirty = true;
    }
    fn start(&mut self, db: &Store, a: &Analysis, r: Request) -> Result<()> {
        let run = Run::start(db, a.endpoint(), self.view.id, r)?;
        self.jobs = db.sentiment_jobs()?;
        self.run = Some(run);
        self.notice.clear();
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &mut Store,
        bv: &str,
        from: &str,
        to: &str,
        a: &Analysis,
        dir: &Path,
        link: &mut Option<Link>,
    ) -> Result<()> {
        if !self.loaded {
            self.jobs = db.sentiment_jobs()?;
            self.target = "视频内容".into();
            self.select(self.jobs.first().map_or(0, |j| j.id));
            self.loaded = true;
        }
        let range = (bv.to_owned(), from.to_owned(), to.to_owned());
        if self.view.creating && (self.range != range || self.dirty) {
            self.size = db.sentiment_size(&Scope::new("", false, bv, from, to, 0))?;
            self.range = range;
        }
        if self.dirty && self.showing_job() {
            self.refresh(db)?;
        }
        let t = ui.theme();
        let mut result = Ok(());
        ui.column().fill().px(18).py(12).gap(10).children(|ui| {
            if !self.notice.is_empty() {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text(&self.notice).w_fill().truncate().tooltip(&self.notice).text_color(t.accent);
                    if ui.button("关闭提示").icon(Icon::Close).icon_only().small().ghost().clicked() {
                        self.notice.clear();
                    }
                });
            }
            if let Some(path) = &self.export {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text(format!("已导出 · {path}")).w_fill().truncate().tooltip(path);
                    if ui.button("复制路径").small().outline().clicked() {
                        ui.copy_text(path);
                    }
                });
            }
            if let Some(run) = &mut self.run {
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    ui.spinner();
                    ui.text(format!("任务 #{} · 本轮已处理 {} 条 · 当前批次 {} 条", run.job_id(), run.submitted(), run.pending())).w_fill();
                    if ui.button(if run.stopping() { "本批完成后暂停" } else { "暂停" }).outline().disabled(run.stopping()).clicked() {
                        run.pause();
                    }
                });
            }
            if self.view.creating {
                result = self.setup(ui, db, bv, from, to);
                return;
            }
            let Some(job) = self.jobs.iter().find(|j| j.id == self.view.id).cloned() else {
                self.select(0);
                return;
            };
            if self.view.filter.is_some() {
                result = self.review(ui, db, &job, dir, link);
                return;
            }
            let mut id = job.id;
            ui.row().w_fill().items_center().gap(9).children(|ui| {
                let options = self.jobs.iter().map(|j| (j.id, format!("#{} · {} · {}", j.id, j.scope.target, j.stamp))).collect::<Vec<_>>();
                ui.select(&mut id, &options).w_fill().aria_label("分类任务").disabled(self.busy() || self.confirm.is_some());
                if ui.button("查看原文").outline().clicked() {
                    *link = Some(Link::Sentiment(job.id, Filter::category(ALL)));
                }
                if ui.button("导出 CSV").outline().icon(Icon::Download).clicked() {
                    result = self.export_rows(db, dir, &job, &Filter::category(ALL));
                }
                if ui.button("新建任务").primary().disabled(self.busy()).clicked() {
                    self.select(0);
                }
            });
            if self.view.creating {
                return;
            }
            if id != job.id {
                self.select(id);
                return;
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let caption = format!(
                    "{} · {} · 人工标注 {} 条",
                    job.scope.caption(),
                    if job.model.is_empty() { "未绑定模型" } else { &job.model },
                    self.metrics.manual
                );
                ui.text(&caption).w_fill().text_sm().muted().truncate().tooltip(&caption);
                if !self.busy() && self.confirm.is_none() {
                    for (state, text) in [(PENDING, "AI 分类"), (FAILED, "重试失败"), (STALE, "重算过期")] {
                        let n = self.metrics.counts.0[state];
                        if n > 0 && ui.button(format!("{text} {n}")).small().outline().clicked() {
                            if a.url.is_empty() || a.model.trim().is_empty() {
                                self.notice = "请先在「设置 → AI 模型」配置接口，或点「查看原文」人工标注".into();
                            } else if !job.model.is_empty() && job.model != a.model {
                                self.notice = "此任务已绑定其他模型，请切回原模型或新建任务".into();
                            } else {
                                self.confirm = Some(Request {
                                    url: a.url.clone(),
                                    model: a.model.clone(),
                                    state,
                                    job: job.clone(),
                                });
                            }
                        }
                    }
                }
            });
            if let Some(r) = self.confirm.as_ref() {
                let n = self.metrics.counts.0[r.state];
                let (mut start, mut cancel) = (false, false);
                ui.column().p(14).w_fill().gap(8).rounded(10).bg(t.surface).bordered().children(|ui| {
                    ui.text(format!("确认使用 {} 处理 {} 条{}评论？预计 {} 批，长文本会拆批。", r.model, n, NAMES[r.state], n.div_ceil(BATCH)))
                        .font_semibold()
                        .w_fill();
                    ui.text(&r.url).w_fill().truncate().tooltip(&r.url);
                    ui.text("将发送评价对象、批内编号、正文和最多 160 字的直接上文。正文可能含个人信息。不会附加昵称、UID、视频链接或图片。离开本页后继续，暂停在本批结束时生效。")
                        .text_sm()
                        .muted()
                        .w_fill();
                    ui.row().gap(10).children(|ui| {
                        start = ui.button("确认发送并分类").primary().clicked();
                        cancel = ui.button("取消").ghost().clicked();
                    });
                });
                if start {
                    let r = self.confirm.take().unwrap();
                    result = self.start(db, a, r);
                } else if cancel {
                    self.confirm = None;
                }
            }
            if self.confirm.is_none() {
                let (_, area) = ui.scroll().fill().gap(12).scrollbar_gutter().children_with_response(|ui| {
                    charts(ui, &self.metrics, &mut self.view, link);
                });
                self.view.position.track(ui, &area);
            }
        });
        result
    }
    fn setup(
        &mut self,
        ui: &mut Ui<'_>,
        db: &mut Store,
        bv: &str,
        from: &str,
        to: &str,
    ) -> Result<()> {
        let t = ui.theme();
        let mut create = false;
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().p(22).gap(15).bg(t.surface).bordered().rounded(12).children(|ui| {
                ui.heading("新建正反面分析");
                ui.text("用上方视频和时间确定范围。任务创建后保留这份清单，新采集的评论可另建任务。").w_fill().muted();
                ui.row().w_fill().items_center().gap(16).children(|ui| {
                    ui.tabs(&mut self.overall, &[(false, "对对象的态度"), (true, "整体情绪")]).line();
                    if !self.overall {
                        ui.text_input(&mut self.target).w_fill().placeholder("评价对象，例如本次改版、某个角色或具体主张").aria_label("评价对象");
                    }
                });
                ui.text(if self.overall {
                    "判断每条评论的整体情绪，不限定一个具体对象。"
                } else {
                    "例如“视频讲得很好，但我反对改版”，对视频内容是正面，对改版是负面。"
                })
                .text_sm()
                .muted()
                .w_fill();
                ui.separator();
                ui.row().gap(12).items_center().children(|ui| {
                    ui.text("分析范围").font_semibold();
                    ui.select(&mut self.sample, &[(0usize, "全部评论"), (100, "最新 100 条"), (500, "最新 500 条"), (2000, "最新 2,000 条")])
                        .w(180)
                        .aria_label("全量或抽样");
                    let n = if self.sample == 0 { self.size } else { self.size.min(self.sample) };
                    ui.text(format!("选中 {n} / {} 条 · 使用 AI 预计 {} 批", self.size, n.div_ceil(BATCH))).text_color(t.accent);
                });
                ui.text("同一视频下每条评论计一次，不按点赞加权。先创建本机任务，可直接人工标注。只有确认使用 AI 后才会发送数据，每批最多 20 条。")
                    .text_sm()
                    .muted()
                    .w_fill();
                ui.row().gap(10).children(|ui| {
                    create = ui.button("创建本机任务").primary().disabled(self.size == 0 || (!self.overall && self.target.trim().is_empty())).clicked();
                    if let Some(j) = self.jobs.first()
                        && ui.button("返回历史任务").outline().clicked()
                    {
                        self.select(j.id);
                    }
                });
                if self.size == 0 {
                    ui.text("当前范围没有评论，请调整上方筛选或先采集视频。").muted().w_fill();
                }
            });
        });
        self.dirty = false;
        if create {
            let scope = Scope::new(&self.target, self.overall, bv, from, to, self.sample);
            let id = db.new_sentiment(&scope)?;
            self.jobs = db.sentiment_jobs()?;
            self.select(id);
        }
        Ok(())
    }
    fn export_rows(&mut self, db: &Store, dir: &Path, job: &Job, f: &Filter) -> Result<()> {
        self.export = Some(db.export_sentiment(dir, job, f)?.display().to_string());
        Ok(())
    }

    fn review(
        &mut self,
        ui: &mut Ui<'_>,
        db: &mut Store,
        job: &Job,
        dir: &Path,
        link: &mut Option<Link>,
    ) -> Result<()> {
        let filter = self.view.filter.clone().context("请选择分类")?;
        let mut next = filter.clone();
        let mut change = None;
        let mut back = false;
        let mut export = false;
        let t = ui.theme();
        ui.row().w_fill().items_center().gap(9).children(|ui| {
            back = ui
                .button("返回图表")
                .outline()
                .icon(Icon::ArrowLeft)
                .clicked();
            let title = format!(
                "#{} · {} {} {}",
                job.id, job.scope.target, filter.day, filter.video
            );
            ui.text(&title)
                .font_semibold()
                .w_fill()
                .truncate()
                .tooltip(&title);
            let opts = NAMES
                .iter()
                .enumerate()
                .map(|(i, s)| (i, *s))
                .collect::<Vec<_>>();
            ui.select(&mut next.label, &opts)
                .w(130)
                .aria_label("按分类查看");
            export = ui.button("导出当前结果").outline().clicked();
        });
        let mut page = self.view.page;
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text("人工标注优先，在同一评价对象、模式和相同内容下复用。")
                .text_sm()
                .muted();
            ui.spacer();
            if ui
                .button("上页")
                .small()
                .outline()
                .disabled(page == 0)
                .clicked()
            {
                page -= 1;
            }
            ui.text(format!("第 {} 页", page + 1)).muted().text_sm();
            if ui
                .button("下页")
                .small()
                .outline()
                .disabled(self.rows.len() <= 20)
                .clicked()
            {
                page += 1;
            }
        });
        let (_, area) = ui
            .scroll()
            .fill()
            .gap(10)
            .scrollbar_gutter()
            .children_with_response(|ui| {
                if self.rows.is_empty() {
                    ui.text("此分类下暂无评论").muted();
                }
                for r in self.rows.iter().take(20) {
                    ui.key(r.seq, |ui| {
                        ui.column()
                            .p(15)
                            .gap(9)
                            .w_fill()
                            .bg(t.surface)
                            .bordered()
                            .rounded(10)
                            .children(|ui| {
                                ui.row().w_fill().items_center().gap(10).children(|ui| {
                                    ui.text(NAMES[r.state])
                                        .text_color(colors(t.is_dark())[r.state.min(PENDING)])
                                        .font_bold();
                                    if r.manual {
                                        ui.text("人工").text_sm().muted();
                                    }
                                    video_link(ui, &r.title, &r.bv, 14);
                                    ui.text(&r.time).muted().text_sm();
                                    if ui.button("原讨论").small().outline().clicked() {
                                        *link = Some(Link::Evidence(
                                            r.bv.clone(),
                                            r.id.clone(),
                                            r.root.clone(),
                                        ));
                                    }
                                });
                                if !r.parent.is_empty() {
                                    ui.text(format!("上文 · {}", r.parent))
                                        .w_fill()
                                        .muted()
                                        .text_sm()
                                        .truncate()
                                        .tooltip(&r.parent);
                                }
                                ui.text(if r.body.is_empty() {
                                    "（无文字内容）"
                                } else {
                                    &r.body
                                })
                                .w_fill()
                                .selectable();
                                if !r.reason.is_empty() {
                                    ui.text(format!("{} · {}", NAMES[r.original], r.reason))
                                        .text_sm()
                                        .muted()
                                        .w_fill();
                                }
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    ui.text("标注为").text_sm().muted();
                                    for l in LABELS {
                                        let b = ui.button(NAMES[l as usize]).small();
                                        if (if r.manual && r.state == l as usize {
                                            b.primary()
                                        } else {
                                            b.outline()
                                        })
                                        .clicked()
                                        {
                                            change = Some((r.clone(), Some(l)));
                                        }
                                    }
                                    if r.manual
                                        && ui.button("撤销人工标注").small().ghost().clicked()
                                    {
                                        change = Some((r.clone(), None));
                                    }
                                });
                            });
                    });
                }
            });
        self.view.detail.track(ui, &area);
        if let Some((r, label)) = change {
            db.correct(job.id, &r, label)?;
            self.dirty = true;
            self.notice = if label.is_some() {
                "已更新分类和统计"
            } else {
                "已撤销人工标注"
            }
            .into();
        }
        if next != filter || page != self.view.page {
            self.view.page = if next != filter { 0 } else { page };
            self.view.filter = Some(next);
            self.view.detail = Default::default();
            self.view.detail.resume();
            self.dirty = true;
            self.export = None;
        }
        if export {
            self.export_rows(db, dir, job, &filter)?;
        }
        if back {
            self.view.filter = None;
            self.view.position.resume();
            self.export = None;
            self.dirty = true;
        }
        Ok(())
    }
}

mod charts;
use charts::{charts, colors};
#[cfg(test)]
mod tests;
