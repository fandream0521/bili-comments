use super::*;
use crate::knowledge::{Document, Policy};

fn activate(db: &mut Store, owner: &str, docs: &[Document], policy: &Policy) -> Result<()> {
    db.stage_docs(owner, docs)?;
    for doc in docs {
        db.review(owner, &doc.key(), 1, policy)?;
    }
    Ok(())
}
fn active() -> Policy {
    Policy {
        active: true,
        ..Default::default()
    }
}
fn find(db: &Store, owner: &str, bv: &str, text: &str, scope: &str) -> Result<Vec<Match>> {
    Search::default()
        .query(db, owner, bv, scope, Mode::Hybrid, text)
        .poll()
        .unwrap()
}

#[test]
fn permissions_and_live_glossary() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let bv = "BV1pjmDznE1N";
    let policy = Policy {
        reader: "22".into(),
        bv: bv.into(),
        ..active()
    };
    let note = Document::note("试验", "", "安柏赠送了礼物。");
    activate(
        &mut db,
        "11",
        &[
            note.clone(),
            Document::note("检索词表", "", "侦察骑士=安柏"),
        ],
        &policy,
    )?;
    let hits = find(&db, "11", bv, "侦察骑士", "")?;
    assert_eq!(hits.len(), 1);
    assert!(hits[0].reason.contains("词表关联 安柏"));
    assert_eq!(hits[0].hit.key, note.key());
    assert!(db.resolve("11", bv, &hits[0].hit, 1, true)?.is_none());
    assert!(find(&db, "11", "", "侦察骑士", "")?.is_empty());
    assert!(find(&db, "11", bv, "安柏", "其他")?.is_empty());
    assert!(find(&db, "33", bv, "安柏", "")?.is_empty());
    assert!(find(&db, "22", bv, "侦察骑士", "")?.is_empty());
    assert_eq!(find(&db, "22", bv, "安柏", "")?.len(), 1);
    db.stage_docs(
        "11",
        &[
            Document::note("检索词表", "", "向导=安柏"),
            Document::note("试验", "", "待审资料，翠色宝石"),
        ],
    )?;
    assert_eq!(find(&db, "11", bv, "侦察骑士", "")?[0].hit.rev, 1);
    assert!(find(&db, "11", bv, "向导", "")?.is_empty());
    assert!(find(&db, "11", bv, "待审资料", "")?.is_empty());
    assert!(find(&db, "11", bv, "翠色宝石", "")?.is_empty());
    assert!(
        find(&db, "11", bv, "安柏", "")?
            .iter()
            .all(|m| m.hit.rev == 1 && !m.hit.line.body.contains("翠色宝石"))
    );
    db.review(
        "11",
        GLOSSARY_KEY,
        2,
        &Policy {
            expires: 1,
            ..active()
        },
    )?;
    assert!(find(&db, "11", bv, "向导", "")?.is_empty());
    db.review("11", GLOSSARY_KEY, 2, &active())?;
    assert_eq!(find(&db, "11", bv, "向导", "")?.len(), 1);
    db.disable_doc("11", &note.key())?;
    assert!(find(&db, "11", bv, "向导", "")?.is_empty());
    Ok(())
}

#[test]
fn ranking_and_distinct_sources() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    activate(
        &mut db,
        "guest",
        &[
            Document::note(
                "笔记",
                "",
                "安柏赠送了风之翼。\n安柏赠送了风之翼！\n安柏没有赠送风之翼。",
            ),
            Document::note("副本", "", "安柏赠送了风之翼。"),
            Document::note("无关段落", "安柏", "其他内容"),
            Document::note("风之翼", "", "等级 20\n等级 21"),
        ],
        &active(),
    )?;
    let hits = find(&db, "guest", "", "安柏 风之翼", "")?;
    assert_eq!(hits.len(), 7);
    assert_eq!(hits.iter().filter(|h| h.repeated).count(), 2);
    assert!(hits[0].reason.contains("关键词齐全"));
    assert!(hits[0].reason.contains("风之翼"));
    assert!(hits[0].hit.line.body.contains("风之翼"));
    assert!(
        hits.iter()
            .any(|h| !h.repeated && h.hit.line.body.contains("没有"))
    );
    for h in hits {
        assert_eq!(
            db.resolve("guest", "", &h.hit, h.hit.line.id, false)?,
            Some(h.hit)
        );
    }
    let exact = Search::default()
        .query(&db, "guest", "", "", Mode::Exact, "安柏 风之翼")
        .poll()
        .unwrap()?;
    assert_eq!(exact.len(), 4);
    assert!(exact.iter().all(|h| !h.repeated));
    Ok(())
}

#[test]
fn limits_and_fts_syntax() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    activate(
        &mut db,
        "guest",
        &[Document::note("测试", "", "琴与水\nHP 39\n安柏")],
        &active(),
    )?;
    for q in ["琴", "琴？", "hp", "39", "\"安柏\" OR *", "!!!", ""] {
        let hits = find(&db, "guest", "", q, "")?;
        assert_eq!(hits.len(), usize::from(!matches!(q, "!!!" | "")), "{q}");
    }
    assert!(find(&db, "guest", "", &"字".repeat(257), "").is_err());
    assert!(find(&db, "guest", "", &"词 ".repeat(13), "").is_err());
    assert_eq!(
        expand("ANNA", "ann=测试\nanna=别名\nanna=OR*\nanna=姓名=姓"),
        vec!["别名"]
    );
    assert_eq!(tokens(&"很多高频词".repeat(42)).len(), 5);
    Ok(())
}

