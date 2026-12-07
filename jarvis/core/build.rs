use std::io::Write;

#[path = "../embed_ui.rs"]
mod embed_ui;

fn main() {
    embed_ui::embed_ui("panel", "JARVIS_UI", Some(gzip));
    println!("cargo:rustc-check-cfg=cfg(bundled_spotcmd_arm64)");
    println!("cargo:rerun-if-env-changed=JARVIS_SPOTCMD_ARM64_PATH");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && let Ok(path) = std::env::var("JARVIS_SPOTCMD_ARM64_PATH")
    {
        println!("cargo:rerun-if-changed={path}");
        println!("cargo:rustc-env=JARVIS_SPOTCMD_ARM64_PATH={path}");
        println!("cargo:rustc-cfg=bundled_spotcmd_arm64");
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
        // Rust's self-contained musl combines libm into libc.a; libopus_sys emits -lm.
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        std::fs::write(out.join("libm.a"), b"INPUT(-lc)\n").unwrap();
        println!("cargo:rustc-link-search=native={}", out.display());
    }
}

// Браузер распаковывает gzip сам, а панель занимает меньше места в бинарнике.
fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}
