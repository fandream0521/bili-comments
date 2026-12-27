use super::*;
use anyhow::{Result, ensure};
use backend::media::Loader;
use backend::store::{Emote, Media};
use cpui::{Bitmap, CursorIcon};
use std::collections::{HashMap, HashSet};
pub(super) enum Message<'a> {
    Main,
    Reply(&'a str, Option<&'a str>),
    Detail,
    Quote,
}

// Only replace verified tokens with successfully decoded graphics.
fn runs<'a>(
    mut text: &'a str,
    emotes: &'a [Emote],
    ready: impl Fn(&str) -> bool,
) -> Vec<(&'a str, Option<&'a Emote>)> {
    let mut out = vec![];
    let loaded: Vec<_> = emotes
        .iter()
        .filter(|e| !e.name.is_empty() && ready(&e.url))
        .collect();
    while let Some((i, e)) = loaded
        .iter()
        .copied()
        .filter_map(|e| text.find(&e.name).map(|i| (i, e)))
        .min_by_key(|(i, e)| (*i, std::cmp::Reverse(e.name.len())))
    {
        out.push((&text[..i], Some(e)));
        text = &text[i + e.name.len()..];
    }
    if !text.is_empty() || out.is_empty() {
        out.push((text, None));
    }
    out
}

pub(super) struct Images {
    loader: Loader,
    pending: HashSet<String>,
    ready: HashMap<String, Option<Bitmap>>,
    used: HashSet<String>,
    preview: Option<(String, Bitmap)>,
}

impl Images {
    pub fn new(path: PathBuf) -> Self {
        Self {
            loader: Loader::new(path),
            pending: HashSet::new(),
            ready: HashMap::new(),
            used: HashSet::new(),
            preview: None,
        }
    }

    pub fn clear(&mut self, keep_recent: bool) -> Result<()> {
        ensure!(self.pending.is_empty(), "图片正在加载，请稍后重试");
        if keep_recent {
            self.loader.reduce(32 << 20)?;
        } else {
            self.loader.clear()?;
        }
        self.ready.clear();
        self.preview = None;
        Ok(())
    }
    pub fn begin(&mut self) {
        self.ready.retain(|url, _| self.used.contains(url));
        self.used.clear();
        while let Some((url, image)) = self.loader.next_ready() {
            let bitmap = image.and_then(|t| Bitmap::from_rgba(t.width, t.height, t.rgba));
            self.pending.remove(&url);
            self.ready.insert(url, bitmap);
        }
    }

    fn request(&mut self, url: &str) {
        self.used.insert(url.to_owned());
        if !self.ready.contains_key(url) && !self.pending.contains(url) && self.loader.enqueue(url)
        {
            self.pending.insert(url.to_owned());
        }
    }

    fn tile(&mut self, ui: &mut Ui<'_>, url: &str, name: &str, size: f32) {
        self.request(url);
        let theme = ui.theme();
        match self.ready.get(url) {
            Some(Some(bitmap)) => {
                let (w, h) = fit(bitmap, size, size);
                let (_, hit) = ui
                    .row()
                    .rounded(6)
                    .hover(|s| s.bg(theme.muted))
                    .children_with_response(|ui| {
                        ui.image(bitmap)
                            .size(w, h)
                            .alt(name)
                            .tooltip(format!("{name} · 点击放大"));
                    });
                if hit.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if hit.clicked() {
                    self.preview = Some((name.to_owned(), bitmap.clone()));
                    ui.open_dialog("image-preview");
                }
            }
            Some(None) => {
                if ui
                    .button("重试")
                    .small()
                    .ghost()
                    .tooltip(format!("{name} 加载失败"))
                    .clicked()
                {
                    self.ready.remove(url);
                    ui.request_repaint_after(Duration::from_millis(1));
                }
            }
            None => {
                ui.row()
                    .w(size)
                    .h(size)
                    .rounded(6)
                    .bg(theme.muted)
                    .items_center()
                    .justify_center()
                    .children(|ui| {
                        ui.spinner();
                    });
            }
        }
    }

