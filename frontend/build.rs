fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    let versions = [
        concat!("APP_MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
        concat!("APP_MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
        concat!("APP_PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
        concat!("APP_VERSION=", env!("CARGO_PKG_VERSION")),
    ];
    embed_resource::compile("assets/app.rc", versions)
        .manifest_required()
        .expect("embed the Windows application icon and version");
}
