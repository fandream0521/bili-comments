use crate::{
    browser::responses::ReplyBatch,
    store::{Comment, Emote, Media, Page},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn id(v: &Value) -> String {
    if let Some(n) = v.as_u64().filter(|n| *n > 0) {
        return n.to_string();
    }
    v.as_str()
        .filter(|s| s.parse::<u64>().is_ok_and(|n| n > 0))
        .unwrap_or_default()
        .into()
}
fn field(v: &Value, key: &str) -> String {
    let s = id(&v[format!("{key}_str")]);
    if s.is_empty() { id(&v[key]) } else { s }
}

fn media(v: &Value, body: &str, author: bool) -> Media {
    let content = &v["content"];
    let pictures = content["pictures"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["img_src"].as_str())
        .filter(|s| !s.is_empty())
        .take(9)
        .map(String::from)
        .collect();
    let mut emotes: Vec<_> = content["emote"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| !name.is_empty() && body.contains(name.as_str()))
        .filter_map(|(name, e)| {
            Some(Emote {
                name: name.clone(),
                url: e["url"].as_str()?.into(),
            })
        })
        .collect();
    emotes.sort_by_key(|e| body.find(&e.name));
    emotes.truncate(24);
    let control = &v["reply_control"];
    let mut tags: Vec<String> = Vec::new();
    let mut tag = |s: &str| {
        if !s.trim().is_empty()
            && s.chars().count() <= 40
            && tags.len() < 12
            && !tags.iter().any(|t| t == s)
        {
            tags.push(s.to_string());
        }
    };
    if control["is_up_top"] == true {
        tag("置顶");
    }
    if author {
        tag("UP主");
    }
    if v["up_action"]["like"] == true {
        tag("UP主觉得很赞");
    }
    if control["up_reply"] == true {
        tag("UP主回复");
    }
    if control["is_hot"] == true {
        tag("热评");
    }
    for item in v["card_label"].as_array().into_iter().flatten() {
        if let Some(s) = item["text_content"].as_str() {
            tag(s);
        }
    }
    let mut parts = body.split('#').skip(1);
    while let (Some(topic), Some(_)) = (parts.next(), parts.next()) {
        if !topic.contains(['\n', '\r']) && (1..=36).contains(&topic.chars().count()) {
            tag(&format!("#{topic}#"));
        }
    }
    Media {
        pictures,
        emotes,
        tags,
    }
}

fn comment(v: &Value, aid: &str, owner: &str, root: &str) -> Option<Comment> {
    if aid.is_empty() || id(&v["oid"]) != aid || v["type"] != 1 {
        return None;
    }
    let cid = field(v, "rpid");
    let uid = id(&v["mid"]);
    if cid.is_empty() || uid.is_empty() || !v["content"].is_object() {
        return None;
    }
    let mut actual = field(v, "root");
    if !root.is_empty() {
        if !actual.is_empty() && actual != root {
            return None;
        }
        actual = root.into();
    }
    let text = v["content"]["message"].as_str().unwrap_or("");
    let media = media(v, text, uid == owner);
    let body = if !text.is_empty() {
        text
    } else if !media.pictures.is_empty() {
        "[图片]"
    } else {
        return None;
    };
    let ts = v["ctime"]
        .as_i64()
        .filter(|n| (1..=32_503_680_000).contains(n))?
        + 28800;
    let date = crate::calendar::Date::new(1970, 1, 1)
        .unwrap()
        .add_days(ts / 86400);
    Some(Comment {
        id: cid,
        uid,
        name: v["member"]["uname"].as_str().unwrap_or("").into(),
        body: body.into(),
        root: actual,
        parent: field(v, "parent"),
        time: format!(
            "{date} {:02}:{:02}:{:02}",
            ts / 3600 % 24,
            ts / 60 % 60,
            ts % 60
        ),
        likes: v["like"].as_i64().unwrap_or_default(),
        media,
    })
}

// Network rows can arrive before the page paints them or after it has
// replaced the previous replies. Keep DOM-only fields when both are present.
pub(super) fn merge(page: &mut Page, batches: Vec<ReplyBatch>, seen: &HashSet<String>) -> usize {
    if page.gate || page.aid.is_empty() || batches.is_empty() {
        return 0;
    }
    let mut ids: HashMap<_, _> = page
        .rows
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.clone(), i))
        .collect();
    let mut save = |mut c: Comment| {
        if let Some(&idx) = ids.get(&c.id) {
            let existing = &mut page.rows[idx];
            if existing.root != c.root {
                return;
            }
            if c.media.pictures.is_empty() {
                c.media.pictures = std::mem::take(&mut existing.media.pictures);
            }
            if c.media.emotes.is_empty() {
                c.media.emotes = std::mem::take(&mut existing.media.emotes);
            }
            for tag in existing.media.tags.drain(..) {
                if !c.media.tags.contains(&tag) && c.media.tags.len() < 12 {
                    c.media.tags.push(tag);
                }
            }
            if c.name.is_empty() {
                c.name = std::mem::take(&mut existing.name);
            }
            *existing = c;
        } else if !seen.contains(&c.id) {
            ids.insert(c.id.clone(), page.rows.len());
            page.rows.push(c);
        }
    };
    let mut count = 0;
    for batch in batches {
        if batch.latest.is_some_and(|latest| latest != page.latest) {
            continue;
        }
        for raw in batch.rows {
            let Some(c) = comment(&raw, &page.aid, &page.owner, "") else {
                continue;
            };
            if c.root.is_empty() != batch.latest.is_some() {
                continue;
            }
            if c.root.is_empty() {
                if let Some(n) = raw["rcount"].as_u64() {
                    page.expected.entry(c.id.clone()).or_insert(n as usize);
                }
                for child in raw["replies"].as_array().into_iter().flatten() {
                    if let Some(sub) = comment(child, &page.aid, &page.owner, &c.id) {
                        save(sub);
                    }
                }
            }
            count += 1;
            save(c);
        }
    }
    count
}

#[test]
fn response_requires_valid_video_and_thread() {
    let value = serde_json::json!({"oid":23,"type":1,"mid":99,"rpid_str":"11111111111111111","root":20,"parent":22,
        "content":{"message":"好[赞] #旅行#","emote":{"[赞]":{"url":"image"}}},"ctime":86400});
    assert!(comment(&value, "24", "", "20").is_none());
    assert!(comment(&value, "23", "", "21").is_none());
    let c = comment(&value, "23", "99", "20").unwrap();
    assert_eq!(c.parent, "22");
    assert_eq!(c.time, "1970-01-02 08:00:00");
    assert_eq!(c.id, "11111111111111111");
    assert_eq!(c.media.tags, ["UP主", "#旅行#"]);
    assert_eq!(c.media.emotes.len(), 1);
}
