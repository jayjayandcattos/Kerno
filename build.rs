//! Embeds the Kerno icon into both .exe files so Explorer, the taskbar and shortcuts show it.

fn main() {
    println!("cargo:rerun-if-changed=assets/kerno.rc");
    println!("cargo:rerun-if-changed=assets/kerno.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/kerno.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
