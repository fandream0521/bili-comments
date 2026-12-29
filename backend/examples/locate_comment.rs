//! Uses the application's selected account and store. No publishing operation.
use anyhow::{Result, ensure};
use bili_backend::{accounts::Accounts, reply::manual::Target, services::storage::Storage};
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        matches!(args.len(), 3 | 4),
        "用法：locate_comment BV号 作者UID 主评论全文 [展开讨论的主评论编号]"
    );
    let storage = Storage::local();
    let accounts = Accounts::open(storage.profiles())?;
    let mut db = storage.open()?;
    let target = Target {
        bv: args[0].clone(),
        author: args[1].clone(),
        text: args[2].clone(),
        id: args.get(3).cloned().unwrap_or_default(),
    };
    if args.len() == 4 {
        let (seen, total) = target.collect_thread(&mut db, &accounts)?;
        println!(
            "已读取 {} 条楼中楼，站点标注 {} 条",
            seen,
            total.map_or("未知".to_string(), |n| n.to_string())
        );
        return Ok(());
    }
    let id = target.collect_one(&mut db, &accounts)?;
    let c = db.find(&target.bv, &id)?.unwrap().item;
    println!(
        "软件账号核验通过。主评论 {} · {} · {} · {}",
        c.id, c.name, c.time, c.body
    );
    Ok(())
}
