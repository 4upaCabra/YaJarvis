use std::io::Write;

#[path = "../embed_ui.rs"]
mod embed_ui;

fn main() {
    embed_ui::embed_ui("panel", "JARVIS_UI", Some(gzip));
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
