use super::tasks::Task;
use crate::{ai, domain::Row};
pub struct Model<'a> {
    pub url: &'a str,
    pub name: &'a str,
    pub key: &'a str,
}
pub fn analyze(model: Model<'_>, template: usize, sample: &[Row]) -> Task<String> {
    let input = ai::input(sample);
    let n = sample.len();
    let (url, name, key) = (
        model.url.trim().to_owned(),
        model.name.to_owned(),
        model.key.to_owned(),
    );
    Task::run(move || {
        let result = ai::analyze(url, name, key, template, input)?;
        Ok(format!("提交样本 {n} 条\n\n{result}"))
    })
}
