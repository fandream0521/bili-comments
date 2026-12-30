use super::*;
use anyhow::{Result, ensure};
use backend::services::storage::{Compaction, Usage};

#[derive(Default)]
pub(super) struct Data {
    usage: Usage,
    compact: Option<Compaction>,
    clearing: Option<backend::services::tasks::Task<()>>,
    restore_v2: bool,
    video: bool,
    target: String,
    backup: String,
    file: String,
    backups: Vec<(String, String)>,
    files: Vec<(String, String)>,
    pending: Option<Action>,
    notice: String,
    loaded: bool,
    log: Vec<String>,
    latest: Option<store::audit::Metrics>,
}
impl Data {
    pub fn confirming(&self) -> bool {
        self.pending.is_some()
    }
    pub fn reset(&mut self) {
        self.restore_v2 = false;
        self.pending = None;
        self.loaded = false;
        self.notice.clear();
    }
}
enum Action {
    Backup,
    Check,
    Restore(String, bool),
    Export,
    Import(String),
    Remove(bool, String),
    Cache(bool),
    Vectors,
    Compact,
}
fn options(files: Vec<String>) -> Vec<(String, String)> {
    files.into_iter().map(|name| (name.clone(), name)).collect()
}
fn size(n: u64) -> String {
    format!("{:.2} MiB", n as f64 / 1048576.)
}
impl Library {
    pub(super) fn compacting(&mut self, ui: &mut Ui<'_>) -> bool {
        if let Some(job) = &self.data.clearing {
            if let Some(result) = job.poll() {
                self.data.clearing = None;
                self.data.loaded = false;
                self.data.notice = match result {
                    Ok(()) => "已清空本机向量缓存，模型与知识资料已保留".into(),
                    Err(e) => format!("向量缓存清理未完成 · {e:#}"),
                };
                return false;
            }
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .gap(12)
                .children(|ui| {
                    ui.spinner();
                    ui.heading("正在清理本机向量缓存");
                });
            ui.request_repaint_after(Duration::from_millis(100));
            return true;
        }
        let Some(job) = &self.data.compact else {
            return false;
        };
        if let Some(result) = job.poll() {
            self.data.compact = None;
            self.data.loaded = false;
            self.data.notice = match result {
                Ok(()) => "数据库压缩完成，完整性检查通过".into(),
                Err(e) => format!("压缩或校验未完成 · {e}"),
            };
            self.users.dirty = true;
            if let Err(e) = self.refresh() {
                self.error = e.to_string();
            }
            return false;
        }
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .gap(14)
            .children(|ui| {
                ui.spinner();
                ui.heading("正在检查并压缩数据库");
                ui.text("请保持程序开启。压缩提交后会再次校验数据。")
                    .muted();
                if ui.button("请求取消").outline().clicked() {
                    job.cancel();
                }
            });
        ui.request_repaint_after(Duration::from_millis(100));
        true
    }
    fn data_action(&mut self, action: Action) -> Result<String> {
        ensure!(!self.maintenance_busy(), "请先等待后台任务完成或停止任务");
        let message = match action {
            Action::Check => {
                self.db.integrity()?;
                return Ok("数据库完整性检查通过".into());
            }
            Action::Compact => {
                self.users.suspend();
                self.comments_view.pager = Default::default();
                self.data.compact = Some(self.storage.compact());
                return Ok(String::new());
            }
            Action::Vectors => {
                self.kb.release_index();
                self.data.clearing = Some(self.storage.clear_vectors());
                return Ok(String::new());
            }
            Action::Cache(keep_recent) => {
                self.images.clear(keep_recent)?;
                if keep_recent {
                    return Ok("已按下载顺序保留最近 32 MiB 图片".into());
                }
                return Ok("图片缓存已清理".into());
            }
            Action::Backup => {
                return Ok(format!(
                    "备份已保存并校验   {}",
                    self.storage.backup(&self.db)?.display()
                ));
            }
            Action::Export => {
                return Ok(format!(
                    "全库已导出   {}",
                    self.storage.export(&self.db)?.display()
                ));
            }
            Action::Restore(name, full) => {
                let before = self.storage.restore(&mut self.db, &name, full)?;
                self.data.restore_v2 = false;
                format!("已恢复，回复模拟已暂停。操作前备份   {}", before.display())
            }
            Action::Import(name) => {
                format!(
                    "导入 {} 条新评论，已有记录保持不变",
                    self.storage.import(&mut self.db, &name)?
                )
            }
            Action::Remove(video, target) => {
                let (n, before) = self.storage.remove(&mut self.db, video, &target)?;
                format!("已清理 {n} 条评论，操作前备份   {}", before.display())
            }
        };
        self.reset_scoped_views();
        self.comments_view.show_detail = false;
        self.users = Default::default();
        self.stats = Default::default();
        self.comments_view.filters = Default::default();
        self.comments_view.feed.reset();
        self.status.clear();
        self.comments_view.selected = None;
        self.comments_view.export = None;
        self.load_schedule()?;
        self.pause_schedule("本地数据已变更，请重新核对目标");
        self.load_videos()?;
        self.comments_view.filters.bv = self
            .catalog
            .videos
            .first()
            .map_or(String::new(), |v| v.bv.clone());
        self.comments_view.input = self.comments_view.filters.bv.clone();
        self.refresh()?;
        Ok(message)
    }
    fn refresh_data(&mut self) -> Result<()> {
        let d = &mut self.data;
        d.loaded = true;
        d.usage = self.storage.usage(&self.db)?;
        if self.nav.tab == 4 {
            d.log = self.db.diagnostics()?;
            d.latest = self.db.latest_metrics(
                self.session
                    .accounts
                    .current()
                    .map(|a| a.identity.uid.as_str()),
            )?;
        } else {
            d.backups = options(self.storage.backup_files()?);
            d.files = options(self.storage.exchange_files()?);
            d.backup = d.backups.first().map(|e| e.0.clone()).unwrap_or_default();
            d.file = d.files.first().map(|e| e.0.clone()).unwrap_or_default();
        }
        Ok(())
    }
    pub(super) fn maintenance(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let busy = self.maintenance_busy();
        if !self.data.loaded
            && let Err(e) = self.refresh_data()
        {
            self.error = e.to_string();
        }
        let mut action = None;
        let d = &mut self.data;
        let db = self.storage.database();

        settings::columns(ui, |ui, secondary| {
            if secondary {
                if self.nav.tab == 4 {
                    settings::card(ui, |ui| {
                        ui.heading("近期限制与手动检查");
                        ui.text("记录时间为北京时间").text_sm().muted();
                        if d.log.is_empty() {
                            ui.text("暂无记录").muted();
                        }
                        for s in &d.log {
                            ui.text(s).w_fill().text_sm().selectable();
                        }
                    });
                } else if d.pending.is_none() {
                    d.exchange(ui, busy, &mut action);
                }
                return;
            }
            settings::card(ui, |ui| {
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.heading(if self.nav.tab == 4 {
                        "运行诊断"
                    } else {
                        "本地数据"
                    });
                    ui.spacer();
                    if ui.button("刷新").small().outline().clicked() {
                        d.loaded = false;
                        d.pending = None;
                    }
                    if ui.button("复制目录").outline().small().clicked() {
                        ui.copy_text(db.parent().unwrap().display().to_string());
                    }
                });
                ui.text(format!(
                    "{}   ·   主文件 {}   ·   图片缓存 {}",
                    db.display(),
                    size(d.usage.main),
                    size(d.usage.images)
                ))
                .selectable()
                .w_fill()
                .text_sm()
                .muted();
                if !d.notice.is_empty() {
                    ui.text(&d.notice)
                        .w_fill()
                        .selectable()
                        .text_color(t.accent);
                }
                if self.nav.tab == 4 {
                    let account = self
                        .session
                        .accounts
                        .current()
                        .map(|a| format!("{} · UID {}", a.identity.name, a.identity.uid))
                        .unwrap_or_else(|| "游客".into());
                    let state = if self.collection.blocked.is_some() {
                        "访问受限，已暂停"
                    } else {
                        "未记录限制"
                    };
                    ui.text(format!(
                        "{account}   ·   {state}   ·   最近评论列表刷新 {} ms",
                        self.redraw.refresh_ms
                    ))
                    .w_fill();
                    ui.separator();
                    ui.text("当前身份最近采集").font_semibold();
                    if let Some(m) = self
                        .batch
                        .active()
                        .map(|i| &i.metrics)
                        .or(d.latest.as_ref())
                    {
                        ui.text(m.line()).w_fill();
                        ui.text(m.timings()).muted().w_fill();
                        ui.text("最近 20 次评论响应 · 相对采集启动时间")
                            .font_medium();
                        if m.recent.is_empty() {
                            ui.text("尚无响应记录").muted();
                        }
                        for s in m.recent.iter().rev() {
                            ui.text(s).w_fill().text_sm().muted();
                        }
                    } else {
                        ui.text("暂无任务耗时记录").muted();
                    }
                    return;
                }
                let space = &d.usage;
                ui.text(format!(
                    "数据库页 {}   ·   空闲页 {}   ·   写入日志 {}",
                    size(space.pages),
                    size(space.free),
                    size(space.wal)
                ))
                .text_sm()
                .w_fill();
                ui.text(format!(
                    "备份 {}   ·   CSV 导出 {}   ·   交换文件 {}",
                    size(space.backups),
                    size(space.exports),
                    size(space.exchange)
                ))
                .text_sm()
                .w_fill();
                ui.progress(1. - space.free as f64 / space.pages.max(1) as f64)
                    .w_fill();
                ui.text("进度条表示数据库已用页比例。空闲页可以复用，压缩可回收部分磁盘空间。")
                    .text_sm()
                    .muted()
                    .w_fill();
                if busy {
                    ui.text("请等待采集、检查、登录、审核或分析结束后再管理数据。")
                        .muted();
                }
                if let Some(confirm) = &d.pending {
                    let prompt = match confirm {
                    Action::Restore(file, full) => format!(
                        "将用 {file} 替换视频、评论、版本和采集记录。{}清空提及候选，保留本机账号、设置和处理保护，暂停回复模拟。",
                        if *full {
                            "还将覆盖全部账号的知识、分类、角色、草稿及兼容的分析报告，恢复的资料需要重新授权共享、公开回复和模型使用。"
                        } else {
                            "保留本机知识、分类、角色、草稿和分析报告。"
                        }
                    ),
                    Action::Remove(video, id) => format!(
                        "将删除{} {id} 的本地评论、相关版本和所有身份下包含这些样本的整份分析报告，清除受影响视频的断点。不会删除站内内容，重新同步可能再次收录。",
                        if *video { "视频" } else { "UID" }
                    ),
                    Action::Compact=>"将检查并压缩评论库，期间暂停其他操作。请先自行备份并预留约两倍数据库大小的可用空间。".into(),
                    Action::Vectors=>"将清空本机全部账号的向量缓存。模型和资料不受影响，下次语义或融合检索需要重新计算。".into(),
                    Action::Cache(true)=>"仅保留最近下载的 32 MiB 图片，旧图可重新加载。".into(),
                    Action::Cache(false) => "将清空图片缓存，查看图片时会重新加载。".into(),
                    _ => String::new(),
                };
                    ui.text(prompt).text_color(t.danger).w_fill();
                    if !matches!(
                        confirm,
                        Action::Cache(_) | Action::Compact | Action::Vectors
                    ) {
                        ui.text("操作前将自动备份。备份失败时将取消操作。").muted();
                    }
                    ui.row().w_fill().gap(12).children(|ui| {
                        if ui.button("取消").outline().clicked() {
                            d.pending = None;
                        }
                        if ui.button("确认执行").primary().disabled(busy).clicked() {
                            action = d.pending.take();
                        }
                    });
                    return;
                }
                ui.row().w_fill().gap(10).children(|ui| {
                    if ui.button("立即备份").primary().disabled(busy).clicked() {
                        action = Some(Action::Backup);
                    }
                    if ui.button("检查完整性").outline().disabled(busy).clicked() {
                        action = Some(Action::Check);
                    }
                    if ui.button("压缩数据库").outline().disabled(busy).clicked() {
                        d.pending = Some(Action::Compact);
                    }
                });
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    ui.text("图片缓存").font_medium();
                    ui.spacer();
                    if ui
                        .button("保留最近 32 MiB")
                        .outline()
                        .disabled(busy)
                        .clicked()
                    {
                        d.pending = Some(Action::Cache(true));
                    }
                    if ui.button("清空图片缓存").ghost().disabled(busy).clicked() {
                        d.pending = Some(Action::Cache(false));
                    }
                });
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    ui.text(format!("知识库向量   {}", size(space.vectors)))
                        .font_medium();
                    ui.spacer();
                    if ui
                        .button("清空向量缓存")
                        .ghost()
                        .disabled(busy || space.vectors == 0)
                        .clicked()
                    {
                        d.pending = Some(Action::Vectors);
                    }
                });
                ui.text("备份含评论、UID、任务、分类、知识、角色、草稿和分析报告。默认只恢复评论及采集记录，关联分类需复核。恢复后回复模拟暂停。")
                .text_sm()
                .muted()
                .w_fill();
                if !d.backups.is_empty() {
                    ui.checkbox(
                        &mut d.restore_v2,
                        "同时恢复知识库、分类、角色、草稿和报告（旧备份缺少报告表时保留本机报告）",
                    );
                    ui.row().w_fill().gap(12).items_center().children(|ui| {
                        ui.select(&mut d.backup, &d.backups)
                            .w_fill()
                            .aria_label("备份文件");
                        if ui.button("恢复备份").outline().disabled(busy).clicked() {
                            d.pending = Some(Action::Restore(d.backup.clone(), d.restore_v2));
                        }
                    });
                }
            });
        });
        if let Some(action) = action {
            self.data.loaded = false;
            self.data.notice.clear();
            ui.request_repaint_after(Duration::ZERO);
            match self.data_action(action) {
                Ok(s) => self.data.notice = s,
                Err(e) => self.error = e.to_string(),
            }
        }
    }
}

