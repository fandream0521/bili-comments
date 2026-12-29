//! Read-only live check. Does not confirm or publish a draft.
use anyhow::{Context, Result, ensure};
use bili_backend::{
    accounts::Accounts,
    services::{publishing::Check, storage::Storage},
};
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(args.len() == 2, "用法：check_reply BV号 评论编号");
    let storage = Storage::local();
    let accounts = Accounts::open(storage.profiles())?;
    let db = storage.open()?;
    let owner = &accounts.current().context("请登录")?.identity.uid;
    let mut task = Check::start(&db, &accounts, db.check_draft(owner, &args[0], &args[1])?)?;
    while !task.poll(&db)? {
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
    println!("只读检查通过。账号、视频、主楼和目标原文一致。未提交回复。");
    Ok(())
}
