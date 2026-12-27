//! Shared comment, author and video types. No persistence or window dependencies.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
pub fn parse_bv(input: &str) -> Result<String> {
    let text = input.trim();
    let id = if text.starts_with("BV") {
        text
    } else {
        let tail = [
            "https://www.bilibili.com/video/",
            "https://m.bilibili.com/video/",
            "https://bilibili.com/video/",
            "www.bilibili.com/video/",
            "http://www.bilibili.com/video/",
        ]
        .iter()
        .find_map(|v| text.strip_prefix(v))
        .unwrap_or_default();
        tail.split(['/', '?', '#']).next().unwrap_or_default()
    };
    ensure!(
        id.starts_with("BV") && id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        "请输入完整的 BV 号或 B 站视频链接"
    );
    Ok(id.to_owned())
}

#[derive(Debug, Deserialize, Serialize, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Media {
    pub pictures: Vec<String>,
    pub emotes: Vec<Emote>,
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Emote {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Comment {
    pub id: String,
    pub uid: String,
    pub name: String,
    pub body: String,
    pub root: String,
    pub parent: String,
    pub time: String,
    pub likes: i64,
    #[serde(default)]
    pub media: Media,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Row {
    pub bv: String,
    pub title: String,
    pub item: Comment,
}
impl Row {
    pub fn url(&self) -> String {
        format!("https://www.bilibili.com/video/{}/", self.bv)
    }
    pub fn kind(&self) -> &'static str {
        if self.item.root.is_empty() {
            "主评论"
        } else {
            "楼中楼"
        }
    }
}
#[derive(Clone)]
pub struct User {
    pub uid: String,
    pub name: String,
    pub total: usize,
    pub videos: usize,
    pub roots: usize,
    pub likes: i64,
    pub first: String,
    pub last: String,
}
impl User {
    pub fn replies(&self) -> usize {
        self.total - self.roots
    }
}
pub struct Video {
    pub bv: String,
    pub title: String,
    pub total: Option<i64>,
    pub gate: bool,
}