impl Data {
    fn exchange(&mut self, ui: &mut Ui<'_>, busy: bool, action: &mut Option<Action>) {
        settings::card(ui, |ui| {
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.text("数据交换").font_semibold().text_size(17);
                ui.spacer();
                if ui
                    .button("导出全库 JSONL")
                    .outline()
                    .disabled(busy)
                    .clicked()
                {
                    *action = Some(Action::Export);
                }
            });
            ui.text("将本程序导出的 .jsonl 文件放入 Exchange 目录后刷新。包含昵称、UID 和正文，导入时跳过相同视频下已有的评论 ID。")
                .w_fill()
                .muted()
                .text_sm();
            if !self.files.is_empty() {
                ui.row().w_fill().gap(12).children(|ui| {
                    ui.select(&mut self.file, &self.files)
                        .w_fill()
                        .aria_label("交换文件");
                    if ui.button("合并导入").outline().disabled(busy).clicked() {
                        *action = Some(Action::Import(self.file.clone()));
                    }
                });
            }
        });
        settings::card(ui, |ui| {
            ui.text("清理本地记录").font_semibold().text_size(17);
            ui.text("按 UID 或 BV 号删除本机评论与相关报告，确认后将先自动备份。")
                .muted()
                .text_sm()
                .w_fill();
            ui.row().w_fill().gap(10).children(|ui| {
                ui.select(
                    &mut self.video,
                    &[(false, "按用户 UID"), (true, "按视频 BV")],
                )
                .w(146)
                .aria_label("清理范围");
                ui.text_input(&mut self.target)
                    .placeholder(if self.video {
                        "完整 BV 号"
                    } else {
                        "精确 UID"
                    })
                    .w_fill();
                if ui
                    .button("删除记录")
                    .outline()
                    .disabled(busy || self.target.trim().is_empty())
                    .clicked()
                {
                    self.pending = Some(Action::Remove(self.video, self.target.trim().to_string()));
                }
            });
        });
    }
}
