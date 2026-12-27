#![windows_subsystem = "windows"]
use backend::services::storage::Storage;
mod ui;
use cpui::{Appearance, Bitmap, Locale, Options};
fn main() -> anyhow::Result<()> {
    let storage = Storage::local();
    let db = storage.open()?;
    let appearance = if db.dark_mode()? {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let icon = Bitmap::from_png(include_bytes!("../assets/icon.png"))?;
    let app = ui::Library::new(db, storage, icon.clone())?;
    let options = Options::new("B 站评论库")
        .icon(icon)
        .size(1240, 780)
        .min_size(900, 575)
        .centered()
        .themes(ui::theme(false), ui::theme(true))
        .appearance(appearance)
        .locale(Locale::zh_cn());
    cpui::run(options, app).map_err(|e| anyhow::anyhow!("{e}"))
}