    pub fn message(
        &mut self,
        ui: &mut Ui<'_>,
        media: &Media,
        text: &str,
        style: Message<'_>,
    ) -> bool {
        let t = ui.theme();
        let (size, line, color) = match style {
            Message::Main => (15, 24, t.foreground),
            Message::Reply(..) => (14, 22, t.foreground),
            Message::Detail => (14, 23, t.foreground),
            Message::Quote => (12, 19, t.muted_foreground),
        };
        let text = if text == "[图片]" && !media.pictures.is_empty() {
            ""
        } else {
            text
        };
        for e in &media.emotes {
            if text.contains(&e.name) {
                self.request(&e.url);
            }
        }
        let parts = runs(text, &media.emotes, |url| {
            self.ready.get(url).is_some_and(Option::is_some)
        });
        let mut author = false;
        let mut render_text = |ui: &mut Ui<'_>, part: &str, first: bool, fill: bool| {
            let prefix = first && matches!(style, Message::Reply(..));
            if !prefix && part.is_empty() {
                return;
            }
            let label = ui
                .rich_text::<()>(|r| {
                    if let Message::Reply(name, target) = style
                        && first
                    {
                        r.link(format!("{name}  "), ()).font_bold();
                        if let Some(target) = target {
                            r.text("回复 ").text_color(t.muted_foreground);
                            r.text(format!("@{target}  ")).text_color(t.accent);
                        }
                    }
                    r.text(part);
                })
                .text_size(size)
                .line_height(line)
                .text_color(color)
                .selectable();
            author |= (if fill { label.w_fill() } else { label })
                .clicked_key()
                .is_some();
        };
        if parts.len() == 1 && parts[0].1.is_none() {
            render_text(ui, text, true, true);
        } else {
            ui.row()
                .w_fill()
                .flex_wrap()
                .items_center()
                .gap(2)
                .children(|ui| {
                    for (i, (part, emote)) in parts.iter().enumerate() {
                        render_text(ui, part, i == 0, false);
                        if let Some(e) = emote {
                            self.tile(ui, &e.url, "评论表情", line as f32);
                        }
                    }
                });
        }
        author
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, m: &Media, small: bool) {
        if !m.tags.is_empty() {
            ui.row()
                .w_fill()
                .items_center()
                .flex_wrap()
                .gap(6)
                .children(|ui| {
                    for tag in &m.tags {
                        ui.badge(tag);
                    }
                });
        }
        if !m.pictures.is_empty() {
            let size = if small {
                96.
            } else if m.pictures.len() == 1 {
                184.
            } else {
                128.
            };
            ui.row().w_fill().flex_wrap().gap(7).children(|ui| {
                for (i, url) in m.pictures.iter().enumerate() {
                    self.tile(ui, url, &format!("评论配图 {}", i + 1), size);
                }
            });
        }
    }

    pub fn finish(&mut self, ui: &mut Ui<'_>) {
        if !self.pending.is_empty() {
            ui.request_repaint_after(Duration::from_millis(100));
        }
        if let Some((name, bitmap)) = &self.preview {
            let (w, h) = fit(bitmap, 438., ui.window_size().1 - 190.);
            let close = ui.dialog("image-preview").title(name).children(|ui| {
                ui.column().w_fill().items_center().gap(14).children(|ui| {
                    ui.image(bitmap).size(w, h).alt(name);
                    ui.button("关闭预览").outline().clicked()
                })
            });
            if close == Some(true) {
                ui.close_dialog("image-preview");
            }
        }
    }
}

fn fit(bitmap: &Bitmap, width: f32, height: f32) -> (f32, f32) {
    let (w, h) = bitmap.size();
    let scale = (width / w as f32).min(height / h as f32);
    ((w as f32 * scale).max(1.), (h as f32 * scale).max(1.))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emote_runs_keep_order_repetition_and_fallback() {
        let emotes = [
            Emote {
                name: "[笑]".into(),
                url: "a".into(),
            },
            Emote {
                name: "[星星眼]".into(),
                url: "b".into(),
            },
        ];
        let body = "字[星星眼][笑][笑]文[普通括号]";
        let parts = runs(body, &emotes, |_| true);
        assert_eq!(
            parts,
            vec![
                ("字", Some(&emotes[1])),
                ("", Some(&emotes[0])),
                ("", Some(&emotes[0])),
                ("文[普通括号]", None)
            ]
        );
        assert_eq!(runs(body, &emotes, |_| false), vec![(body, None)]);
        assert_eq!(
            runs("[星星眼][笑]", &emotes, |u| u == "a"),
            vec![("[星星眼]", Some(&emotes[0]))]
        );
        assert_eq!(
            runs("[笑]", &emotes, |_| true),
            vec![("", Some(&emotes[0]))]
        );
    }
    #[test]
    fn preview_fits_tile() {
        let image = Bitmap::from_png(include_bytes!("../../assets/icon.png")).unwrap();
        assert_eq!(fit(&image, 64., 40.), (40., 40.));
    }
}
