//! Save or revise a manual draft for an existing root, without opening a publisher.
use anyhow::{Context, Result, ensure};
use bili_backend::{accounts::Accounts, reply, services::storage::Storage};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 3 || (args.len() == 4 && args[3] == "--revise"),
        "用法：prepare_reply BV号 主评论编号 作者UID [--revise]，修改时标准输入首行为原单行草稿，随后为新正文"
    );
    let (bv, id, author) = (&args[0], &args[1], &args[2]);
    let storage = Storage::local();
    let accounts = Accounts::open(storage.profiles())?;
    let owner = &accounts.current().context("请先登录")?.identity.uid;
    let db = storage.open()?;
    let (path, complete) = reply::context(&db, bv, id)?;
    ensure!(
        complete && path.len() == 1 && path[0].item.uid == *author && author != owner,
        "不是指定主评论或作者"
    );
    let version = reply::version(&path);
    let draft = std::io::read_to_string(std::io::stdin())?;
    let body = if args.len() == 4 {
        let (old, new) = draft.split_once('\n').context("缺少原稿或新正文")?;
        let current = db.check_draft(owner, bv, id)?;
        ensure!(
            current.body == old.trim_end_matches('\r') && current.refs.is_empty(),
            "原稿有改动或含引用，未覆盖"
        );
        new.trim()
    } else {
        ensure!(
            !db.delivery_blocked(owner, bv, id)?
                && db.read_reply(owner, bv, id, &version)?.0.is_empty(),
            "已有草稿或处理记录，未覆盖"
        );
        draft.trim()
    };
    ensure!(
        !body.is_empty() && body.chars().count() as i64 <= db.reply_rules(owner)?.max_len,
        "正文为空或超过上限"
    );
    db.save_reply(owner, (bv, id), body, &[], &version, None)?;
    let checked = db.check_draft(owner, bv, id)?;
    ensure!(checked.body == body, "草稿与预期不一致");
    println!("已核对 {} 字草稿。未发送。", body.chars().count());
    Ok(())
}
