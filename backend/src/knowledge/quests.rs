use super::*;
#[derive(Clone, Debug, Deserialize)]
pub struct Quest {
    pub id: u64,
    pub title: String,
    pub category: String,
    pub chapter_title: Option<String>,
    pub lines: u64,
    pub(super) status: String,
    #[serde(skip)]
    pub(super) part: u64,
}
impl Quest {
    pub fn linked(&self) -> bool {
        self.status == "has_dialogue"
    }
    pub fn chapter(&self) -> String {
        format!(
            "{} · {}",
            self.category,
            self.chapter_title.as_deref().unwrap_or("独立任务")
        )
    }
    pub fn matches(&self, q: &str) -> bool {
        let label = format!("{} {} {}", self.id, self.chapter(), self.title);
        q.split_whitespace().all(|term| label.contains(term))
    }
}
pub fn catalog(data: Value) -> Result<Vec<Quest>> {
    let mut quests: Vec<Quest> = serde_json::from_value(data["quests"].clone())?;
    let mut keys = HashSet::new();
    for x in &mut quests {
        ensure!(keys.insert(x.id), "任务编号重复");
        x.part = data["parts"][x.id.to_string()]
            .as_u64()
            .context("目录缺少语言包编号")?;
    }
    ensure!(!quests.is_empty(), "任务目录为空");
    Ok(quests)
}
pub(crate) fn decode(b: &[u8]) -> Result<Value> {
    let mut raw = Vec::new();
    let data = if b.starts_with(&[31, 139]) {
        flate2::read::GzDecoder::new(b)
            .take(33554433)
            .read_to_end(&mut raw)?;
        ensure!(raw.len() <= 33554432, "数据包解压后超过 32 MB");
        &raw[..]
    } else {
        b
    };
    Ok(serde_json::from_slice(data)?)
}
pub struct Source(ureq::Agent);
impl Default for Source {
    fn default() -> Self {
        Self::new()
    }
}

impl Source {
    pub fn new() -> Self {
        Self(
            ureq::Agent::config_builder()
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(35)))
                .build()
                .new_agent(),
        )
    }
    fn get(&self, path: &str) -> Result<Value> {
        let mut res = self
            .0
            .get(format!("https://genshin.klusure.com/{path}.json.gz"))
            .call()
            .with_context(|| format!("读取 {path} 失败"))?;
        ensure!(res.status().is_success(), "站点未返回可用数据");
        let b = res.body_mut().with_config().limit(8388608).read_to_vec()?;
        decode(&b)
    }
    pub fn list(&self) -> Result<Vec<Quest>> {
        catalog(self.get("catalog")?)
    }
    pub fn fetch(
        &self,
        quests: Vec<Quest>,
        progress: impl Fn(usize) -> bool,
    ) -> Result<Vec<Document>> {
        ensure!(
            (1..=crate::materials::BATCH).contains(&quests.len()),
            "任务批次大小无效"
        );
        let mut docs = Vec::new();
        let mut parts = HashMap::new();
        for x in quests {
            ensure!(progress(docs.len()), "已取消");
            if let std::collections::hash_map::Entry::Vacant(e) = parts.entry(x.part) {
                e.insert(self.get(&format!("text/{}-CHS", x.part))?);
            }
            ensure!(progress(docs.len()), "已取消");
            let graph = self.get(&format!("quest/{}", x.id))?;
            docs.push(
                assemble(&x, &graph, &parts[&x.part])
                    .with_context(|| format!("《{}》解析失败", x.title))?,
            );
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(docs)
    }
}
fn clean(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.trim_start_matches('#').chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("{NICKNAME}", "旅行者")
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn edges(v: &Value) -> Result<Vec<u64>> {
    arr(v)
        .iter()
        .map(|id| id.as_u64().context("分支编号异常"))
        .collect()
}
pub fn assemble(x: &Quest, g: &Value, pack: &Value) -> Result<Document> {
    let text = pack[x.id.to_string()]["text"]
        .as_array()
        .context("缺少简中正文")?;
    let nodes = g["nodes"].as_array().context("缺少对白结构")?;
    ensure!(g["quest"]["id"].as_u64() == Some(x.id), "任务编号不一致");
    let mut ids = HashSet::new();
    let mut forks = HashSet::new();
    let mut scenes = HashMap::new();
    for s in arr(&g["scenes"]) {
        if let Some(id) = s["start_id"].as_u64() {
            scenes.insert(id, s["stage_title"].as_str().unwrap_or(""));
        }
    }
    for n in nodes {
        let id = n["id"].as_u64().context("缺少节点编号")?;
        ensure!(ids.insert(id), "节点编号重复");
        let next = edges(&n["next"])?;
        if next.len() > 1 {
            forks.extend(next);
        }
    }
    let mut lines = Vec::new();
    let mut slot = 0;
    let mut scene = "";
    for n in nodes {
        let row = text
            .get(slot)
            .and_then(Value::as_array)
            .context("中文槽位缺失")?;
        ensure!(row.len() == 4, "语言包结构异常");
        slot += 1;
        for edge in arr(&n["flow_next"]) {
            slot += edge["choices"].as_array().context("选项结构异常")?.len();
        }
        let id = n["id"].as_u64().unwrap();
        if let Some(name) = scenes.get(&id) {
            scene = name;
        }
        let next = edges(&n["next"])?;
        let prev = edges(&n["incoming"])?;
        ensure!(
            next.iter().chain(&prev).all(|e| ids.contains(e)),
            "分支指向缺失节点"
        );
        if n["structural"] == true || n["excluded"] == 1 || n["excluded"] == true {
            continue;
        }
        let body = clean(row[0].as_str().unwrap_or_default());
        if body.trim().is_empty() {
            continue;
        }
        let who = row[1]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if n["speaker_role"] == "TALK_ROLE_MATE_AVATAR" {
                    "旅行者的手足"
                } else {
                    n["speaker_zh"].as_str().unwrap_or("未标注")
                }
            });
        let option =
            n["answer_option"] == true || (forks.contains(&id) && n["speaker_zh"] == "旅行者");
        lines.push(Line {
            source_line: None,
            id,
            who: who.into(),
            prev,
            next,
            scene: scene.into(),
            body,
            option,
        });
    }
    slot += g["world_talks"]["rows"].as_object().map_or(0, |w| w.len()) + arr(&g["recaps"]).len();
    if g["description"].is_object() {
        slot += 1 + arr(&g["description"]["goals"]).len();
    }
    ensure!(slot == text.len(), "中文与节点数量不符，已停止导入");
    ensure!(!lines.is_empty(), "没有可用的对白节点");
    Ok(Document {
        origin: None,
        title: x.title.clone(),
        quest: Some(x.id),
        chapter: x.chapter(),
        tags: "原神".into(),
        lines,
        raw: String::new(),
    })
}
