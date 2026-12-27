use super::*;
use backend::{services::tasks::Task, store::throughput::Report};

#[derive(Default)]
pub(super) struct Overview {
    month: bool,
    task: Option<Task<Report>>,
    result: Option<anyhow::Result<Report>>,
}
impl Overview {
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        db: &Store,
        uid: Option<&str>,
        active: i64,
        dirty: bool,
    ) {
        let mut refresh = dirty;
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            refresh |= ui
                .select(&mut self.month, &[(false, "近 7 天"), (true, "近 30 天")])
                .w(134)
                .aria_label("统计周期")
                .changed();
            ui.text("按北京时间统计 · 当前身份 · 不含正在采集的任务")
                .muted()
                .text_sm();
            ui.spacer();
            refresh |= ui.button("刷新").outline().small().clicked();
        });
        if refresh || self.task.is_none() && self.result.is_none() {
            self.result = None;
            self.task = Some(db.throughput(
                uid.map(str::to_owned),
                if self.month { 30 } else { 7 },
                active,
            ));
        }
        if let Some(r) = self.task.as_ref().and_then(Task::poll) {
            self.result = Some(r);
            self.task = None;
        }
        match &self.result {
            Some(Ok(report)) => render(ui, report),
            Some(Err(e)) => {
                let danger = ui.theme().danger;
                ui.text(format!("统计失败 · {e}")).text_color(danger);
            }
            None => {
                ui.spinner();
                ui.request_repaint_after(Duration::from_millis(40));
            }
        }
    }
}
fn bar(ui: &mut Ui<'_>, label: &str, value: f64, max: f64, text: String) {
    ui.row().w_fill().gap(12).items_center().children(|ui| {
        ui.text(label).w(100).text_sm();
        ui.progress(if max > 0. { value / max } else { 0. })
            .w_fill();
        ui.text(text).w(115).text_sm();
    });
}
fn render(ui: &mut Ui<'_>, r: &Report) {
    let decided = r.completed + r.failed;
    let n = decided + r.paused;
    if n == 0 {
        ui.text("当前时段还没有采集记录").muted();
        return;
    }
    let t = ui.theme();
    let rate = if decided > 0 {
        format!("{:.1}%", 100. * r.completed as f64 / decided as f64)
    } else {
        "—".into()
    };
    let speed = if r.speed.samples > 0 {
        format!("{:.1} 条/秒", r.speed.rate())
    } else {
        "—".into()
    };
    ui.scroll().fill().children(|ui|{
        ui.column().w_fill().p(18).gap(10).bg(t.surface).rounded(12).bordered().children(|ui|{
            ui.row().w_fill().gap(24).items_center().children(|ui|{
                ui.heading(format!("成功率 {rate}"));
                ui.heading(format!("读取速度 {speed}"));
                ui.text(format!("共 {n} 次采集")).muted();
            });
            ui.text("成功率 = 已完成 ÷（已完成 + 失败）。任务完成仍可能有评论缺口。").muted().text_sm().w_fill();
            for (label,count) in [("已完成",r.completed),("失败",r.failed),("已暂停",r.paused)]{
                bar(ui,label,count as f64,n as f64,format!("{count} 次"));
            }
            if r.failed>0{
                ui.separator();
                ui.text("失败原因").font_semibold();
                for (label,count) in ["身份核验","加载超时","读取异常","其他"].into_iter().zip(r.failures){
                    if count>0{bar(ui,label,count as f64,r.failed as f64,format!("{count} 次"));}
                }
            }
            ui.separator();
            ui.text("每日读取速度").font_semibold();
            ui.text(format!("{} 次有耗时记录，读取 {} 条，新增 {} 条。速度按总读取量除以总耗时计算，含失败和暂停。",r.speed.samples,r.speed.read,r.speed.added)).muted().text_sm().w_fill();
            let max=r.daily.values().map(|s|s.rate()).fold(0.,f64::max);
            for (day,s) in r.daily.iter().rev(){bar(ui,day,s.rate(),max,format!("{:.1} 条/秒",s.rate()));}
        });
    });
}