// Controlled local retrieval fixture. Each group has an exact query, two questions,
// an alias-only query and a multi-keyword query. No web pages or model calls.
#[test]
fn fifty_synthetic_queries() -> Result<()> {
    let cases = [
        (
            "安柏赠送了风之翼。",
            "侦察骑士=安柏",
            [
                "风之翼",
                "安柏送了什么",
                "谁给了我风之翼",
                "侦察骑士",
                "安柏 风之翼",
            ],
        ),
        (
            "蓝湖旁的旅店提供住宿。",
            "客栈=旅店",
            ["蓝湖", "蓝湖边上住哪", "哪里能住宿", "客栈", "旅店 住宿"],
        ),
        (
            "红石峡谷可以采集矿石。",
            "铁矿=矿石",
            [
                "红石峡谷",
                "哪里可以采矿石",
                "红石峡谷有什么",
                "铁矿",
                "红石 矿石",
            ],
        ),
        (
            "清晨码头有货船出发。",
            "港口=码头",
            ["货船", "货船几点出发", "码头何时开船", "港口", "清晨 出发"],
        ),
        (
            "维修工具存放在仓库。",
            "修理=维修",
            [
                "维修",
                "维修用的东西在哪",
                "仓库里放了什么",
                "修理",
                "维修 仓库",
            ],
        ),
        (
            "北门守卫负责检查通行证。",
            "门卫=守卫",
            ["北门", "北门由谁看守", "谁查通行证", "门卫", "守卫 通行证"],
        ),
        (
            "药师用银叶配制药剂。",
            "草药=银叶",
            [
                "银叶",
                "药师需要什么材料",
                "配制药剂用什么",
                "草药",
                "银叶 药剂",
            ],
        ),
        (
            "雨天关闭山顶观景台。",
            "下雨=雨天",
            [
                "观景台",
                "观景台何时关闭",
                "雨天哪些地方不开",
                "下雨",
                "雨天 山顶",
            ],
        ),
        (
            "灯塔每晚八点点亮。",
            "夜间=每晚",
            [
                "灯塔",
                "谁在八点点亮",
                "灯塔什么时候开灯",
                "夜间",
                "灯塔 八点",
            ],
        ),
        (
            "练习长弓满级暴击率为 40。",
            "训练弓=练习长弓",
            [
                "长弓",
                "长弓升到满级后怎么样",
                "哪把武器有暴击率",
                "训练弓",
                "长弓 40",
            ],
        ),
    ];
    let mut db = Store::open(":memory:")?;
    let mut docs = cases
        .iter()
        .enumerate()
        .map(|(i, (body, ..))| Document::note(&format!("样本{i}"), "", body))
        .collect::<Vec<_>>();
    docs.push(Document::note(
        "检索词表",
        "",
        &cases
            .iter()
            .map(|(_, alias, _)| *alias)
            .collect::<Vec<_>>()
            .join("\n"),
    ));
    activate(&mut db, "guest", &docs, &active())?;
    let start = std::time::Instant::now();
    let (mut exact, mut mixed, mut top3) = (0, 0, 0);
    for (i, (_, _, queries)) in cases.iter().enumerate() {
        for query in queries {
            let hits = find(&db, "guest", "", query, "")?;
            let plain = db.lookup("guest", "", query, "", false)?;
            let target = docs[i].key();
            exact += usize::from(plain.first().is_some_and(|h| h.key == target));
            mixed += usize::from(hits.first().is_some_and(|h| h.hit.key == target));
            top3 += usize::from(hits.iter().take(3).any(|h| h.hit.key == target));
        }
    }
    eprintln!(
        "50 synthetic queries: exact top1 {exact}, hybrid top1 {mixed}, top3 {top3}, {:?}",
        start.elapsed()
    );
    assert!(mixed > exact && top3 >= 48);
    Ok(())
}

#[test]
fn read_only_worker_queries_disk_and_respects_result_limit() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "bili-search-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    {
        let mut db = Store::open(&path)?;
        let raw = (1..=200)
            .map(|i| format!("星空笔记第{i}段"))
            .collect::<Vec<_>>()
            .join("\n");
        activate(
            &mut db,
            "guest",
            &[
                Document::note("天文", "", "夜晚"),
                Document::note("星光", "", &raw),
            ],
            &active(),
        )?;
        let mut worker = Search::default();
        let _old = worker.query(&db, "guest", "", "", Mode::Hybrid, "夜晚");
        let task = worker.query(&db, "guest", "", "", Mode::Hybrid, "星空");
        let start = std::time::Instant::now();
        let hits = loop {
            if let Some(result) = task.poll() {
                break result?;
            }
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(hits.len(), 80);
        assert!(hits.iter().all(|m| m.hit.title == "星光"));
    }
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn fusion_keeps_unique_sources_and_reasons() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    activate(
        &mut db,
        "guest",
        &[Document::note(
            "蒙德",
            "",
            "安柏赠送了风之翼。\n城门口有一座桥。",
        )],
        &active(),
    )?;
    let body = db.corpus("guest", "", "", 10)?;
    let semantic = body
        .into_iter()
        .map(|hit| Match {
            hit,
            relevance: Relevance {
                similarity: Some(0.7),
                ..Default::default()
            },
            reason: "语义相似度 0.7".into(),
            repeated: false,
        })
        .collect();
    let combined = fusion(&db, "guest", "", "", "风之翼", semantic)?;
    assert_eq!(combined.len(), 2);
    assert!(combined[0].reason.contains("关键词齐全") && combined[0].reason.contains("语义相似度"));
    assert_eq!(combined[0].relevance.similarity, Some(0.7));
    assert_eq!(combined[0].relevance.body_terms, 2);
    assert_eq!(combined[1].hit.line.id, 2);
    Ok(())
}
