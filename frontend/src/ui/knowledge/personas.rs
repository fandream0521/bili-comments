use super::*;
use backend::store::roles::{Role, Style};

#[derive(Default)]
pub(super) struct Personas {
    list: Vec<Role>,
    active: i64,
    selected: i64,
    editing: Option<Editor>,
    deleting: bool,
}
struct Editor {
    target: Option<(i64, i64)>,
    style: Style,
}

impl Personas {
    pub(super) fn load(db: &Store, owner: &str) -> Result<Self> {
        let (list, active) = db.roles(owner)?;
        Ok(Self {
            list,
            active,
            selected: active,
            ..Default::default()
        })
    }
    pub(super) fn current(&self) -> &Role {
        self.list
            .iter()
            .find(|r| r.id == self.active)
            .expect("loaded active role")
    }
    pub(super) fn picker(&mut self, ui: &mut Ui<'_>, busy: bool) -> (Option<i64>, bool) {
        let mut id = self.active;
        let mut manage = false;
        let options = self
            .list
            .iter()
            .map(|r| (r.id, r.style.name.as_str()))
            .collect::<Vec<_>>();
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.text("起草角色").muted().text_sm();
            ui.select(&mut id, &options)
                .w_fill()
                .aria_label("起草角色")
                .disabled(busy);
            manage = ui.button("管理").outline().small().clicked();
        });
        if manage && self.editing.is_none() {
            self.selected = self.active;
            self.deleting = false;
        }
        ((id != self.active).then_some(id), manage)
    }
}

impl Workspace {
    fn role_changed(&mut self, db: &Store) -> Result<()> {
        self.writer.confirm = false;
        self.personas = Personas::load(db, &self.owner)?;
        let name = &self.personas.current().style.name;
        self.notice = if self.writer.body.trim().is_empty() {
            format!("已使用「{name}」，当前账号将记住这个选择")
        } else {
            format!("下次起草使用「{name}」，现有草稿已保留")
        };
        Ok(())
    }
    pub(super) fn pick_role(&mut self, db: &Store, id: i64) -> Result<()> {
        ensure!(!self.generating, "请先停止起草");
        let role = self
            .personas
            .list
            .iter()
            .find(|r| r.id == id)
            .context("未找到角色")?;
        db.select_role(&self.owner, role)?;
        let editing = self.personas.editing.take();
        self.role_changed(db)?;
        self.personas.editing = editing;
        Ok(())
    }

