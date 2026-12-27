use super::*;
use anyhow::Context;
use rusqlite::OptionalExtension;

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    pub name: String,
    pub focus: String,
    pub tone: String,
    pub rules: String,
    pub example: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub id: i64, // Positive IDs are owned by one account. Presets use stable nonpositive IDs.
    pub rev: i64,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub id: i64,
    pub rev: i64,
    pub name: String,
}

impl Role {
    pub fn stamp(&self) -> Stamp {
        Stamp {
            id: self.id,
            rev: self.rev,
            name: self.style.name.clone(),
        }
    }
    pub fn presets() -> Vec<Self> {
        [
            (
                0,
                "标准回复",
                "直接回应对方的问题，必要时解释依据。",
                "自然、客观、友好。",
                "简短清楚，避免无关展开。",
                "根据这段对话，礼物是安柏送的风之翼。",
            ),
            (
                -1,
                "剧情考据员",
                "梳理事件先后、说话人和原文出处，区分已知情节与玩家推测。",
                "严谨平和，像在和读者一起核对原文。",
                "先点出依据，再给结论。最多三句话，不透露无关剧情。",
                "看这段任务对白，安柏把风之翼当作礼物送给了旅行者。",
            ),
            (
                -2,
                "轻松同好",
                "从玩家的疑问切入，抓一个最有趣的细节，接住对方的话题。",
                "像游戏里的朋友聊天，亲切、有点俏皮。",
                "一两句口语，可以用语气词，别堆表情或嘲讽对方。",
                "是风之翼呀！就是安柏送的那份礼物～",
            ),
            (
                -3,
                "简洁答疑",
                "优先给出最关键的答案，省略背景铺垫。",
                "直接、礼貌、克制。",
                "尽量用一句话，不用寒暄、感叹号和表情。",
                "安柏送的是风之翼。",
            ),
        ]
        .into_iter()
        .map(|(id, name, focus, tone, rules, example)| Self {
            id,
            rev: 1,
            style: Style {
                name: name.into(),
                focus: focus.into(),
                tone: tone.into(),
                rules: rules.into(),
                example: example.into(),
            },
        })
        .collect()
    }
}

impl Style {
    fn normalized(&self) -> Result<Self> {
        let field = |s: &str, label: &str, max: usize| -> Result<String> {
            let s = s.trim();
            ensure!(s.chars().count() <= max, "{label}最多 {max} 字");
            Ok(s.into())
        };
        let name = field(&self.name, "角色名", 16)?;
        ensure!(
            !name.is_empty() && !name.chars().any(char::is_control),
            "请填写单行角色名"
        );
        ensure!(
            !Role::presets().iter().any(|r| r.style.name == name),
            "请换一个与内置角色不同的名称"
        );
        let focus = field(&self.focus, "身份与侧重点", 500)?;
        let tone = field(&self.tone, "语气", 200)?;
        let rules = field(&self.rules, "用语偏好", 500)?;
        let example = field(&self.example, "示例", 800)?;
        ensure!(
            !focus.is_empty() || !tone.is_empty() || !rules.is_empty() || !example.is_empty(),
            "请至少填写一项角色设定"
        );
        Ok(Self {
            name,
            focus,
            tone,
            rules,
            example,
        })
    }
}

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS reply_roles(
        id INTEGER PRIMARY KEY AUTOINCREMENT, owner TEXT NOT NULL, name TEXT NOT NULL,
        rev INTEGER NOT NULL, style TEXT NOT NULL, UNIQUE(owner,name));
        CREATE TABLE IF NOT EXISTS reply_role_settings(owner TEXT PRIMARY KEY, active INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS reply_draft_roles(owner TEXT,bv TEXT,id TEXT,stamp TEXT NOT NULL,PRIMARY KEY(owner,bv,id));
        CREATE TRIGGER IF NOT EXISTS clear_draft_role AFTER DELETE ON reply_drafts BEGIN
            DELETE FROM reply_draft_roles WHERE owner=OLD.owner AND bv=OLD.bv AND id=OLD.id;
        END;
        CREATE TRIGGER IF NOT EXISTS reset_draft_role AFTER INSERT ON reply_drafts BEGIN
            DELETE FROM reply_draft_roles WHERE owner=NEW.owner AND bv=NEW.bv AND id=NEW.id;
        END;")?;
    Ok(())
}

impl Store {
    pub fn roles(&self, owner: &str) -> Result<(Vec<Role>, i64)> {
        let mut roles = Role::presets();
        let mut stmt = self
            .0
            .prepare("SELECT id,rev,style FROM reply_roles WHERE owner=? ORDER BY id")?;
        let mut rows = stmt.query([owner])?;
        while let Some(row) = rows.next()? {
            roles.push(Role {
                id: row.get(0)?,
                rev: row.get(1)?,
                style: serde_json::from_str(&row.get::<_, String>(2)?)?,
            });
        }
        let active = self
            .0
            .query_row(
                "SELECT active FROM reply_role_settings WHERE owner=?",
                [owner],
                |r| r.get(0),
            )
            .optional()?
            .filter(|id| roles.iter().any(|r| r.id == *id))
            .unwrap_or(0);
        Ok((roles, active))
    }

