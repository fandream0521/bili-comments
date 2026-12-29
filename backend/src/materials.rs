//! Typed documents supplement the quest graph. Nothing from GitHub is executed.
use crate::knowledge::{Document, Line};
use anyhow::{Context, Result, ensure};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, time::Duration};

pub const CATEGORIES: [(&str, &str); 6] = [
    ("characters", "角色"),
    ("books", "书籍"),
    ("artifacts", "圣遗物"),
    ("weapons", "武器"),
    ("creatures", "生物"),
    ("misc", "杂项"),
];
pub const FORMATS: [(u8, &str); 4] = [
    (0, "纯文本"),
    (1, "Markdown"),
    (2, "CSV 表格"),
    (3, "JSON 数据"),
];
pub const LIMIT: usize = 1024 * 1024;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub enum Origin {
    Ebook { path: String, commit: String },
    Markdown,
    Csv,
    Json,
}
impl Origin {
    pub fn key(&self, title: &str) -> String {
        match self {
            Self::Ebook { path, .. } => format!("gi-ebook:{path}"),
            Self::Markdown => format!("md:{title}"),
            Self::Csv => format!("csv:{title}"),
            Self::Json => format!("json:{title}"),
        }
    }
    pub fn online(&self) -> bool {
        matches!(self, Self::Ebook { .. })
    }
    pub fn format(&self) -> u8 {
        match self {
            Self::Markdown => 1,
            Self::Csv => 2,
            Self::Json => 3,
            _ => 0,
        }
    }
    pub fn url(&self, line: Option<usize>) -> Result<String> {
        let Self::Ebook { path, commit } = self else {
            anyhow::bail!("本地资料")
        };
        let suffix = line.map_or(String::new(), |n| format!("?plain=1#L{n}"));
        Ok(format!(
            "https://github.com/MIN-121/GI-Ebook/blob/{}{suffix}",
            location(path, commit)?
        ))
    }
}
fn path_parts(path: &str) -> Option<(&str, &str)> {
    let (cat, file) = path.split_once('/')?;
    if !CATEGORIES.iter().any(|(c, _)| *c == cat)
        || file.contains(['/', '\\'])
        || file.chars().any(char::is_control)
        || file.starts_with('.')
    {
        return None;
    }
    Some((cat, file.strip_suffix(".md")?))
}
fn location(path: &str, commit: &str) -> Result<String> {
    let (cat, file) = path_parts(path).context("无效的资料路径")?;
    ensure!(
        commit.len() == 40 && commit.bytes().all(|c| c.is_ascii_hexdigit()),
        "无效的仓库版本"
    );
    const SAFE: percent_encoding::AsciiSet =
        NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_');
    Ok(format!(
        "{commit}/{cat}/{}.md",
        utf8_percent_encode(file, &SAFE)
    ))
}
#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub category: String,
    pub name: String,
    pub attributes: String,
    pub bytes: usize,
    commit: String,
    blob: String,
}
impl Entry {
    pub fn key(&self) -> String {
        format!("gi-ebook:{}", self.path)
    }
    pub fn origin(&self) -> Origin {
        Origin::Ebook {
            path: self.path.clone(),
            commit: self.commit.clone(),
        }
    }
    pub fn matches(&self, cat: &str, query: &str) -> bool {
        (cat.is_empty() || self.category == cat)
            && query
                .split_whitespace()
                .all(|w| self.path.contains(w) || self.category.contains(w))
    }
    pub(crate) fn parse(&self, raw: &str) -> Result<Document> {
        let mut d = local(
            1,
            &self.name,
            &format!("原神 GI-Ebook {} {}", self.category, self.attributes),
            raw,
        )?;
        d.chapter = format!("原神资料 · {}", self.category);
        d.origin = Some(self.origin());
        Ok(d)
    }
}
pub fn directory(tree: Value) -> Result<Vec<Entry>> {
    ensure!(tree["truncated"] == false, "仓库目录不完整，请稍后重试");
    let commit = tree["sha"].as_str().context("目录缺少版本")?;
    let mut entries = Vec::new();
    for file in tree["tree"].as_array().context("无法解析仓库目录")? {
        if file["type"] != "blob" || file["mode"] != "100644" {
            continue;
        }
        let path = file["path"].as_str().unwrap_or_default();
        let Some((cat, stem)) = path_parts(path) else {
            continue;
        };
        let bytes = file["size"].as_u64().unwrap_or_default() as usize;
        if bytes == 0 || bytes > LIMIT {
            continue;
        }
        let category = CATEGORIES.iter().find(|(c, _)| *c == cat).unwrap().1;
        let (meta, name) = match cat {
            "misc" => ("", stem),
            "characters" | "creatures" => stem.rsplit_once('-').unwrap_or(("", stem)),
            _ => stem.split_once('-').unwrap_or(("", stem)),
        };
        let blob = file["sha"].as_str().context("目录缺少文件标识")?;
        ensure!(
            blob.len() == 40 && blob.bytes().all(|c| c.is_ascii_hexdigit()),
            "文件标识无效"
        );
        entries.push(Entry {
            path: path.into(),
            category: category.into(),
            name: name.into(),
            attributes: meta.replace('-', " · "),
            bytes,
            commit: commit.into(),
            blob: blob.into(),
        });
    }
    ensure!(!entries.is_empty(), "目录中没有可读的 Markdown");
    location(&entries[0].path, commit)?;
    Ok(entries)
}
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .max_idle_connections(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent()
}
fn get(client: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>> {
    let accept = if url.contains("/git/blobs/") {
        "application/vnd.github.raw+json"
    } else {
        "*/*"
    };
    let mut res = client
        .get(url)
        .header("User-Agent", "BiliComments-GI-Library")
        .header("Accept", accept)
        .call()?;
    ensure!(res.status().is_success(), "站点未返回可用资料");
    Ok(res.body_mut().with_config().limit(limit).read_to_vec()?)
}
pub fn list() -> Result<Vec<Entry>> {
    let bytes = get(
        &agent(),
        "https://api.github.com/repos/MIN-121/GI-Ebook/git/trees/main?recursive=1",
        4 * 1024 * 1024,
    )
    .context("读取 GitHub 目录失败")?;
    directory(serde_json::from_slice(&bytes)?)
}
pub const BATCH: usize = 20;
pub fn fetch(
    entries: Vec<Entry>,
    bulk: bool,
    progress: impl Fn(usize) -> bool,
) -> Result<Vec<Document>> {
    ensure!(
        (1..=BATCH).contains(&entries.len()),
        "每批请选择 1 至 {BATCH} 份资料"
    );
    let client = agent();
    let mut docs = Vec::new();
    for e in entries {
        ensure!(progress(docs.len()), "已取消");
        let raw = || {
            let url = format!(
                "https://raw.githubusercontent.com/MIN-121/GI-Ebook/{}",
                location(&e.path, &e.commit)?
            );
            get(&client, &url, LIMIT as u64)
        };
        // Large selections use the pinned Markdown directly, one file at a time.
        let data = if bulk {
            raw()
        } else {
            let url = format!(
                "https://api.github.com/repos/MIN-121/GI-Ebook/git/blobs/{}",
                e.blob
            );
            get(&client, &url, LIMIT as u64).or_else(|err| {
                if let Some(ureq::Error::StatusCode(_)) = err.downcast_ref::<ureq::Error>() {
                    return Err(err);
                }
                ensure!(progress(docs.len()), "已取消");
                std::thread::sleep(Duration::from_millis(450));
                raw()
            })
        }
        .with_context(|| format!("读取 {} 失败", e.path))?;
        ensure!(data.len() == e.bytes, "{} 与目录大小不符，已停止", e.path);
        docs.push(
            e.parse(std::str::from_utf8(&data)?)
                .with_context(|| format!("解析 {} 失败", e.path))?,
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(docs)
}

mod local;
pub use local::{LocalInput, local};
#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn material_versions() -> Result<()> {
        let mut db = Store::open(":memory:")?;
        let d = local(
            1,
            "测试",
            "地区",
            "# 测试\n## 甲\n\n第一项\n解释\n\n第二项\n## 乙\n\n第三项",
        )?;
        assert_eq!(d.lines.len(), 3);
        assert_eq!(d.lines[0].source_line, Some(4));
        assert_eq!(d.lines[0].next, [2]);
        assert!(d.lines[1].next.is_empty() && d.lines[2].prev.is_empty());
        let csv = local(
            2,
            "测试",
            "",
            "角色,倍率 (%),附注\n青,15,\"第一,行\"\n红,40,样本",
        )?;
        assert_eq!(csv.lines.len(), 2);
        assert!(csv.lines[0].body.contains("第一,行"));
        let json = local(
            3,
            "测试",
            "",
            r#"[{"名称":"卡片","等级":7,"属性":{"防御":90}},{"名称":"名片","等级":10}]"#,
        )?;
        assert_eq!(json.lines.len(), 2);
        assert!(local(2, "坏表", "", "列,列\n1,2").is_err());
        assert!(local(2, "坏表", "", "甲,乙\n1").is_err());
        assert!(local(3, "坏表", "", "[1]").is_err());
        let docs = vec![d, csv, json, Document::note("测试", "", "纯文字")];
        assert_eq!(db.stage_docs("a", &docs)?, 4);
        for d in &docs {
            assert!(
                db.lookup("a", "", "测试", "", false)?
                    .iter()
                    .all(|x| x.key != d.key())
            );
            db.review(
                "a",
                &d.key(),
                1,
                &crate::knowledge::Policy {
                    active: true,
                    ..Default::default()
                },
            )?;
        }
        assert_eq!(db.lookup("a", "", "倍率 15", "", false)?.len(), 1);
        assert!(db.lookup("a", "", "青 40", "", false)?.is_empty());
        assert_eq!(db.lookup("a", "", "卡片 防御", "", false)?.len(), 1);
        assert!(db.lookup("b", "", "卡片 防御", "", false)?.is_empty());
        assert!(db.lookup("a", "", "卡片 防御", "", true)?.is_empty());
        Ok(())
    }

    #[test]
    fn material_pinned_source_and_rollback() -> Result<()> {
        let tree = serde_json::json!({"sha":"a".repeat(40),"truncated":false,"tree":[
            {"path":"books/1.0-档案.md","type":"blob","mode":"100644","size":32,"sha":"b".repeat(40)},
            {"path":"books/images/extra.md","type":"blob","mode":"100644","size":33},
            {"path":"README.md","type":"blob","mode":"100644","size":12},
            {"path":"books/not-a-book.md","type":"blob","mode":"120000","size":12}
        ]});
        let mut list = directory(tree)?;
        assert_eq!(list.len(), 1);
        let mut e = list.remove(0);
        assert!(location("books/../file.md", &e.commit).is_err());
        assert!(e.matches("书籍", "档案 1.0"));
        let mut db = Store::open(":memory:")?;
        let d = e.parse("# 档案\n## 第一卷\n\n旧条目")?;
        let key = d.key();
        db.stage_docs("1", &[d])?;
        let policy = crate::knowledge::Policy {
            active: true,
            ..Default::default()
        };
        db.review("1", &key, 1, &policy)?;
        e.commit = "c".repeat(40);
        let v2 = e.parse("# 档案\n## 第二卷\n\n新条目")?;
        assert!(
            db.stage_docs("1", &[v2.clone(), Document::note("", "", "")])
                .is_err()
        );
        assert_eq!(db.documents("1")?[0].head, 1);
        db.stage_docs("1", &[v2])?;
        let old = db.lookup("1", "", "第一卷", "", false)?.remove(0);
        assert!(
            old.origin
                .as_ref()
                .unwrap()
                .url(old.line.source_line)?
                .ends_with("?plain=1#L4")
        );
        assert!(db.lookup("1", "", "新条目", "", false)?.is_empty());
        db.review("1", &key, 2, &policy)?;
        assert!(db.resolve("1", "", &old, old.line.id, false)?.is_none());
        assert_eq!(
            db.lookup("1", "", "新条目", "", false)?[0].origin,
            Some(e.origin())
        );
        Ok(())
    }
    #[test]
    #[ignore = "验证大批导入所用的固定版本 Markdown，仅下载一个公开样本"]
    fn material_bulk_sample() -> Result<()> {
        let folder = std::env::var_os("GI_EBOOK_SAMPLE").context("需要本地目录快照")?;
        let tree = std::fs::read(std::path::PathBuf::from(folder).join("tree.json"))?;
        let mut entries = directory(serde_json::from_slice(&tree)?)?;
        let first = entries.remove(0);
        let origin = first.origin();
        let docs = fetch(vec![first], true, |_| true)?;
        assert_eq!(docs[0].origin.as_ref(), Some(&origin));
        assert!(!docs[0].lines.is_empty());
        Ok(())
    }
    #[test]
    #[ignore = "读取 GI-Ebook 公开目录及各类一个文件"]
    fn material_site() -> Result<()> {
        let entries = list()?;
        println!("总数 {}", entries.len());
        let mut pick = Vec::new();
        for (cat, word) in [
            ("角色", "安柏"),
            ("书籍", "与神性同行"),
            ("圣遗物", "冒险家"),
            ("武器", "以理服人"),
            ("生物", "丛林树蛙"),
            ("杂项", "风之翼"),
        ] {
            let e = entries
                .iter()
                .find(|e| e.category == cat && e.name == word)
                .context("样本不在目录中")?;
            pick.push(e.clone());
        }
        let mut docs = fetch(pick, false, |_| true)?;
        let mut db = Store::open(":memory:")?;
        db.stage_docs("guest", &docs)?;
        for d in &docs {
            println!("{} {} {} 段", d.title, d.chapter, d.lines.len());
            db.review(
                "guest",
                &d.key(),
                1,
                &crate::knowledge::Policy {
                    active: true,
                    ..Default::default()
                },
            )?;
        }
        if let Some(Origin::Ebook { commit, .. }) = &mut docs[0].origin {
            *commit = "0".repeat(40);
        }
        assert_eq!(db.stage_docs("guest", &docs)?, 0);
        for (query, category) in [
            ("安柏 侦察骑士", "角色"),
            ("安柏 初始之翼", "杂项"),
            ("冒险家之花", "圣遗物"),
            ("神性 序言", "书籍"),
            ("以理服人", "武器"),
            ("丛林树蛙", "生物"),
        ] {
            let hits = db.lookup("guest", "", query, &format!("原神资料 · {category}"), false)?;
            let h = hits.first().with_context(|| format!("未命中 {query}"))?;
            let url = h.origin.as_ref().unwrap().url(h.line.source_line)?;
            assert!(url.contains("?plain=1#L"));
            println!("{query} -> {} {:?}", h.line.who, h.line.source_line);
        }
        Ok(())
    }
}
