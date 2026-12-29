//! Single comment and scoped discussion lookup in the current application profile.
use crate::{
    accounts::Accounts,
    browser::Browser,
    capture, login,
    store::{Page, Store, parse_bv},
};
use anyhow::{Context, Result, ensure};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::core::HSTRING;

#[derive(Clone, serde::Serialize)]
pub struct Target {
    pub bv: String,
    pub author: String,
    pub text: String,
    pub id: String,
}
fn numeric(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}
impl Target {
    fn validate(&self) -> Result<()> {
        ensure!(
            parse_bv(&self.bv)? == self.bv
                && numeric(&self.author)
                && !self.text.trim().is_empty()
                && (self.id.is_empty() || numeric(&self.id)),
            "请填写准确的 BV 号、作者 UID 和主评论原文"
        );
        Ok(())
    }
    fn check(&self, p: &Page) -> Result<()> {
        ensure!(
            !p.gate && p.bv == self.bv && p.rows.len() == 1,
            "未找到唯一匹配的主评论，或站点要求登录"
        );
        let c = &p.rows[0];
        ensure!(
            numeric(&c.id)
                && (self.id.is_empty() || c.id == self.id)
                && c.uid == self.author
                && c.body == self.text
                && c.root.is_empty()
                && c.parent.is_empty(),
            "评论编号、作者、层级或原文不匹配"
        );
        Ok(())
    }
    fn locate(&self, web: &Browser, owner: &str, cancel: &mpsc::Receiver<()>) -> Result<Page> {
        self.validate()?;
        let who = login::verify(web, cancel)?.context("软件账号已过期，请在设置中重新登录")?;
        ensure!(who.uid == owner, "软件账号与在线身份不匹配");
        web.navigate(&self.bv)?;
        let script = HSTRING::from(
            include_str!("target.js").replace("/*target*/null", &serde_json::to_string(self)?),
        );
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        let mut next = start;
        let mut waiting = false;
        loop {
            login::pump();
            ensure!(
                matches!(cancel.try_recv(), Err(mpsc::TryRecvError::Empty)),
                "已取消"
            );
            ensure!(
                start.elapsed() < Duration::from_secs(35),
                "未在可见评论中找到指定主评论，请核对原文或访问状态"
            );
            if let Ok(value) = rx.try_recv() {
                waiting = false;
                if let Some(page) = value? {
                    self.check(&page)?;
                    return Ok(page);
                }
            }
            if !waiting && Instant::now() >= next {
                web.extract::<Page>(script.clone(), tx.clone())?;
                waiting = true;
                next = Instant::now() + Duration::from_millis(600);
            }
        }
    }
    /// Expand only this verified discussion. A partial read never marks the video complete.
    pub fn collect_thread(
        &self,
        db: &mut Store,
        accounts: &Accounts,
    ) -> Result<(usize, Option<usize>)> {
        self.validate()?;
        ensure!(numeric(&self.id), "请指定主评论编号");
        ensure!(db.blocked()?.is_none(), "采集已暂停");
        let owner = &accounts.current().context("请先在软件中登录")?.identity.uid;
        let (_host, web) = capture::background(&accounts.profile())?;
        let (_stop, cancel) = mpsc::channel();
        let mut page = self.locate(&web, owner, &cancel)?;
        let script = HSTRING::from(
            include_str!("../read.js")
                .replace("__BV__", &self.bv)
                .replace("__LATEST__", "false")
                .replace("/*discussion*/null", &serde_json::to_string(self)?),
        );
        let (tx, rx) = mpsc::channel::<Result<Option<Page>>>();
        let mut seen = std::collections::HashSet::new();
        let mut count = None;
        let start = Instant::now();
        let mut next = start;
        let mut pending = false;
        let mut idle = 0;
        while start.elapsed() < Duration::from_secs(120) {
            login::pump();
            if let Ok(result) = rx.try_recv() {
                pending = false;
                let batch = result?.context("目标讨论已不可见")?;
                ensure!(!batch.gate && batch.bv == self.bv, "请检查当前账号访问状态");
                count = batch.expected.get(&self.id).copied().or(count);
                let before = seen.len();
                for row in batch.rows {
                    if row.id == self.id {
                        ensure!(
                            row.uid == self.author
                                && row.body == self.text
                                && row.root.is_empty()
                                && row.parent.is_empty(),
                            "主评论已变化"
                        );
                        page.rows[0] = row;
                    } else {
                        ensure!(numeric(&row.id) && row.root == self.id, "楼中楼归属不匹配");
                        if seen.insert(row.id.clone()) {
                            page.rows.push(row);
                        }
                    }
                }
                if count == Some(seen.len()) {
                    break;
                }
                if batch.action.is_empty() && seen.len() == before {
                    idle += 1;
                } else {
                    idle = 0;
                }
                if idle >= 3 {
                    break;
                }
            }
            if !pending && Instant::now() >= next {
                web.extract::<Page>(script.clone(), tx.clone())?;
                pending = true;
                next = Instant::now() + Duration::from_millis(1300);
            }
        }
        ensure!(db.blocked()?.is_none(), "采集已暂停");
        db.merge(&page, &mut Default::default())?;
        Ok((seen.len(), count))
    }
    pub fn collect_one(&self, db: &mut Store, accounts: &Accounts) -> Result<String> {
        self.validate()?;
        ensure!(db.blocked()?.is_none(), "采集已暂停，请先检查访问状态");
        let owner = &accounts.current().context("请先在软件中登录")?.identity.uid;
        let (_host, web) = capture::background(&accounts.profile())?;
        let (_stop, cancel) = mpsc::channel();
        let page = self.locate(&web, owner, &cancel)?;
        let id = page.rows[0].id.clone();
        if let Some(old) = db.find(&self.bv, &id)? {
            ensure!(
                old.item.root.is_empty()
                    && old.item.uid == self.author
                    && old.item.body == self.text,
                "本机原评论与当前内容不一致，请先核对"
            );
        } else {
            db.merge(&page, &mut Default::default())?;
        }
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_target_is_bound_to_root_author_text_and_video() -> Result<()> {
        let mut t = Target {
            bv: "BV0000000001".into(),
            author: "42".into(),
            id: "100".into(),
            text: "测试".into(),
        };
        let mut page: Page = serde_json::from_value(
            serde_json::json!({"bv":t.bv,"title":"样例","gate":false,"rows":[
            {"id":"100","uid":"42","name":"示例","body":"测试","root":"","parent":"","time":"","likes":1}]}),
        )?;
        t.check(&page)?;
        page.gate = true;
        assert!(t.check(&page).is_err());
        page.gate = false;
        page.rows[0].parent = "9".into();
        assert!(t.check(&page).is_err());
        page.rows[0].parent.clear();
        for (field, wrong) in [
            ("uid", "43"),
            ("id", "101"),
            ("body", "不同"),
            ("root", "9"),
        ] {
            let mut other = serde_json::to_value(&page.rows[0])?;
            other[field] = wrong.into();
            page.rows.push(serde_json::from_value(other)?);
            assert!(t.check(&page).is_err());
            page.rows.reverse();
            let good = page.rows.pop().unwrap();
            assert!(t.check(&page).is_err());
            page.rows = vec![good];
        }
        t.bv = "BV0000000002".into();
        assert!(t.check(&page).is_err());
        Ok(())
    }
}
