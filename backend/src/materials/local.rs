use super::*;
fn markdown(raw: &str, title: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut block = String::new();
    let mut start = 0;
    let mut section = String::new();
    let mut first = true;
    for (idx, raw_line) in raw.lines().chain([""]).enumerate() {
        let s = raw_line.trim();
        let depth = s.bytes().take_while(|&c| c == b'#').count();
        let heading = (1..=6).contains(&depth) && s[depth..].starts_with(' ');
        let skip =
            s.starts_with("![") || s.starts_with("<!--") || matches!(s, "---" | "***" | "___");
        if !s.is_empty() && !heading && !skip {
            if block.is_empty() {
                start = idx + 1;
            } else {
                block.push('\n');
            }
            block.push_str(s.trim_matches('*'));
            continue;
        }
        if !block.is_empty() {
            // Split within the paragraph only. Keep voice prompts and answers together.
            let chars: Vec<_> = block.chars().collect();
            let mut pos = 0;
            while pos < chars.len() {
                let end = (pos + 500).min(chars.len());
                let id = lines.len() as u64 + 1;
                let mut line = Line {
                    id,
                    who: if section.is_empty() {
                        "正文".into()
                    } else {
                        section.clone()
                    },
                    body: chars[pos..end].iter().collect(),
                    source_line: Some(start),
                    scene: format!("原文第 {start} 行"),
                    ..Default::default()
                };
                if !first && let Some(prev) = lines.last_mut() {
                    prev.next.push(id);
                    line.prev.push(prev.id);
                }
                first = false;
                lines.push(line);
                if end == chars.len() {
                    break;
                }
                start += chars[pos..end - 50].iter().filter(|&&c| c == '\n').count();
                pos = end - 50;
            }
            block.clear();
        }
        if heading {
            headings.retain(|(level, _)| *level < depth);
            let text = s[depth..].trim().trim_matches('*');
            if depth != 1 || text != title {
                headings.push((depth, text.into()));
            }
            section = headings
                .iter()
                .map(|(_, s)| s.as_str())
                .collect::<Vec<_>>()
                .join(" › ");
            first = true;
        }
    }
    lines
}
fn record(lines: &mut Vec<Line>, who: String, body: String) -> Result<()> {
    ensure!(lines.len() < 10000, "每份数据最多 10000 条记录");
    ensure!(
        body.chars().count() <= 4000,
        "{who} 超过 4000 字，请拆分后重试"
    );
    lines.push(Line {
        id: lines.len() as u64 + 1,
        who,
        body,
        ..Default::default()
    });
    Ok(())
}
fn csv_rows(raw: &str) -> Result<Vec<Line>> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(raw.as_bytes());
    let headers = reader.headers()?.clone();
    let mut seen = HashSet::new();
    ensure!(
        headers.len() >= 2
            && headers.len() <= 128
            && headers.iter().all(|s| !s.is_empty() && seen.insert(s)),
        "CSV 需要 2 至 128 个不重复的非空表头"
    );
    let mut lines = Vec::new();
    for r in reader.records() {
        let r = r.context("CSV 行与表头不匹配")?;
        let n = r.position().context("缺少行号")?.line() as usize;
        if r.iter().all(str::is_empty) {
            continue;
        }
        let body = headers
            .iter()
            .zip(&r)
            .map(|(key, v)| format!("{key} = {v}"))
            .collect::<Vec<_>>()
            .join("  ·  ");
        record(&mut lines, format!("CSV 第 {n} 行"), body)?;
    }
    Ok(lines)
}
fn json_rows(raw: &str) -> Result<Vec<Line>> {
    let v: Value = serde_json::from_str(raw).context("JSON 格式错误")?;
    let rows = if let Value::Array(a) = &v {
        a.as_slice()
    } else {
        std::slice::from_ref(&v)
    };
    let mut lines = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let obj = r
            .as_object()
            .filter(|v| !v.is_empty())
            .context("JSON 需要非空对象或对象数组")?;
        let body = obj
            .iter()
            .map(|(k, v)| {
                format!(
                    "{k} = {}",
                    v.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| v.to_string())
                )
            })
            .collect::<Vec<_>>()
            .join("  ·  ");
        record(&mut lines, format!("JSON 记录 {}", i + 1), body)?;
    }
    Ok(lines)
}
pub fn local(kind: u8, title: &str, tags: &str, raw: &str) -> Result<Document> {
    let raw = raw.trim_start_matches('\u{feff}');
    ensure!(raw.len() <= LIMIT, "文件上限 1 MiB");
    let title = title.trim();
    ensure!(
        !title.is_empty() && title.chars().count() <= 160 && tags.chars().count() <= 512,
        "请填写标题，标题最多 160 字，关键词最多 512 字"
    );
    ensure!(
        raw.lines().filter(|s| !s.trim().is_empty()).count() <= 30000,
        "文件超出 30000 行，请分开导入"
    );
    if kind == 1 {
        ensure!(
            !raw.lines()
                .any(|l| l.trim_start().starts_with('#') && l.len() > 1024),
            "Markdown 标题过长，请检查格式"
        );
    }
    let (origin, chapter, lines) = match kind {
        0 => return Ok(Document::note(title, tags, raw)),
        1 => (Origin::Markdown, "本地 · Markdown", markdown(raw, title)),
        2 => (Origin::Csv, "本地 · CSV 表格", csv_rows(raw)?),
        3 => (Origin::Json, "本地 · JSON 数据", json_rows(raw)?),
        _ => anyhow::bail!("未知资料类型"),
    };
    ensure!(!lines.is_empty(), "没有可导入的正文或数据记录");
    ensure!(lines.len() <= 10000, "每份资料最多 10000 段");
    Ok(Document {
        title: title.into(),
        chapter: chapter.into(),
        tags: tags.trim().into(),
        quest: None,
        lines,
        raw: raw.into(),
        origin: Some(origin),
    })
}

#[derive(Default)]
pub struct LocalInput {
    pub format: u8,
    pub title: String,
    pub raw: String,
    pub tags: String,
}
impl LocalInput {
    pub fn read(path: &std::path::Path) -> Result<Self> {
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= LIMIT as u64,
            "单文件限 1 MB"
        );
        let mut raw = String::new();
        file.take(LIMIT as u64 + 1)
            .read_to_string(&mut raw)
            .context("需要 UTF-8 编码")?;
        ensure!(raw.len() <= LIMIT, "单文件限 1 MB");
        let format = match path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "csv" => 2,
            "json" => 3,
            "md" | "markdown" => 1,
            _ => 0,
        };
        Ok(Self {
            format,
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            raw: raw.trim_start_matches('\u{feff}').to_string(),
            tags: String::new(),
        })
    }
    pub fn parse(&self) -> Result<Document> {
        local(self.format, &self.title, &self.tags, &self.raw)
    }
}
