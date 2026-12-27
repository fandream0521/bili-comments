use super::{analysis::Model, tasks::Task};
use crate::{sentiment::*, store::Store};
use anyhow::{Result, ensure};
pub struct Request {
    pub url: String,
    pub model: String,
    pub state: usize,
    pub job: Job,
}
pub struct Run {
    request: Request,
    after: i64,
    stopping: bool,
    submitted: usize,
    pending: Option<(Vec<Item>, Task<Vec<Answer>>)>,
}
impl Run {
    pub fn start(db: &Store, a: Model<'_>, job: i64, request: Request) -> Result<Self> {
        ensure!(
            request.model == a.name && request.url == a.url && request.job.id == job,
            "任务或接口已改变，请重新确认"
        );
        db.bind_model(job, &request.model)?;
        Ok(Self {
            request,
            after: 0,
            stopping: false,
            submitted: 0,
            pending: None,
        })
    }
    pub fn job_id(&self) -> i64 {
        self.request.job.id
    }
    pub fn submitted(&self) -> usize {
        self.submitted
    }
    pub fn pending(&self) -> usize {
        self.pending.as_ref().map_or(0, |p| p.0.len())
    }
    pub fn stopping(&self) -> bool {
        self.stopping
    }
    pub fn pause(&mut self) {
        self.stopping = true;
    }
    pub fn step(
        &mut self,
        db: &mut Store,
        a: Model<'_>,
        mut saved: impl FnMut(&[Item], &[Answer], usize),
    ) -> Result<Option<String>> {
        let run = self;
        let r = &run.request;
        if let Some((items, task)) = &run.pending {
            let Some(result) = task.poll() else {
                return Ok(None);
            };
            let answers = match result {
                Ok(answers) => answers,
                Err(e) => {
                    let failed =
                        vec![Answer::failed("模型调用或返回格式异常"); items.len()];
                    db.finish_sentiment(r.job.id, items, &failed)?;
                    anyhow::bail!("本批已记失败，请检查模型和网络后重试。{e}");
                }
            };
            let written = db.finish_sentiment(r.job.id, items, &answers)?;
            saved(items, &answers, written);
            run.submitted += items.len();
            run.after = items.last().unwrap().seq;
            run.pending = None;
            if answers.iter().all(|a| a.state == FAILED) {
                anyhow::bail!("本批没有可用结果，请检查模型返回格式");
            }
        }

        if run.stopping {
            return Ok(Some("已暂停，可继续剩余评论".into()));
        }
        ensure!(
            a.url == r.url && a.name == r.model,
            "模型配置已改变，请重新确认"
        );
        let rows = db.next_batch(r.job.id, r.state, run.after)?;
        if rows.is_empty() {
            return Ok(Some(format!(
                "任务 #{} 本轮已处理 {} 条，请核对覆盖率和失败条数",
                r.job.id, run.submitted
            )));
        }
        let (scope, items, url, model, key) = (
            r.job.scope.clone(),
            rows.clone(),
            r.url.clone(),
            r.model.clone(),
            a.key.to_owned(),
        );
        let task = Task::run(move || classify(&scope, &items, url, model, key));
        run.pending = Some((rows, task));
        Ok(None)
    }
}
