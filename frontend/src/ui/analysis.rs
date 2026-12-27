use super::*;
use backend::{
    services::{analysis as service, tasks::Task},
    store::reports::Report,
};

mod archive;
#[cfg(test)]
mod tests;
use archive::Archive;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Panel {
    #[default]
    Setup,
    Review,
    Running,
    Result,
    Saved,
}
struct Preview {
    rows: Vec<Row>,
    included: Vec<bool>,
    page: usize,
    caption: String,
    filter: backend::services::comments::Scope,
}
impl Preview {
    fn new(rows: &[Row], caption: String, filter: backend::services::comments::Scope) -> Self {
        Self {
            rows: rows.to_vec(),
            included: rows
                .iter()
                .map(|r| !ai::content(&r.item.body).is_empty())
                .collect(),
            page: 0,
            caption,
            filter,
        }
    }
    fn selected(&self) -> Vec<Row> {
        self.rows
            .iter()
            .zip(&self.included)
            .filter(|(_, checked)| **checked)
            .map(|(row, _)| row.clone())
            .collect()
    }
}
#[derive(Default)]
pub(super) struct Workspace {
    panel: Panel,
    size: usize,
    preview: Option<Preview>,
    pending: Option<Report>,
    result: Option<Report>,
    saved: Option<i64>,
    notice: String,
    source_error: Option<(usize, String)>,
    archive: Archive,
}

impl Analysis {
    pub(super) fn invalidate_preview(&mut self) {
        self.work.preview = None;
        if self.work.panel == Panel::Review {
            self.work.panel = Panel::Setup;
        }
    }
    fn return_to_input(&mut self, notice: String) {
        self.task = None;
        self.work.pending = None;
        self.work.panel = if self.work.preview.is_some() {
            Panel::Review
        } else {
            Panel::Setup
        };
        self.work.notice = notice;
    }
    pub(super) fn poll(&mut self) {
        if let Some(r) = self.probe.as_ref().and_then(Task::poll) {
            self.probe = None;
            self.connection = r.unwrap_or_else(|e| format!("连接失败 · {e}"));
        }
        if let Some(r) = self.task.as_ref().and_then(Task::poll) {
            self.task = None;
            let Some(mut report) = self.work.pending.take() else {
                return;
            };
            match r {
                Ok(text) => {
                    self.work.preview = None;
                    report.text = text;
                    self.work.source_error = None;
                    self.work.result = Some(report);
                    self.work.saved = None;
                    self.work.panel = Panel::Result;
                    self.work.notice.clear();
                }
                Err(e) => {
                    self.return_to_input(format!("分析失败 · {e}"));
                }
            }
        }
    }
    fn start(&mut self, rows: Vec<Row>, scope: String) {
        let title = if self.remote {
            format!("{} · {}", ai::TEMPLATES[self.template], self.model.trim())
        } else {
            "本地词频与重复表达".into()
        };
        self.work.pending = Some(Report::new(title, scope, String::new(), &rows));
        self.task = Some(if self.remote {
            service::analyze(self.endpoint(), self.template, &rows)
        } else {
            service::local(rows)
        });
        // Retain exclusions until success, a scope change or an explicit return.
        self.work.panel = Panel::Running;
        self.work.notice.clear();
    }
    fn setup(&mut self, ui: &mut Ui<'_>, v: &mut CommentsView) -> bool {
        let mut changed = false;
        ui.tabs(&mut self.remote, &[(false, "本地分析"), (true, "远程模型")])
            .line();
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            changed = ui
                .select(&mut v.popular, &[(false, "最近入库"), (true, "获赞最多")])
                .aria_label("抽样方式")
                .w_fill()
                .changed();
            ui.select(
                &mut self.work.size,
                &[(0usize, "100 条"), (1, "50 条"), (2, "20 条")],
            )
            .aria_label("样本上限")
            .w(108);
        });
        let limit = [100, 50, 20][self.work.size];
        let n = v.sample.len().min(limit);
        let scope = caption(v);
        ui.text(format!("候选 {n} / {} 条 · {scope}", v.total))
            .muted()
            .text_sm()
            .w_fill();
        if self.remote {
            ui.select(
                &mut self.template,
                &[
                    (0usize, ai::TEMPLATES[0]),
                    (1, ai::TEMPLATES[1]),
                    (2, ai::TEMPLATES[2]),
                ],
            )
            .aria_label("分析模板")
            .w_fill();
            Library::model_inputs(ui, self, false);
            ui.text("下一步可排除评论，确认后才会向模型提交。")
                .muted()
                .text_sm()
                .w_fill();
        } else {
            ui.text("在本机统计常见词组、重复表达和相似评论。样本仅代表所选范围。")
                .muted()
                .text_sm()
                .w_fill();
        }
        let disabled = changed
            || v.pending.is_some()
            || v.query_failed
            || n == 0
            || self.remote && (self.model.trim().is_empty() || self.url.trim().is_empty());
        if ui
            .button(if self.remote {
                "预览发送内容"
            } else {
                "开始本地分析"
            })
            .primary()
            .w_fill()
            .disabled(disabled)
            .clicked()
        {
            let rows = &v.sample[..n];
            self.work.notice.clear();
            if self.remote {
                self.work.preview = Some(Preview::new(rows, scope, v.scope()));
                self.work.panel = Panel::Review;
            } else {
                self.start(rows.to_vec(), format!("{n} / {} 条 · {scope}", v.total));
            }
        }
        if self.work.result.is_some() && ui.button("回看上次报告").outline().w_fill().clicked()
        {
            self.work.panel = Panel::Result;
            self.work.notice.clear();
        }
        changed
    }
    fn review(&mut self, ui: &mut Ui<'_>) {
        let Some(p) = &mut self.work.preview else {
            self.work.panel = Panel::Setup;
            return;
        };
        let n = p.included.iter().filter(|v| **v).count();
        ui.text(format!(
            "已选 {n} / {} 条 · {}",
            p.rows.len(),
            ai::TEMPLATES[self.template]
        ))
        .font_semibold()
        .w_fill();
        ui.text(&p.caption).text_sm().muted().w_fill();
        ui.text(format!("{} · {}", self.model, self.url))
            .text_sm()
            .w_fill()
            .selectable();
        ui.text("只发送勾选的正文与编号，请先排除隐私内容。")
            .text_sm()
            .muted()
            .w_fill();
        ui.row().w_fill().gap(6).items_center().children(|ui| {
            if ui.button("返回").outline().small().clicked() {
                self.work.notice.clear();
                self.work.panel = Panel::Setup;
            }
            if ui.button("全选文字").ghost().small().clicked() {
                for (flag, row) in p.included.iter_mut().zip(&p.rows) {
                    *flag = !ai::content(&row.item.body).is_empty();
                }
            }
            if ui.button("清空").ghost().small().clicked() {
                p.included.fill(false);
            }
        });
        archive::pages(ui, &mut p.page, p.rows.len().div_ceil(10));
        let mut number = p.included.iter().take(p.page * 10).filter(|v| **v).count();
        for (i, row) in p.rows.iter().enumerate().skip(p.page * 10).take(10) {
            ui.key(i, |ui| {
                ui.separator();
                let text = ai::content(&row.item.body);
                if text.is_empty() {
                    ui.text("无文字，已排除").muted().text_sm();
                } else {
                    ui.checkbox(&mut p.included[i], "发送");
                    if p.included[i] {
                        number += 1;
                    }
                    let prefix = if p.included[i] {
                        format!("[{number}] ")
                    } else {
                        String::new()
                    };
                    ui.text(format!("{prefix}{text}"))
                        .selectable()
                        .w_fill()
                        .text_sm();
                }
            });
        }
        ui.separator();
        let n = p.included.iter().filter(|v| **v).count();
        ui.text("将提交所有页面勾选的文字。模型服务可能收费。")
            .text_sm()
            .muted()
            .w_fill();
        if ui
            .button(format!("确认发送 {n} 条"))
            .primary()
            .disabled(n == 0)
            .w_fill()
            .clicked()
        {
            let rows = p.selected();
            let caption = format!("{n} 条 · {}", p.caption);
            self.start(rows, caption);
            return;
        }
        if self.work.panel != Panel::Review {
            self.work.preview = None;
        }
    }
}
fn caption(v: &CommentsView) -> String {
    let q = v.scope();
    let mut parts = vec![
        if q.bv.is_empty() {
            "全部视频".into()
        } else {
            q.bv
        },
        if v.popular {
            "获赞最多".into()
        } else {
            "最近入库".into()
        },
    ];
    if !q.uid.is_empty() {
        parts.push("限定用户".into());
    }
    if !q.text.is_empty() {
        parts.push(if q.thread {
            "单个讨论".into()
        } else {
            "关键词筛选".into()
        });
    }
    if !q.from.is_empty() {
        parts.push(format!("{} 至 {} 前", q.from, q.to));
    }
    if !q.source.is_empty() {
        parts.push(q.source);
    }
    parts.join(" · ")
}

