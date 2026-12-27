#[test]
fn v2_mention_only_exact_explicit_other_user() {
    let mut e = Event::example(100);
    assert!(e.check("23", 99).is_ok());
    assert!(e.check("23", 100).is_err());
    assert!(e.check("24", 99).is_err());
    e.author = "23".into();
    assert!(e.check("23", 99).is_err());
    e.author = "42".into();
    for source in [Source::Reply, Source::Text, Source::Imported] {
        e.source = source;
        assert!(e.check("23", 99).is_err());
    }
    e.source = Source::Explicit;
    e.targets = vec!["123".into()];
    assert!(e.check("23", 99).is_err());
    e.targets.push("23".into());
    assert!(e.check("23", 99).is_ok());
    e.created = 0;
    assert!(e.check("23", 0).is_err());
}

use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Explicit,
    Reply,
    Text,
    Imported,
}

#[derive(Clone)]
pub struct Event {
    pub notice: String,
    pub bv: String,
    pub id: String,
    pub root: String,
    pub author: String,
    pub targets: Vec<String>,
    pub created: i64,
    pub source: Source,
}

fn uid(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('0') && s.bytes().all(|c| c.is_ascii_digit())
}

impl Event {
    // Synthetic fixtures are never constructed from a nickname match or delivered to a sender.
    pub fn example(created: i64) -> Self {
        Self {
            notice: "101".into(),
            bv: "BV1pjmDznE1N".into(),
            id: "100".into(),
            root: "100".into(),
            author: "42".into(),
            targets: vec!["23".into()],
            created,
            source: Source::Explicit,
        }
    }
    pub fn check(&self, owner: &str, enabled: i64) -> Result<(), &'static str> {
        match self.source {
            Source::Reply => return Err("普通回复称呼不算主动提及"),
            Source::Text => return Err("只有正文匹配，缺少明确提及证据"),
            Source::Imported => return Err("导入和历史回填只供人工查看"),
            Source::Explicit => {}
        }
        if !uid(owner)
            || !uid(&self.author)
            || !uid(&self.root)
            || !uid(&self.id)
            || self.notice.trim().is_empty()
            || crate::store::parse_bv(&self.bv).as_deref().ok() != Some(self.bv.as_str())
        {
            return Err("账号、作者或视频评论标识不完整");
        }
        if owner == self.author {
            return Err("本人发言");
        }
        if !self.targets.iter().any(|t| t == owner) {
            return Err("目标 UID 与当前账号不一致");
        }
        if enabled <= 0 || self.created <= enabled {
            return Err("未知时间或启用前的历史事件");
        }
        Ok(())
    }
}

// A fresh set per replay. There is intentionally no live notification cursor.
#[derive(Default)]
pub struct Seen {
    notices: HashSet<(String, String)>,
    comments: HashSet<(String, String, String)>,
}
impl Seen {
    pub fn accept(&mut self, owner: &str, enabled: i64, e: &Event) -> Result<(), &'static str> {
        e.check(owner, enabled)?;
        if !self.notices.insert((owner.into(), e.notice.clone())) {
            return Err("通知已处理");
        }
        if !self
            .comments
            .insert((owner.into(), e.bv.clone(), e.id.clone()))
        {
            return Err("同一条评论已经处理");
        }
        Ok(())
    }
}

pub fn candidate(body: &str, name: &str) -> bool {
    if name.trim().is_empty() {
        return false;
    }
    let needle = format!("@{name}");
    let body = crate::ai::content(body);
    body.match_indices(&needle).any(|(i, _)| {
        let tail = &body[i + needle.len()..];
        tail.chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || "，。！？、：；,.!?:;~～…）)]】@".contains(c))
    })
}

#[test]
fn v2_mention_dedup_and_names() {
    let mut seen = Seen::default();
    let mut e = Event::example(100);
    e.targets.push("24".into());
    assert!(seen.accept("23", 99, &e).is_ok());
    assert!(seen.accept("23", 99, &e).is_err());
    assert!(seen.accept("24", 99, &e).is_ok());
    e.notice = "102".into();
    assert!(seen.accept("23", 99, &e).is_err());
    e.bv = "BV1tQmXzNE1k".into();
    e.notice = "103".into();
    assert!(seen.accept("23", 99, &e).is_ok());
    assert!(!candidate("回复 @小王：谢谢", "小王"));
    assert!(!candidate("@小王子 谢谢", "小王"));
    assert!(candidate("回复 @小王：也请 @小王 看看", "小王"));
    assert!(candidate("@小王！", "小王"));
}
