use std::io::Write;

#[path = "../embed_ui.rs"]
mod embed_ui;

fn emit_bundled_helper(cfg_name: &str, env_var: &str, active: bool) {
    println!("cargo:rustc-check-cfg=cfg({cfg_name})");
    println!("cargo:rerun-if-env-changed={env_var}");
    if active
        && let Ok(path) = std::env::var(env_var)
        && !path.is_empty()
        && std::path::Path::new(&path).is_file()
    {
        println!("cargo:rerun-if-changed={path}");
        println!("cargo:rustc-env={env_var}={path}");
        println!("cargo:rustc-cfg={cfg_name}");
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=JARVIS_TESTER_PACKAGES");
    embed_ui::embed_ui("panel", "JARVIS_UI", Some(gzip));
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let is_linux = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux");
    let is_arm64 = is_linux && target_arch == "aarch64";
    let is_arm_or_arm64 = is_linux && matches!(target_arch.as_str(), "arm" | "aarch64");
    emit_bundled_helper("bundled_rnnt", "JARVIS_RNNT_PATH", is_arm64);
    emit_bundled_helper("bundled_mini1_pcm", "JARVIS_MINI1_PCM_PATH", is_arm_or_arm64);
    emit_bundled_helper("bundled_spotcmd_arm64", "JARVIS_SPOTCMD_ARM64_PATH", is_arm64);
    emit_bundled_helper("bundled_spotcmd_armhf", "JARVIS_SPOTCMD_ARMHF_PATH", is_arm_or_arm64);
    emit_bundled_helper("bundled_vqe_armhf", "JARVIS_VQE_ARMHF_PATH", is_arm_or_arm64);
    emit_bundled_helper("bundled_vqe_arm64", "JARVIS_VQE_ARM64_PATH", is_arm64);
    emit_bundled_helper("bundled_tap_armhf", "JARVIS_TAP_ARMHF_PATH", is_arm_or_arm64);
    emit_bundled_helper("bundled_tap_arm64", "JARVIS_TAP_ARM64_PATH", is_arm64);
    emit_bundled_helper("bundled_bio_armhf", "JARVIS_BIO_ARMHF_PATH", is_arm_or_arm64);
    emit_bundled_helper("bundled_bio_arm64", "JARVIS_BIO_ARM64_PATH", is_arm64);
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
