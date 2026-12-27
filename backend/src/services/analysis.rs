use super::tasks::Task;
use crate::{ai, domain::Row};
pub struct Model<'a> {
    pub url: &'a str,
    pub name: &'a str,
    pub key: &'a str,
    pub deepseek: bool,
}
pub fn local(rows: Vec<Row>) -> Task<String> {
    Task::run(move || Ok(ai::local(&rows)))
}
pub fn analyze(model: Model<'_>, template: usize, sample: &[Row]) -> Task<String> {
    let input = ai::input(sample);
    if sample.is_empty() || sample.len() > 100 || input.len() > 128 * 1024 {
        return Task::ready(Err(anyhow::anyhow!(
            "样本为空或超过 128 KiB，请调整筛选或减少样本"
        )));
    }
    let n = sample.len();
    let (url, name, key) = (
        model.url.trim().to_owned(),
        model.name.trim().to_owned(),
        model.secret(),
    );
    Task::run(move || {
        let result = ai::analyze(url, name, key?, template, input)?;
        Ok(format!("提交样本 {n} 条\n\n{result}"))
    })
}

pub const DEEPSEEK_URL: &str = "https://api.deepseek.com/chat/completions";
pub const FLASH: &str = "deepseek-flash";
impl Model<'_> {
    pub(crate) fn secret(&self) -> anyhow::Result<String> {
        if !self.deepseek {
            return Ok(self.key.trim().to_owned());
        }
        anyhow::ensure!(
            self.url == DEEPSEEK_URL,
            "使用环境配置时仅允许 DeepSeek 官方接口"
        );
        let key = std::env::var("DEEPSEEK_API_KEY").unwrap_or_default();
        anyhow::ensure!(
            !key.trim().is_empty(),
            "未配置 DEEPSEEK_API_KEY，请改用手动配置"
        );
        Ok(key.trim().to_owned())
    }
}

pub fn probe(model: Model<'_>) -> Task<String> {
    let (url, name, key) = (
        model.url.trim().to_owned(),
        model.name.trim().to_owned(),
        model.secret(),
    );
    Task::run(move || {
        let start = std::time::Instant::now();
        let result = ai::chat(
            url,
            name.clone(),
            key?,
            "只返回短句和对应的方括号编号。",
            "[1] 虚构样本：星空很漂亮。请概括这条评论并标注 [1]。".to_owned(),
        )?;
        let citation = if ai::citations(&result, 1) == [1] {
            "编号识别通过"
        } else {
            "未检测到示例编号，请人工核对模型格式"
        };
        Ok(format!(
            "连接成功 · {name} · {:.1} 秒 · {citation}",
            start.elapsed().as_secs_f32()
        ))
    })
}

#[cfg(test)]
mod tests;
