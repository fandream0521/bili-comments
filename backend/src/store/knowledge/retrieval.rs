use super::*;

const FILTER: &str = " WHERE (d.owner=?1 OR d.reader=?1) AND d.active AND (d.bv='' OR d.bv=?2) AND (d.expires=0 OR d.expires>unixepoch()) AND (?3='' OR c.chapter=?3) AND (?4=0 OR (d.remote AND d.publish))";
const JOIN: &str =
    " FROM kb_chunks c JOIN kb_docs d ON d.owner=c.owner AND d.doc=c.doc AND d.live=c.rev";

enum Target<'a> {
    Exact(&'a str),
    Related(&'a str),
}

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
        self.hits(user, bv, scope, for_ai, Target::Exact(&words.join(" AND ")))
    }
    /// Reuse the same visibility predicate and weighted FTS order for every candidate list.
    pub(crate) fn related(
        &self,
        user: &str,
        bv: &str,
        scope: &str,
        phrases: &[String],
    ) -> Result<Vec<Hit>> {
        let words = phrases
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>();
        if words.is_empty() {
            return Ok(vec![]);
        }
        self.hits(user, bv, scope, false, Target::Related(&words.join(" OR ")))
    }

    /// The expansion dictionary is a personal search preference, never a shared source.
    pub(crate) fn glossary(&self, user: &str, bv: &str) -> Result<Option<Document>> {
        let data: Option<String> = self
            .0
            .query_row(
                "SELECT v.data FROM kb_docs d JOIN kb_versions v
             ON v.owner=d.owner AND v.doc=d.doc AND v.rev=d.live
             WHERE d.owner=?1 AND d.doc=?2 AND d.active AND (d.bv='' OR d.bv=?3)
             AND (d.expires=0 OR d.expires>unixepoch())",
                params![user, GLOSSARY_KEY, bv],
                |r| r.get(0),
            )
            .optional()?;
        Ok(data.map(|s| serde_json::from_str(&s)).transpose()?)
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
        let hits = self.related(user, &row.bv, scope, &words)?;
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
        Ok(self.node(user, bv, h, id, for_ai)?.map(|(hit, _)| hit))
    }

    /// A visible source may be local-only. Independent questions have no video scope.
    pub(crate) fn question_access(&self, user: &str, h: &Hit) -> Result<Option<bool>> {
        Ok(self
            .node(user, "", h, h.line.id, false)?
            .filter(|(current, _)| current == h)
            .map(|(_, remote)| remote))
    }

    fn node(
        &self,
        user: &str,
        bv: &str,
        h: &Hit,
        id: u64,
        for_ai: bool,
    ) -> Result<Option<(Hit, bool)>> {
        ensure!(!user.is_empty(), "未选择账号");
        let sql = format!(
            "SELECT {COLUMNS},d.remote{JOIN}{ORIGIN}{FILTER} AND c.owner=?5 AND c.doc=?6 AND c.rev=?7 AND c.node=?8"
        );
        let mut q = self.0.prepare_cached(&sql)?;
        let mut rows = q.query(params![user, bv, "", for_ai, h.owner, h.key, h.rev, id])?;
        rows.next()?
            .map(|row| Ok((hit(row)?, row.get(8)?)))
            .transpose()
    }

    pub(crate) fn corpus_size(&self, user: &str, bv: &str, scope: &str) -> Result<usize> {
        ensure!(!user.is_empty(), "未选择账号");
        let sql = format!("SELECT count(*){JOIN}{FILTER} AND c.doc<>?5");
        Ok(self
            .0
            .query_row(&sql, params![user, bv, scope, false, GLOSSARY_KEY], |r| {
                r.get(0)
            })?)
    }

    pub(crate) fn corpus_page(
        &self,
        user: &str,
        bv: &str,
        scope: &str,
        after: i64,
        limit: usize,
    ) -> Result<(i64, Vec<Hit>)> {
        ensure!(!user.is_empty(), "未选择账号");
        let sql = format!(
            "SELECT {COLUMNS},c.rowid{JOIN}{ORIGIN}{FILTER} AND c.doc<>?5 AND c.rowid>?6 ORDER BY c.rowid LIMIT ?7"
        );
        let mut q = self.0.prepare_cached(&sql)?;
        let mut rows = q.query(params![user, bv, scope, false, GLOSSARY_KEY, after, limit])?;
        let mut last = after;
        let mut hits = Vec::new();
        while let Some(r) = rows.next()? {
            last = r.get(8)?;
            hits.push(hit(r)?);
        }
        Ok((last, hits))
    }
    #[cfg(test)]
    pub(crate) fn corpus(
        &self,
        user: &str,
        bv: &str,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        Ok(self.corpus_page(user, bv, scope, 0, limit)?.1)
    }
    fn hits(
        &self,
        user: &str,
        bv: &str,
        scope: &str,
        for_ai: bool,
        target: Target<'_>,
    ) -> Result<Vec<Hit>> {
        ensure!(!user.is_empty(), "未选择账号");
        let sql = format!(
            "SELECT {COLUMNS}{JOIN}{ORIGIN} JOIN kb_fts ON kb_fts.rowid=c.rowid {FILTER} AND kb_fts MATCH ?5 AND c.doc<>?6 ORDER BY bm25(kb_fts,5,3,1),c.rowid LIMIT 80"
        );
        let mut q = self.0.prepare_cached(&sql)?;
        let mut rows = match target {
            Target::Exact(fts) => q.query(params![user, bv, scope, for_ai, fts, ""])?,
            Target::Related(fts) => q.query(params![user, bv, scope, for_ai, fts, GLOSSARY_KEY])?,
        };
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(hit(r)?);
        }
        Ok(out)
    }
}
const COLUMNS: &str = "c.owner,c.doc,c.rev,c.title,c.chapter,c.quest,c.line,o.origin";
const ORIGIN: &str = " LEFT JOIN kb_origins o ON o.owner=c.owner AND o.doc=c.doc AND o.rev=c.rev";
fn hit(r: &rusqlite::Row<'_>) -> Result<Hit> {
    Ok(Hit {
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
    })
}
