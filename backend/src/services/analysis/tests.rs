use super::*;
use crate::{
    knowledge::{Document, Policy},
    reply,
    sentiment::{self, Item, Label},
    store::{Store, roles::Role},
};
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};

fn wait<T: Send + 'static>(task: Task<T>) -> Result<T> {
    let start = Instant::now();
    loop {
        if let Some(result) = task.poll() {
            return result;
        }
        ensure!(start.elapsed().as_secs() < 130, "等待模型超时");
        std::thread::sleep(Duration::from_millis(20));
    }
}
#[test]
fn environment_key_is_bound_to_official_endpoint() {
    let model = Model {
        url: "https://example.org/chat/completions",
        name: FLASH,
        key: "",
        deepseek: true,
    };
    assert!(model.secret().is_err());
}
fn model() -> Model<'static> {
    Model {
        url: DEEPSEEK_URL,
        name: FLASH,
        key: "",
        deepseek: true,
    }
}
#[test]
#[ignore = "显式联网测试，使用环境中配置的 DeepSeek 额度，只发送虚构样本"]
fn live_model_workflow() -> Result<()> {
    ensure!(
        std::env::var("BILI_LIVE_MODEL_TEST").as_deref() == Ok("1"),
        "请显式设置 BILI_LIVE_MODEL_TEST=1 后运行此付费联网测试"
    );
    println!("{}", wait(probe(model()))?);
    let mut db = Store::open(":memory:")?;
    let bv = "BV0000000001";
    let texts = [
        "我很喜欢新展厅，布置得特别漂亮！",
        "我很讨厌新展厅，动线太差了。",
        "新展厅几点开门？",
    ];
    let rows=texts.iter().enumerate().map(|(i,body)|serde_json::json!({"id":(i+1).to_string(),"uid":"42","name":"合成作者","body":body,"root":"","parent":"","time":"2026-01-01","likes":0})).collect::<Vec<_>>();
    db.save(&serde_json::from_value(
        serde_json::json!({"bv":bv,"title":"虚构场景","gate":false,"rows":rows}),
    )?)?;
    let comments = db.list(bv, "", "")?;
    let result = wait(analyze(model(), 0, &comments))?;
    let ids = ai::citations(&result, 3);
    ensure!(ids.len() >= 2, "报告引用不足");
    println!("报告引用 {} 个样本", ids.len());
    let items: Vec<_> = texts
        .iter()
        .map(|body| Item {
            body: body.to_string(),
            ..Default::default()
        })
        .collect();
    let scope = sentiment::Scope::new("新展厅", false, bv, "", "", 0);
    let answers = sentiment::classify(
        &scope,
        &items,
        DEEPSEEK_URL.into(),
        FLASH.into(),
        model().secret()?,
    )?;
    ensure!(
        answers.iter().map(|a| a.state).eq([
            Label::Positive as usize,
            Label::Negative as usize,
            Label::Neutral as usize
        ]),
        "三条虚构评论分类未达预期"
    );
    println!("正面、负面、询问三条分类符合预期");
    let doc = Document::note("虚构场馆开放公告", "展厅", "新展厅每天上午九点开门。");
    db.stage_docs("test", std::slice::from_ref(&doc))?;
    db.review(
        "test",
        &doc.key(),
        1,
        &Policy {
            active: true,
            publish: true,
            remote: true,
            ..Default::default()
        },
    )?;
    let refs = db.lookup("test", bv, "展厅", "", false)?;
    ensure!(!refs.is_empty(), "测试资料未命中");
    let target = db.find(bv, "3")?.unwrap();
    let input = reply::payload(&[target], &refs, &Role::presets()[1].style);
    let answer = ai::chat(
        DEEPSEEK_URL.into(),
        FLASH.into(),
        model().secret()?,
        reply::PROMPT,
        input,
    )?;
    let (body, _) = reply::validate(&answer, refs.len())?;
    ensure!(
        body.contains('九') || body.contains('9'),
        "回答没有引用正确的时间"
    );
    println!("已核对草稿时间与资料引用。未执行发布。");
    Ok(())
}
