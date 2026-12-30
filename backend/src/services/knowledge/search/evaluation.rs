//! Offline fixture. No public-source text is embedded in the executable or tests.
use super::*;
use crate::{
    knowledge::{Policy, assemble, catalog, decode},
    materials::directory,
};
use anyhow::{Context, ensure};
use std::{env, fs, path::PathBuf, time::Instant};

// File, starting line (or dialogue node), independently phrased question.
const CASES: [(&str, usize, &str); 50] = [
    ("安柏", 5, "没落之后谁还守着侦察骑士的职责"),
    ("安柏", 12, "安柏小时候闯过什么祸"),
    ("安柏", 22, "安柏爷爷以前从哪里来做什么工作"),
    ("安柏", 45, "安柏刚入骑士团顺利吗"),
    ("丽莎", 5, "哪位魔女在教令院进修两年后回到蒙德"),
    ("丽莎", 12, "图书管理员有哪些日常任务"),
    ("丽莎", 56, "丽莎用什么设备加热"),
    ("丽莎", 64, "丽莎和神之眼的故事"),
    ("冒险家", 7, "探险者在遗迹里摘下花放在哪儿"),
    ("冒险家", 15, "追寻珍禽时被什么绊倒"),
    ("冒险家", 24, "钟表匠制作的怀表后来放在哪里"),
    ("冒险家", 33, "退出冒险生活以后金杯换来了什么"),
    ("冒险家", 42, "冒险家的头带是什么颜色的"),
    ("与神性同行", 5, "如果神明不存在生活会如何"),
    ("与神性同行", 8, "蒙德人为什么有余粮酿酒"),
    ("与神性同行", 8, "风神怎样改变了冰雪覆盖的气候"),
    ("丛林树蛙", 3, "什么蛙会分泌有药用价值的黏液"),
    ("丛林树蛙", 3, "能在森林滑翔的两栖小动物"),
    ("以理服人", 3, "由于人们反对而被迫停产的武器"),
    ("以理服人", 3, "以理服人为什么不再制造"),
    ("风之翼", 7, "侦察骑士队伍多久没有新成员"),
    ("风之翼", 113, "获得璃月认可的翅膀"),
    ("风之翼", 245, "须弥嘉许的风之翼"),
    ("风之翼", 373, "第一位顾客为什么在宇宙流浪"),
    ("风之翼", 489, "为何下雪就看不到星星"),
    ("354", 3540402, "安柏怎么介绍自己的职务"),
    ("354", 3540408, "谁把派蒙叫作吉祥物"),
    ("354", 3540410, "旅伴认识多久了"),
    ("354", 3540412, "应急食品是谁说的"),
    ("354", 3540413, "为什么还不如吉祥物"),
    ("354", 3540415, "蒙德周边出现什么怪物要尽快进城"),
    ("354", 3540425, "骑士团指导手册的规范用语"),
    ("354", 3540222, "谁愿意进城帮忙张贴寻人启事"),
    ("356", 3560101, "自由之都是哪座牧歌之城"),
    ("356", 3560103, "终于不用睡在野外了"),
    ("356", 3560105, "全城为什么都在发愁"),
    ("356", 3560108, "西风骑士团代理团长是谁"),
    ("356", 3560113, "清理丘丘人营地的报酬"),
    ("356", 3560116, "安柏答应请吃的蒙德菜是什么"),
    ("356", 3560402, "安柏揭晓的礼物风之翼"),
    ("356", 3560403, "侦察骑士如何在空中移动"),
    ("356", 3560406, "蒙德的灵魂是什么"),
    ("356", 3560203, "哪家店反而生意变好了"),
    ("7037", 70370314, "决战会变成单方面动手吗"),
    ("7037", 70370902, "我怎么会到天空岛"),
    ("7037", 70370936, "极端性预防的方案是不是最优解"),
    ("7037", 70370970, "新世界的威胁会何时来临"),
    ("7037", 70371111, "花时间弥补争取原谅"),
    ("7037", 70371145, "天理睡着的时候钻空子"),
    ("7037", 70371181, "记忆中的坎瑞亚有哪些差别"),
];

