use super::*;
impl Library {
    pub(super) fn start(&mut self) -> anyhow::Result<()> {
        if self.collection.blocked.is_some() || self.session.login.is_some() || self.batch.running()
        {
            return Ok(());
        }
        let bv = store::parse_bv(&self.comments_view.input)?;
        let uid = self
            .session
            .accounts
            .current()
            .map(|a| a.identity.uid.clone());
        let hit = backend::search::Hit {
            bv: bv.clone(),
            ..Default::default()
        };
        self.batch.start(
            &self.db,
            vec![hit],
            self.session.accounts.profile(),
            uid,
            true,
        )?;
        self.batch.single = true;
        self.comments_view.comment_position = Position::default();
        self.comments_view.feed.reset();
        self.comments_view.show_detail = false;
        self.comments_view.filters = Filters {
            bv: bv.clone(),
            ..Default::default()
        };
        self.comments_view.input = bv.clone();
        self.load_videos()?;
        self.request_comments(None, true)?;
        self.error.clear();
        self.status = "正在读取评论…".into();
        Ok(())
    }
    pub(super) fn sync_available(&self) -> bool {
        self.collection.blocked.is_none()
            && !self.catalog.videos.is_empty()
            && !self.batch.running()
            && self.session.login.is_none()
    }
    pub(super) fn sync_library(&mut self, all: bool) {
        if !self.sync_available() {
            return;
        }
        let scope = if all {
            ""
        } else {
            &self.comments_view.filters.bv
        };
        let targets = backend::batch::library_targets(&self.catalog.videos, scope);
        if targets.is_empty() {
            self.error = "请先选择已收录的视频".into();
            return;
        }
        self.error.clear();
        if let Err(e) = self
            .batch
            .start(
                &self.db,
                targets,
                self.session.accounts.profile(),
                self.session
                    .accounts
                    .current()
                    .map(|a| a.identity.uid.clone()),
                true,
            )
            .and_then(|_| self.reload_queue())
        {
            self.error = e.to_string();
            return;
        }
        self.status = self.batch.summary();
    }
    pub(super) fn poll(&mut self) -> anyhow::Result<()> {
        self.poll_check()?;
        self.discover.poll();
        if self.batch.running() {
            let index = self.batch.index;
            let changed = self.batch.poll(
                &mut self.db,
                self.session.accounts.profile(),
                self.session
                    .accounts
                    .current()
                    .map(|a| a.identity.uid.clone()),
            )?;
            if index != self.batch.index || !self.batch.running() {
                if !self.batch.running()
                    && self
                        .batch
                        .items
                        .iter()
                        .any(|i| i.state != backend::batch::State::Finished)
                {
                    self.pause_schedule("采集失败或暂停，请手动检查队列");
                }
                self.reload_queue()?;
                self.tasks.dirty = true;
                self.redraw.refresh_due = true;
            }
            self.redraw.refresh_due |= changed;
            self.status = self.batch.summary();
        }
        if self.redraw.refresh_due && self.comments_view.pending.is_none() {
            let delay = match self.comments_view.total {
                0 => 0,
                1..=2000 => 650,
                2001..=20000 => 1500,
                _ => 5000,
            };
            if !self.batch.running()
                || self.redraw.last_redraw.elapsed() >= Duration::from_millis(delay)
            {
                self.load_videos()?;
                self.tasks.dirty = true;
                if let Err(e) = self.request_comments(None, false) {
                    self.error = e.to_string();
                }
                self.redraw.refresh_due = false;
                self.redraw.last_redraw = std::time::Instant::now();
            }
        }
        Ok(())
    }
}
