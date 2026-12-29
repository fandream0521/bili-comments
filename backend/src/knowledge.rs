use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    time::Duration,
};

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct Line {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_line: Option<usize>,
    pub id: u64,
    pub who: String,
    pub body: String,
    pub prev: Vec<u64>,
    pub next: Vec<u64>,
    pub scene: String,
    pub option: bool,
}
impl Line {
    pub fn label(&self) -> String {
        format!(
            "{}{} · {}",
            self.who,
            if self.option {
                "（分支选项）"
            } else {
                ""
            },
            self.body
        )
    }
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Document {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::materials::Origin>,
    pub title: String,
    pub chapter: String,
    pub tags: String,
    pub quest: Option<u64>,
    pub lines: Vec<Line>,
    pub raw: String,
}
impl Document {
    pub fn key(&self) -> String {
        if let Some(source) = &self.origin {
            return source.key(&self.title);
        }
        self.quest
            .map(|q| format!("gi:{q}"))
            .unwrap_or_else(|| format!("note:{}", self.title))
    }
    pub fn note(title: &str, tags: &str, raw: &str) -> Self {
        let mut lines = Vec::new();
        for para in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
            let chars: Vec<_> = para.chars().collect();
            for start in (0..chars.len()).step_by(450) {
                let end = (start + 500).min(chars.len());
                lines.push(Line {
                    id: lines.len() as u64 + 1,
                    who: "资料".into(),
                    body: chars[start..end].iter().collect(),
                    ..Default::default()
                });
                if end == chars.len() {
                    break;
                }
            }
        }
        Self {
            origin: None,
            title: title.trim().into(),
            tags: tags.trim().into(),
            raw: raw.into(),
            chapter: "我的资料".into(),
            quest: None,
            lines,
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub active: bool,
    pub publish: bool,
    pub remote: bool,
    pub auto: bool,
    pub reader: String,
    pub bv: String,
    pub expires: i64,
}
#[derive(Debug)]
pub struct Revision {
    pub number: i64,
    pub saved: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub key: String,
    pub title: String,
    pub chapter: String,
    pub head: i64,
    pub live: i64,
    pub count: usize,
    pub policy: Policy,
}
impl Summary {
    pub fn batch_eligible(&self, now: i64) -> bool {
        self.head > self.live
            && (self.live == 0 || self.policy.active)
            && (self.policy.expires == 0 || self.policy.expires > now)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    #[serde(default)]
    pub origin: Option<crate::materials::Origin>,
    pub owner: String,
    pub key: String,
    pub rev: i64,
    pub title: String,
    pub chapter: String,
    pub quest: Option<u64>,
    pub line: Line,
}
pub const GLOSSARY_KEY: &str = "note:检索词表";

pub fn terms(s: &str) -> String {
    let mut tokens = Vec::new();
    let mut last = None;
    let mut word = String::new();
    for c in s.chars().chain([' ']) {
        if c.is_ascii_alphanumeric() {
            word.push(c.to_ascii_lowercase());
            last = None;
            continue;
        }
        if !word.is_empty() {
            tokens.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            if let Some(a) = last {
                tokens.push(format!("{a}{c}"));
            }
            last = Some(c);
        } else {
            last = None;
        }
    }
    tokens.join(" ")
}
mod quests;
#[cfg(test)]
pub(crate) use quests::decode;
pub use quests::{Quest, Source, assemble, catalog};
#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    #[test]
    fn v2_kb_chunks() {
        let d = Document::note("标题", "标签", &"文".repeat(951));
        assert_eq!(
            d.lines
                .iter()
                .map(|l| l.body.chars().count())
                .collect::<Vec<_>>(),
            [500, 500, 51]
        );
    }
    #[test]
    #[ignore = "需显式指定本地公开样本目录"]
    fn v2_kb_samples() -> Result<()> {
        let path = std::path::PathBuf::from(std::env::var_os("GI_SAMPLES").context("GI_SAMPLES")?);
        let read = |name: &str| decode(&std::fs::read(path.join(format!("_{name}.json.gz")))?);
        let list = catalog(read("catalog")?)?;
        let mut db = Store::open(":memory:")?;
        for (id, count) in [(354, 33), (356, 28), (7037, 292)] {
            let x = list.iter().find(|q| q.id == id).unwrap();
            let d = assemble(
                x,
                &read(&format!("quest_{id}"))?,
                &read(&format!("text_{}-CHS", x.part))?,
            )?;
            assert_eq!(d.lines.len(), count);
            db.stage_docs("guest", &[d])?;
            db.review(
                "guest",
                &format!("gi:{id}"),
                1,
                &Policy {
                    active: true,
                    ..Default::default()
                },
            )?;
        }
        let hits = db.lookup("guest", "", "应急食品", "", false)?;
        let h = &hits[0];
        assert_eq!(h.line.id, 3540412);
        assert!(h.line.option);
        assert_eq!(h.line.who, "旅行者");
        assert_eq!(h.line.next, [3540413]);
        let a = db.resolve("guest", "", h, h.line.prev[0], false)?.unwrap();
        assert_eq!(a.line.next, [3540409, 3540412]);
        let hits = db.lookup("guest", "", "安柏 风之翼", "", false)?;
        assert_eq!(hits.len(), 2);
        let gift = hits.iter().find(|h| h.line.id == 3560402).unwrap();
        assert_eq!(gift.line.prev, [3560401]);
        assert!(!gift.line.body.contains("color"));
        Ok(())
    }
    #[test]
    #[ignore = "手动测试公开目录和蒙德序章，最多 12 项"]
    fn v2_kb_site() -> Result<()> {
        let src = Source::new();
        let quests = src
            .list()?
            .into_iter()
            .filter(|q| q.linked() && q.matches("魔神任务 捕风的异乡人"))
            .take(12)
            .collect();
        let docs = src.fetch(quests, |_| true)?;
        println!(
            "公开目录验证，共 {} 任务 {} 句",
            docs.len(),
            docs.iter().map(|d| d.lines.len()).sum::<usize>()
        );
        assert!(
            docs.iter()
                .any(|d| d.lines.iter().any(|l| l.id == 3540412 && l.option))
        );
        let mut db = Store::open(":memory:")?;
        db.stage_docs("guest", &docs)?;
        for d in &docs {
            db.review(
                "guest",
                &d.key(),
                1,
                &Policy {
                    active: true,
                    ..Default::default()
                },
            )?;
        }
        assert!(
            db.lookup("guest", "", "风之翼", "", false)?
                .iter()
                .any(|h| h.line.id == 3560402)
        );
        Ok(())
    }
}

#[test]
fn v2_kb_alignment() -> Result<()> {
    let x = Quest {
        id: 1,
        title: "分支".into(),
        category: "样例".into(),
        chapter_title: None,
        lines: 3,
        status: "has_dialogue".into(),
        part: 2,
    };
    let mut g = serde_json::json!({"quest":{"id":1},"nodes":[
        {"id":10,"next":[11,12],"flow_next":[{"choices":[{}]}]},
        {"id":11,"speaker_zh":"旅行者","incoming":[10]},
        {"id":12,"speaker_zh":"旅行者","incoming":[10]}
    ]});
    let pack = serde_json::json!({"1":{"text":[["问题","角色",null,null],["选项",null,null,null],["甲",null,null,null],["乙",null,null,null]]}});
    let d = assemble(&x, &g, &pack)?;
    assert_eq!(d.lines[2].body, "乙");
    assert!(d.lines[1].option);
    g["nodes"][0]["next"][0] = serde_json::json!(99);
    assert!(assemble(&x, &g, &pack).is_err());
    g["nodes"][0]["next"][0] = serde_json::json!(11);
    g["nodes"][0]["flow_next"] = Value::Null;
    assert!(assemble(&x, &g, &pack).is_err());
    Ok(())
}
