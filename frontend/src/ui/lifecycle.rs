use super::*;

impl Library {
    // Clear every view which can retain account-scoped data or old background results.
    pub(super) fn reset_scoped_views(&mut self) {
        self.scheduler = Default::default();
        self.users = Default::default();
        self.comments_view.pager = Default::default();
        self.comments_view.pending = None;
        self.comments_view.exporting = None;
        self.comments_view.export = None;
        self.comments_view.focus = None;
        self.nav.trail.clear();
        self.nav.link = None;
        self.kb = Default::default();
        self.replies = Default::default();
        self.trends = Default::default();
        self.tasks = Default::default();
        self.ledger = Default::default();
        self.collection.checking = None;
        self.discover.cancel();
        self.batch = Default::default();
        self.redraw.refresh_due = false;
        self.status.clear();
        self.error.clear();
    }
    pub(super) fn identity_changed(&mut self) -> anyhow::Result<bool> {
        let interrupted = self.batch.running();
        let stop = self.batch.stop(&self.db);
        self.reset_scoped_views();
        self.data.reset();
        self.load_schedule()?;
        self.load_videos()?;
        self.refresh()?;
        stop?;
        Ok(interrupted)
    }
    pub(super) fn maintenance_busy(&self) -> bool {
        self.comments_view.pending.is_some()
            || self.comments_view.exporting.is_some()
            || self.batch.running()
            || self.stats.busy()
            || self.kb.busy()
            || self.trends.busy()
            || self.session.login.is_some()
            || self.collection.checking.is_some()
            || self.report.task.is_some()
    }
    pub(super) fn tick(&mut self, ui: &mut Ui<'_>) {
        self.images.begin();
        self.stats.poll();
        self.poll_login();
        if let Err(e) = self.poll_comments() {
            self.error = e.to_string();
        }
        self.kb.tick(ui, &mut self.db);
        self.trends.poll(&mut self.db, &self.report);
        if let Err(e) = self.poll() {
            self.error = e.to_string();
            self.stop_capture();
            self.status.clear();
        }
        self.tick_schedule(ui);
        if let Some(result) = self.report.task.as_ref().and_then(|task| task.poll()) {
            self.report.report = result.unwrap_or_else(|err| format!("分析失败：{err}"));
            self.report.task = None;
        }
    }
}