    pub fn select_role(&self, owner: &str, role: &Role) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        ensure!(
            self.roles(owner)?.0.contains(role),
            "角色已变更，请重新打开角色列表"
        );
        set_active(&tx, owner, role.id)?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_and_use_role(
        &self,
        owner: &str,
        edit: Option<(i64, i64)>,
        style: &Style,
    ) -> Result<i64> {
        let style = style.normalized()?;
        let raw = serde_json::to_string(&style)?;
        let tx = self.0.unchecked_transaction()?;
        ensure!(
            !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM reply_roles WHERE owner=? AND name=? AND id<>?)",
                params![owner, style.name, edit.map_or(0, |x| x.0)],
                |r| r.get::<_, bool>(0)
            )?,
            "该角色名已使用，请换一个名称"
        );
        let id = if let Some((id, rev)) = edit {
            ensure!(tx.execute("UPDATE reply_roles SET name=?,style=?,rev=rev+1 WHERE owner=? AND id=? AND rev=?",
                params![style.name,raw,owner,id,rev])?==1,"该角色已变更或不可编辑");
            id
        } else {
            tx.execute(
                "INSERT INTO reply_roles(owner,name,rev,style) VALUES(?,?,1,?)",
                params![owner, style.name, raw],
            )?;
            tx.last_insert_rowid()
        };
        set_active(&tx, owner, id)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn delete_role(&self, owner: &str, role: &Role) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        ensure!(
            tx.execute(
                "DELETE FROM reply_roles WHERE owner=? AND id=? AND rev=?",
                params![owner, role.id, role.rev]
            )? == 1,
            "该角色已变更或不可删除"
        );
        tx.execute(
            "DELETE FROM reply_role_settings WHERE owner=? AND active=?",
            params![owner, role.id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn draft_role(&self, owner: &str, bv: &str, id: &str) -> Result<Option<Stamp>> {
        self.0
            .query_row(
                "SELECT stamp FROM reply_draft_roles WHERE owner=? AND bv=? AND id=?",
                params![owner, bv, id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|raw| serde_json::from_str(&raw))
            .transpose()
            .context("无法读取草稿角色")
    }
}

fn set_active(db: &Connection, owner: &str, id: i64) -> Result<()> {
    ensure!(!owner.is_empty(), "账号未确定");
    db.execute(
        "INSERT OR REPLACE INTO reply_role_settings(owner,active) VALUES(?,?)",
        params![owner, id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn role_persistence_ownership_and_history() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "bili-role-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let db = Store::open(&path)?;
        assert_eq!(db.roles("guest")?, (Role::presets(), 0));
        let mut style = Style {
            name: "  旅行者  ".into(),
            tone: "活泼".into(),
            ..Default::default()
        };
        let id = db.save_and_use_role("guest", None, &style)?;
        drop(db);
        let db = Store::open(&path)?;
        let (list, current) = db.roles("guest")?;
        let role = list.last().unwrap();
        assert_eq!(id, current);
        assert_eq!(role.style.name, "旅行者");
        assert!(db.save_and_use_role("guest", None, &style).is_err());
        assert_eq!(db.roles("42")?, (Role::presets(), 0));
        assert!(db.select_role("42", role).is_err());
        assert!(db.delete_role("42", role).is_err());
        assert!(db.save_and_use_role("42", Some((id, 1)), &style).is_err());
        assert!(db.save_and_use_role("42", None, &style).is_ok());
        assert!(db.delete_role("guest", &list[0]).is_err());
        let original = role.stamp();
        db.save_reply("guest", ("bv", "1"), "旧稿", &[], "ctx", Some(&original))?;
        style.name = "旅行者甲".into();
        db.save_and_use_role("guest", Some((id, 1)), &style)?;
        assert!(db.select_role("guest", role).is_err());
        assert!(db.delete_role("guest", role).is_err());
        let updated = db.roles("guest")?.0.pop().unwrap();
        assert_eq!(updated.rev, 2);
        db.delete_role("guest", &updated)?;
        assert_eq!(db.roles("guest")?.1, 0);
        assert_eq!(db.draft_role("guest", "bv", "1")?, Some(original));
        assert_eq!(db.draft_role("42", "bv", "1")?, None);
        assert_eq!(db.read_reply("guest", "bv", "1", "ctx")?.0, "旧稿");
        db.0.execute(
            "INSERT OR REPLACE INTO reply_drafts VALUES('guest','bv','1','旧版另存','[]','ctx')",
            [],
        )?;
        assert_eq!(db.draft_role("guest", "bv", "1")?, None);
        db.save_reply(
            "guest",
            ("bv", "1"),
            "新稿",
            &[],
            "ctx",
            Some(&list[1].stamp()),
        )?;
        db.0.execute("DELETE FROM reply_drafts", [])?;
        assert_eq!(db.draft_role("guest", "bv", "1")?, None);
        drop(db);
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn role_input_validation() -> Result<()> {
        let db = Store::open(":memory:")?;
        let mut style = Style {
            name: "小助手".into(),
            ..Default::default()
        };
        assert!(db.save_and_use_role("guest", None, &style).is_err());
        style.example = "好呀".into();
        for name in [" ", "标准回复", "包含\n换行", &"长".repeat(17)] {
            style.name = name.into();
            assert!(db.save_and_use_role("guest", None, &style).is_err());
        }
        style.name = "新角色".into();
        style.tone = "啊".repeat(201);
        assert!(db.save_and_use_role("guest", None, &style).is_err());
        assert_eq!(db.roles("guest")?, (Role::presets(), 0));
        Ok(())
    }
}
