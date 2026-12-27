use super::*;
use backend::store::schedule::{Schedule, Timer};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Scheduler {
    timer: Timer,
    draft: Schedule,
    interval: String,
    selection: String,
    notice: String,
}
impl Scheduler {
    pub(super) fn status(&self) -> String {
        match self.timer.remaining(Instant::now()) {
            Some(left) => format!(
                "{} 个视频 · 约 {} 分钟后检查",
                self.timer.plan.videos.len(),
                left.as_secs().div_ceil(60)
            ),
            None => "已关闭".into(),
        }
    }
}
impl Library {
    fn schedule_uid(&self) -> Option<&str> {
        self.session
            .accounts
            .current()
            .map(|a| a.identity.uid.as_str())
    }
    pub(super) fn load_schedule(&mut self) -> anyhow::Result<()> {
        let uid = self.schedule_uid();
        let plan = self.db.schedule(uid)?;
        self.scheduler = Scheduler {
            interval: plan.minutes.to_string(),
            timer: Timer::new(plan.clone(), uid, Instant::now()),
            draft: plan,
            ..Default::default()
        };
        Ok(())
    }
    pub(super) fn pause_schedule(&mut self, reason: &str) {
        if !self.scheduler.timer.plan.enabled {
            return;
        }
        let mut plan = self.scheduler.timer.plan.clone();
        plan.enabled = false;
        self.scheduler.timer = Timer::new(plan.clone(), self.schedule_uid(), Instant::now());
        self.scheduler.draft.enabled = false;
        self.scheduler.notice = match self.db.set_schedule(self.schedule_uid(), &plan) {
            Ok(()) => format!("定时同步已关闭 · {reason}"),
            Err(e) => format!("本次运行已暂停，保存失败 · {e}"),
        };
    }
    pub(super) fn tick_schedule(&mut self, ui: &mut Ui<'_>) {
        let now = Instant::now();
        let Some(left) = self.scheduler.timer.remaining(now) else {
            return;
        };
        ui.request_repaint_after(left.clamp(Duration::from_secs(1), Duration::from_secs(30)));
        if self.collection.blocked.is_some() {
            self.pause_schedule("访问受限");
            return;
        }
        if !left.is_zero() {
            return;
        }
        let uid = self.schedule_uid().map(str::to_owned);
        let busy =
            self.maintenance_busy() || self.discover.pending.is_some() || self.data.confirming();
        if !self.scheduler.timer.due(uid.as_deref(), now, busy) {
            return;
        }
        let result = self.batch.scheduled(
            &self.db,
            self.session.accounts.profile(),
            uid,
            &self.scheduler.timer.plan,
        );
        if let Err(e) = result.and_then(|_| self.reload_queue()) {
            self.pause_schedule(&e.to_string());
            self.error = format!("定时同步启动失败 · {e}");
        } else {
            self.status = self.batch.summary();
            self.tasks.dirty = true;
        }
    }
    pub(super) fn schedule_settings(&mut self, ui: &mut Ui<'_>) {
        let uid = self.schedule_uid().map(str::to_owned);
        let mut options = stats::options(&self.catalog.videos);
        options[0].1 = "选择已收录的视频".into();
        let s = &mut self.scheduler;
        let theme = ui.theme();
        ui.column().p(20).w_fill().gap(10).bg(theme.surface).bordered().rounded(12).children(|ui|{
            ui.row().w_fill().items_center().gap(12).children(|ui|{
                ui.heading("定时增量同步");
                ui.text(s.status()).w_fill().truncate().tooltip(s.status()).text_color(theme.accent);
                ui.text(uid.as_ref().map_or("游客".into(),|id|format!("UID {id}"))).muted();
            });
            ui.text("仅在程序打开时运行，启动或换号后重新计时。忙时跳过，失败或暂停后需手动启用。沿用单次上限，不执行完整复查。").text_sm().w_fill().muted();
            ui.row().w_fill().items_center().gap(10).children(|ui|{
                ui.select(&mut s.selection,&options).aria_label("定时同步视频").w_fill();
                if ui.button("添加视频").outline().disabled(s.selection.is_empty()||s.draft.videos.contains(&s.selection)).clicked(){
                    s.draft.videos.push(std::mem::take(&mut s.selection));
                }
            });
            s.draft.videos.retain(|bv|{
                let mut keep=true;
                ui.row().w_fill().gap(8).items_center().children(|ui|{
                    if let Some(v)=self.catalog.videos.iter().find(|v|v.bv==*bv){
                        ui.row().w_fill().children(|ui|video_link(ui,&v.title,bv,14));
                    }else{ui.text("已不在视频库").w_fill().muted();}
                    ui.text(bv).text_sm().muted();
                    if ui.button("移除").small().ghost().clicked(){keep=false;}
                });
                keep
            });
            ui.row().items_center().w_fill().gap(10).children(|ui|{
                ui.checkbox(&mut s.draft.enabled,"启用");
                ui.text("每");
                ui.text_input(&mut s.interval).w(82).aria_label("定时间隔");
                ui.text("分钟").muted();
                ui.spacer();
                if ui.button("保存定时设置").primary().clicked(){
                    if s.draft.enabled {s.draft.minutes=s.interval.trim().parse().unwrap_or_default();}
                    else {s.draft.minutes=s.interval.trim().parse().ok().filter(|n|(15..=10080).contains(n)).unwrap_or(60);}
                    s.notice=match self.db.set_schedule(uid.as_deref(),&s.draft){
                        Ok(())=>{
                            s.interval=s.draft.minutes.to_string();
                            s.timer=Timer::new(s.draft.clone(),uid.as_deref(),Instant::now());
                            "定时设置已保存".into()
                        }
                        Err(e)=>format!("未保存，仍按原设置运行 · {e}")
                    };
                }
            });
            ui.text("间隔可设为 15 至 10080 分钟。").muted().text_sm();
            if !s.notice.is_empty(){ui.text(&s.notice).text_sm().w_fill();}
        });
    }
}