    pub(super) fn role_page(&mut self, ui: &mut Ui<'_>, db: &Store) -> Result<()> {
        let p = &mut self.personas;
        let t = ui.theme();
        let mut use_role = None;
        let mut save = false;
        let mut delete = None;
        let busy = self.generating;
        let side = (ui.window_size().0 * 0.26).clamp(238., 320.);
        ui.row().fill().gap(14).children(|ui| {
            ui.column()
                .w(side)
                .h_fill()
                .p(16)
                .gap(12)
                .bg(t.surface)
                .bordered()
                .rounded(12)
                .children(|ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.heading("回复角色");
                        ui.spacer();
                        if ui
                            .button("新建")
                            .primary()
                            .small()
                            .disabled(p.editing.is_some() || busy)
                            .clicked()
                        {
                            p.editing = Some(Editor {
                                target: None,
                                style: Style::default(),
                            });
                            p.deleting = false;
                            self.notice.clear();
                        }
                    });
                    ui.scroll().fill().gap(8).children(|ui| {
                        for (i, r) in p.list.iter().enumerate() {
                            if i == 0 || (r.id > 0 && p.list[i - 1].id <= 0) {
                                ui.text(if i == 0 {
                                    "内置角色"
                                } else {
                                    "我的角色"
                                })
                                .text_sm()
                                .muted();
                            }
                            ui.key(r.id, |ui| {
                                let short = if r.style.name.chars().count() > 10 {
                                    format!("{}…", r.style.name.chars().take(9).collect::<String>())
                                } else {
                                    r.style.name.clone()
                                };
                                let label = if r.id == p.active {
                                    format!("{short}  ·  使用中")
                                } else {
                                    short
                                };
                                let button =
                                    ui.button(label).w_fill().disabled(p.editing.is_some());
                                if (if r.id == p.selected {
                                    button.primary()
                                } else {
                                    button.outline()
                                })
                                .clicked()
                                {
                                    p.selected = r.id;
                                    p.deleting = false;
                                    if !busy {
                                        self.notice.clear();
                                    }
                                }
                            });
                        }
                    });
                    if ui.button("返回查证与草稿").outline().w_fill().clicked() {
                        self.tab = 0;
                        p.deleting = false;
                    }
                });
            panel(ui, |ui| {
                if let Some(e) = &mut p.editing {
                    ui.heading(if e.target.is_some() {
                        "编辑角色"
                    } else {
                        "新建角色"
                    });
                    ui.text("确认起草后，模型会收到所选角色的全部设定。请勿填写隐私信息。")
                        .w_fill()
                        .muted()
                        .text_sm();
                    let s = &mut e.style;
                    ui.key(("editor", e.target), |ui| {
                        ui.scroll().fill().gap(9).children(|ui| {
                            ui.text("角色名称  ·  最多 16 字").font_semibold();
                            ui.text_input(&mut s.name)
                                .w_fill()
                                .placeholder("例如  蒙德旅行笔记");
                            ui.text("身份与侧重点  ·  500 字以内").font_semibold();
                            ui.textarea(&mut s.focus)
                                .multiline(3)
                                .w_fill()
                                .placeholder("从谁的角度回答？优先解释哪些细节？");
                            ui.text("语气  ·  200 字以内").font_semibold();
                            ui.text_input(&mut s.tone)
                                .w_fill()
                                .placeholder("亲切、俏皮，像和老朋友聊游戏");
                            ui.text("用语偏好与禁忌  ·  500 字以内").font_semibold();
                            ui.textarea(&mut s.rules)
                                .multiline(2)
                                .w_fill()
                                .placeholder("句子长短、常用词、称呼、哪些话不要说");
                            ui.text("示例回复  ·  800 字以内").font_semibold();
                            ui.textarea(&mut s.example)
                                .multiline(3)
                                .w_fill()
                                .placeholder("举一个符合角色口吻的例子，仅供模仿风格");
                        });
                    });
                    let mut cancel = false;
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.spacer();
                        cancel = ui.button("取消").outline().clicked();
                        save = ui.button("保存并使用").primary().disabled(busy).clicked();
                    });
                    if cancel {
                        p.editing = None;
                        self.notice.clear();
                    }
                    return;
                }
                let r = p.list.iter().find(|r| r.id == p.selected).unwrap();
                let s = &r.style;
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    ui.text(&s.name)
                        .font_semibold()
                        .text_size(20)
                        .w_fill()
                        .truncate();
                    if p.active == r.id {
                        ui.badge("使用中").success();
                    }
                    if r.id > 0 {
                        ui.badge(format!("v{}", r.rev));
                    }
                });
                ui.separator();
                ui.key(("preview", r.id), |ui| {
                    ui.scroll().fill().gap(12).children(|ui| {
                        if !s.example.is_empty() {
                            ui.column()
                                .w_fill()
                                .p(14)
                                .gap(8)
                                .rounded(10)
                                .bg(t.muted)
                                .children(|ui| {
                                    ui.text(if r.id <= 0 {
                                        "示例评论  ·  安柏送了什么？"
                                    } else {
                                        "示例回复"
                                    })
                                    .text_sm()
                                    .muted();
                                    ui.text(&s.example).w_fill().selectable().font_medium();
                                });
                        }
                        for (label, value) in [
                            ("身份与侧重点", &s.focus),
                            ("语气", &s.tone),
                            ("用语偏好与禁忌", &s.rules),
                        ] {
                            if !value.is_empty() {
                                ui.text(label)
                                    .text_sm()
                                    .text_color(t.accent)
                                    .font_semibold();
                                ui.text(value).w_fill().selectable();
                            }
                        }
                    });
                });
                if p.deleting {
                    ui.text("删除后保留已有草稿。若删除使用中的角色，将恢复标准回复。")
                        .text_color(t.danger)
                        .w_fill();
                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.spacer();
                        if ui.button("取消").outline().clicked() {
                            p.deleting = false;
                        }
                        if ui.button("确认删除").outline().disabled(busy).clicked() {
                            delete = Some(r.clone());
                        }
                    });
                } else {
                    ui.text("角色决定表达方式和内容侧重点，事实仍以所选资料为准。")
                        .w_fill()
                        .muted()
                        .text_sm();
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        if r.id > 0 {
                            if ui.button("删除").ghost().disabled(busy).clicked() {
                                p.deleting = true;
                            }
                            if ui.button("编辑").outline().disabled(busy).clicked() {
                                p.editing = Some(Editor {
                                    target: Some((r.id, r.rev)),
                                    style: s.clone(),
                                });
                                self.notice.clear();
                            }
                        }
                        ui.spacer();
                        if ui.button("复制新建").outline().disabled(busy).clicked() {
                            let mut style = s.clone();
                            style.name =
                                format!("{}副本", s.name.chars().take(14).collect::<String>());
                            p.editing = Some(Editor {
                                target: None,
                                style,
                            });
                            self.notice.clear();
                        }
                        if ui
                            .button("使用此角色")
                            .primary()
                            .disabled(r.id == p.active || busy)
                            .clicked()
                        {
                            use_role = Some(r.id);
                        }
                    });
                }
            });
        });
        if let Some(id) = use_role {
            self.pick_role(db, id)?;
        } else if save {
            let e = p.editing.as_ref().context("请先选择角色")?;
            db.save_and_use_role(&self.owner, e.target, &e.style)?;
            self.role_changed(db)?;
        } else if let Some(role) = delete {
            db.delete_role(&self.owner, &role)?;
            self.role_changed(db)?;
            self.notice = format!(
                "已删除「{}」，当前使用「{}」",
                role.style.name,
                self.personas.current().style.name
            );
        }
        Ok(())
    }
}