impl Library {
    pub(super) fn analysis(&mut self, ui: &mut Ui<'_>) {
        let owner = self.knowledge_owner();
        let a = &mut self.report;
        if let Some(p) = &a.work.preview
            && p.filter != self.comments_view.scope()
        {
            a.invalidate_preview();
            a.work.notice = "筛选条件已改变，请重新核对样本".into();
        }
        let mut refresh = false;
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            ui.heading("AI 分析");
            ui.spacer();
            if a.work.panel != Panel::Running && a.work.panel != Panel::Review {
                let saved = a.work.panel == Panel::Saved;
                if ui
                    .button(if saved { "新分析" } else { "历史" })
                    .small()
                    .ghost()
                    .clicked()
                {
                    a.work.notice.clear();
                    if saved {
                        a.work.archive.cancel();
                        a.work.panel = Panel::Setup;
                    } else {
                        a.work.archive.reload(&self.db, &owner);
                        a.work.panel = Panel::Saved;
                    }
                }
            }
            if ui.button("关闭").small().ghost().clicked() {
                if a.work.panel == Panel::Saved {
                    a.work.archive.cancel();
                    a.work.panel = Panel::Setup;
                }
                a.open = false;
            }
        });
        ui.key(a.work.panel as u8, |ui| {
            ui.scroll().fill().gap(10).children(|ui| {
                if !a.work.notice.is_empty() {
                    ui.text(&a.work.notice).text_sm().w_fill().selectable();
                }
                match a.work.panel {
                    Panel::Setup => refresh = a.setup(ui, &mut self.comments_view),
                    Panel::Review => a.review(ui),
                    Panel::Running => {
                        ui.spinner();
                        ui.text("正在分析固定样本…").font_medium();
                        if a.remote {
                            ui.text("已发送的请求可能计费，停止等待会丢弃结果。")
                                .w_fill()
                                .muted()
                                .text_sm();
                        }
                        if ui.button("停止等待").outline().clicked() {
                            a.return_to_input(if a.remote {
                                "已停止等待，重试可能再次计费".into()
                            } else {
                                "已停止等待".into()
                            });
                        }
                    }
                    Panel::Result => a.work.show_result(ui, &self.db, &owner, &mut self.nav.link),
                    Panel::Saved => a.work.saved_reports(ui, &self.db, &owner),
                }
            });
        });
        if refresh && let Err(e) = self.request_comments(None, false) {
            self.error = e.to_string();
        }
    }
}
