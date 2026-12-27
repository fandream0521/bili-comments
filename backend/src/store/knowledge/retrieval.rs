use super::*;
impl Store {
    pub fn lookup(
        &self,
        user: &str,
        bv: &str,
        text: &str,
        scope: &str,
        for_ai: bool,
    ) -> Result<Vec<Hit>> {
        ensure!(
            text.chars().count() <= 256 && text.split_whitespace().count() <= 12,
            "最多输入 12 组关键词、256 字"
        );
        let words: Vec<_> = text
            .split_whitespace()
            .take(12)
            .map(|s| {
                if s.chars().count() == 1 {
                    indexed(s).trim().to_string()
                } else {
                    terms(s)
                }
            })
            .filter(|t| !t.is_empty())
            .map(|s| format!("\"{s}\""))
            .collect();
        if words.is_empty() {
            return Ok(vec![]);
        }
        self.hits(user, bv, scope, for_ai, Some(&words.join(" AND ")), None)
    }
    pub fn suggest(&self, user: &str, rows: &[Row], scope: &str) -> Result<Vec<Hit>> {
        let Some(row) = rows.last() else {
            return Ok(Vec::new());
        };
        let mut words = Vec::new();
        for r in rows.iter().rev().take(4) {
            let text = crate::ai::content(&r.item.body)
                .chars()
                .take(120)
                .collect::<String>();
            for w in terms(&text).split_whitespace().take(12) {
                if !matches!(
                    w,
                    "什么"
                        | "怎么"
                        | "一个"
                        | "这个"
                        | "那个"
                        | "还是"
                        | "不是"
                        | "就是"
                        | "是什"
                        | "为什么"
                        | "可以"
                        | "的是"
                        | "谁说"
                        | "说的"
                        | "是怎"
                        | "哪里"
                        | "到底"
                        | "知道"
                        | "没有"
                ) && !words.iter().any(|s| s == w)
                {
                    words.push(w.to_owned());
                }
            }
        }
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let fts = words
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        let hits = self.hits(user, &row.bv, scope, false, Some(&fts), None)?;
        let mut counts = std::collections::HashMap::new();
        Ok(hits
            .into_iter()
            .filter(|h| {
                let count = counts.entry((h.owner.clone(), h.key.clone())).or_insert(0);
                *count += 1;
                *count <= 2
            })
            .take(5)
            .collect())
    }
    pub fn resolve(
        &self,
        user: &str,
        bv: &str,
        h: &Hit,
        id: u64,
        for_ai: bool,
    ) -> Result<Option<Hit>> {
        Ok(self.hits(user, bv, "", for_ai, None, Some((h, id)))?.pop())
    }
    fn hits(
        &self,
        user: &str,
        bv: &str,
        scope: &str,
        for_ai: bool,
        fts: Option<&str>,
        node: Option<(&Hit, u64)>,
    ) -> Result<Vec<Hit>> {
        ensure!(!user.is_empty(), "未选择账号");
        let base = "SELECT c.owner,c.doc,c.rev,c.title,c.chapter,c.quest,c.line,o.origin FROM kb_chunks c JOIN kb_docs d ON d.owner=c.owner AND d.doc=c.doc AND d.live=c.rev LEFT JOIN kb_origins o ON o.owner=c.owner AND o.doc=c.doc AND o.rev=c.rev";
        let filter = " WHERE (d.owner=?1 OR d.reader=?1) AND d.active AND (d.bv='' OR d.bv=?2) AND (d.expires=0 OR d.expires>unixepoch()) AND (?3='' OR c.chapter=?3) AND (?4=0 OR (d.remote AND d.publish))";
        let sql = if fts.is_some() {
            format!(
                "{base} JOIN kb_fts ON kb_fts.rowid=c.rowid {filter} AND kb_fts MATCH ?5 ORDER BY bm25(kb_fts,5,3,1),c.rowid LIMIT 80"
            )
        } else {
            format!("{base}{filter} AND c.owner=?5 AND c.doc=?6 AND c.rev=?7 AND c.node=?8")
        };
        let mut q = self.0.prepare_cached(&sql)?;
        let mut rows = if let Some((h, id)) = node {
            q.query(params![user, bv, scope, for_ai, h.owner, h.key, h.rev, id])?
        } else {
            q.query(params![user, bv, scope, for_ai, fts])?
        };
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(Hit {
                owner: r.get(0)?,
                key: r.get(1)?,
                rev: r.get(2)?,
                title: r.get(3)?,
                chapter: r.get(4)?,
                quest: r.get(5)?,
                line: serde_json::from_str(&r.get::<_, String>(6)?)?,
                origin: r
                    .get::<_, Option<String>>(7)?
                    .map(|s| serde_json::from_str(&s))
                    .transpose()?,
            });
        }
        Ok(out)
    }
}