#[cfg(test)]
impl Personas {
    pub(super) fn test_edit(&mut self, enter: bool) {
        self.editing = enter.then(|| Editor {
            target: None,
            style: Style {
                name: "旅行笔记".into(),
                ..self.current().style.clone()
            },
        });
    }
}

#[test]
fn role_change_keeps_draft_and_cancels_confirmation() -> Result<()> {
    let mut db = Store::open(":memory:")?;
    let mut ws = Workspace::default();
    ws.init(&db, "guest")?;
    let old = ws.personas.current().stamp();
    ws.writer.body = "待核对".into();
    ws.writer.origin = Some(old.clone());
    ws.writer.confirm = true;
    ws.pick_role(&db, -2)?;
    assert!(!ws.writer.confirm);
    assert_eq!(ws.writer.body, "待核对");
    assert_eq!(ws.writer.origin, Some(old.clone()));
    assert_eq!(ws.personas.current().id, -2);
    ws.generating = true;
    assert!(ws.pick_role(&db, -1).is_err());
    ws.job = Some(Task::ready(Ok(Event::Draft(
        "迟到的结果".into(),
        String::new(),
        old,
    ))));
    assert!(
        ws.poll(&mut db)
            .unwrap_err()
            .to_string()
            .contains("角色已变更")
    );
    assert_eq!(ws.writer.body, "待核对");
    ws.init(&db, "42")?;
    assert!(ws.writer.body.is_empty());
    assert_eq!(ws.personas.current().id, 0);
    ws.init(&db, "guest")?;
    assert_eq!(ws.personas.current().id, -2);
    Ok(())
}