#[test]
#[ignore = "需安装 BGE 及准备本机公开来源快照 GI_EBOOK_SAMPLE 和 GI_SAMPLES"]
fn semantic_public() -> Result<()> {
    let books = PathBuf::from(env::var_os("GI_EBOOK_SAMPLE").context("GI_EBOOK_SAMPLE")?);
    let quests = PathBuf::from(env::var_os("GI_SAMPLES").context("GI_SAMPLES")?);
    let entries = directory(serde_json::from_slice(&fs::read(books.join("tree.json"))?)?)?;
    let mut docs = vec![];
    for (file, title) in [
        ("characters", "安柏"),
        ("lisa", "丽莎"),
        ("artifacts", "冒险家"),
        ("books", "与神性同行"),
        ("misc", "风之翼"),
        ("creatures", "丛林树蛙"),
        ("weapons", "以理服人"),
    ] {
        let raw = fs::read_to_string(books.join(format!("{file}.md")))?;
        let e = entries
            .iter()
            .find(|e| e.name == title && e.bytes == raw.len())
            .with_context(|| format!("样本版本不符 {title}"))?;
        docs.push(e.parse(&raw)?);
    }
    let read = |name: &str| decode(&fs::read(quests.join(format!("_{name}.json.gz")))?);
    let raw = read("catalog")?;
    for q in catalog(raw.clone())?
        .iter()
        .filter(|q| matches!(q.id, 354 | 356 | 7037))
    {
        let part = raw["parts"][q.id.to_string()].as_u64().context("part")?;
        docs.push(assemble(
            q,
            &read(&format!("quest_{}", q.id))?,
            &read(&format!("text_{part}-CHS"))?,
        )?);
    }
    let mut db = Store::open(":memory:")?;
    db.stage_docs("guest", &docs)?;
    for d in &docs {
        db.review(
            "guest",
            &d.key(),
            1,
            &Policy {
                active: true,
                remote: true,
                ..Default::default()
            },
        )?;
    }
    let corpus = db.corpus("guest", "", "", 3001)?;
    eprintln!("{} documents, {} passages", docs.len(), corpus.len());
    let mut cache = semantic::Cache::default();
    let mut scores = [[0usize; 2]; 4];
    let mut picks = [[0usize; 3]; 4];
    let mut timings = [vec![], vec![], vec![], vec![]];
    for (name, id, text) in CASES {
        let matches = |h: &Hit| match h.quest {
            Some(q) => q.to_string() == name && h.line.id == id as u64,
            None => h.title == name && h.line.source_line == Some(id),
        };
        ensure!(corpus.iter().any(matches), "缺少目标 {name} {id}");
        for (i, mode) in [Mode::Exact, Mode::Hybrid, Mode::Semantic, Mode::Fusion]
            .into_iter()
            .enumerate()
        {
            let start = Instant::now();
            let results = if matches!(mode, Mode::Semantic | Mode::Fusion) {
                let hits =
                    cache.query(&db, "guest", "", "", text, &semantic::Progress::default())?;
                if mode == Mode::Fusion {
                    fusion(&db, "guest", "", "", text, hits)?
                } else {
                    hits
                }
            } else {
                Search::default()
                    .query(&db, "guest", "", "", mode, text)
                    .poll()
                    .unwrap()?
            };
            timings[i].push(start.elapsed());
            let pos = results
                .iter()
                .filter(|m| !m.repeated)
                .position(|m| matches(&m.hit));
            scores[i][0] += usize::from(pos == Some(0));
            scores[i][1] += usize::from(pos.is_some_and(|n| n < 5));
            let choices =
                crate::services::knowledge::qa::candidates(&db, "guest", "", text, None, results)?;
            let chosen: Vec<_> = choices.iter().filter(|c| c.recommended).collect();
            ensure!(chosen.len() <= 3, "选材超出限制");
            picks[i][0] += usize::from(chosen.iter().any(|c| matches(&c.hit)));
            picks[i][1] += chosen.len();
            picks[i][2] += usize::from(chosen.is_empty());
            if i == 2 && pos.is_none_or(|n| n >= 5) {
                eprintln!("semantic miss: {name} {id} {pos:?}");
            }
        }
    }
    for (i, t) in timings.iter_mut().enumerate() {
        eprintln!(
            "mode {i} selection [hits, total excerpts, abstentions] {:?}",
            picks[i]
        );
        let first = t.remove(0);
        t.sort();
        eprintln!(
            "mode {i} top1/top5 {:?} first {first:?} median {:?} p95 {:?}",
            scores[i], t[24], t[46]
        );
    }
    assert!(scores[2][0] >= 30 && scores[2][1] >= 40);
    let mut unrelated = [0; 3];
    for text in [
        "怎样清理洗衣机的滤网",
        "咖啡机的磨豆粗细怎么调",
        "地铁月票如何办理",
        "南极企鹅冬天怎么生活",
        "烤箱预热需要多久",
        "上海到北京的高铁票多少钱",
        "怎样把手机照片传到电脑",
        "太阳系行星公转周期",
        "篮球比赛三分线有多远",
        "哪里有自行车维修店",
    ] {
        let semantic = cache.query(&db, "guest", "", "", text, &semantic::Progress::default())?;
        let lexical = hybrid(
            &db,
            "guest",
            "",
            "",
            text,
            db.lookup("guest", "", text, "", false)?,
        )?;
        let fused = fusion(&db, "guest", "", "", text, semantic.clone())?;
        for (i, hits) in [lexical, semantic, fused].into_iter().enumerate() {
            let choices =
                crate::services::knowledge::qa::candidates(&db, "guest", "", text, None, hits)?;
            if let Some(first) = choices.iter().find(|c| c.recommended) {
                unrelated[i] += 1;
                eprintln!("off-topic {i} {text}: {}", first.reason);
            }
        }
    }
    eprintln!("off-topic questions with picks [hybrid, semantic, fusion] {unrelated:?}");
    assert!(picks[1][0] >= 35 && picks[3][0] >= 40);
    assert_eq!(unrelated, [0; 3]);
    Ok(())
}
