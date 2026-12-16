//! Shared by the station core and the standalone 32-bit recognizer.
use std::path::{Path, PathBuf};

const FILES: [&str; 4] = [
    "encoder_fp32_opt_pc.tflite",
    "decoder_fp32_opt_pc.tflite",
    "joint_fp32_opt_pc.tflite",
    "subword_dict.txt",
];

pub fn installed() -> Option<PathBuf> {
    latest(Path::new("/data/quasar/data/custom_asr_lingware_models"))
}

fn latest(root: &Path) -> Option<PathBuf> {
    root.read_dir().ok()?
        .flatten()
        .map(|e| e.path().join("rnnt_recognizer"))
        .filter(|dir| FILES.iter().all(|name| {
            dir.join(name).metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
        }))
        .max_by_key(|dir| dir.metadata().and_then(|m| m.modified()).ok())
}

#[cfg(test)]
#[test]
fn ignores_incomplete_model_downloads() {
    let root = std::env::temp_dir().join(format!("jarvis-model-check-{}", std::process::id()));
    let dir = root.join("1/rnnt_recognizer");
    std::fs::create_dir_all(&dir).unwrap();
    for name in FILES {
        std::fs::write(dir.join(name), []).unwrap();
        assert_eq!(latest(&root), None);
        std::fs::write(dir.join(name), [1]).unwrap();
    }
    assert_eq!(latest(&root).as_deref(), Some(dir.as_path()));
    std::fs::remove_dir_all(root).unwrap();
}
