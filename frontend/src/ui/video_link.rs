use super::*;
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

fn destination(bv: &str) -> anyhow::Result<String> {
    // Only a canonical BV identifier can become part of the external URL.
    let id = store::parse_bv(bv)?;
    anyhow::ensure!(id == bv, "视频编号无效");
    Ok(format!("https://www.bilibili.com/video/{id}/"))
}

pub(super) fn open(bv: &str) -> anyhow::Result<()> {
    open_link(destination(bv)?)
}
pub(super) fn quest(id: u64) -> anyhow::Result<()> {
    open_link(format!("https://genshin.klusure.com/?quest={id}"))
}
fn open_link(destination: String) -> anyhow::Result<()> {
    let url = HSTRING::from(destination);
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &url,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    anyhow::ensure!(
        result.0 as isize > 32,
        "无法打开链接，请检查系统默认浏览器设置"
    );
    Ok(())
}
pub(super) fn ebook(
    origin: &backend::materials::Origin,
    line: Option<usize>,
) -> anyhow::Result<()> {
    open_link(origin.url(line)?)
}

pub(super) fn video_link(ui: &mut Ui<'_>, title: &str, bv: &str, size: i32) {
    let label = if title.trim().is_empty() { bv } else { title };
    let clicked = ui
        .rich_text(|t| {
            let link = t.link(label, ());
            if size >= 18 {
                link.font_bold();
            }
        })
        .text_size(size)
        .w_fill()
        .truncate()
        .tooltip(format!("{label}\n在默认浏览器中打开 · {bv}"))
        .clicked_key();
    if clicked.is_some()
        && let Err(e) = open(bv)
    {
        ui.toast(e.to_string()).danger();
    }
}

#[test]
fn only_canonical_video_ids_can_open() {
    assert_eq!(
        destination("BV1pjmDznE1N").unwrap(),
        "https://www.bilibili.com/video/BV1pjmDznE1N/"
    );
    for value in [
        "",
        "BV1pjmDznE1N?x=1",
        "https://example.org/",
        "BV1pjmDznE1N/../",
        "file:///test",
    ] {
        assert!(destination(value).is_err());
    }
}
