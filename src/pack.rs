//! For packaging only: saves the speech model with its weights in files of their own, already arranged for this kind of processor.
//! The app then reads them from the disk as it needs them, instead of keeping its own copy of them all in memory.
use anyhow::{Result, ensure};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};
use std::{fs, path::Path, process::{Command, Stdio}};

pub fn model(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for part in ["encoder", "decoder", "joiner"] {
        let made = to.join(format!("{part}.int8.onnx"));
        let _ = fs::remove_file(&made);
        // The engine saves the part, then ends the whole program because a decoder or joiner is no use alone. So each gets its own.
        Command::new(std::env::current_exe()?).arg("pack").args([from, to]).arg(part).stderr(Stdio::null()).status()?;
        ensure!(made.exists() && to.join(format!("weights-{part}.bin")).exists(), "Couldn't pack the {part} from {}", from.display());
    }
    let _ = fs::remove_file(to.join("pack.cfg"));
    fs::copy(from.join("tokens.txt"), to.join("tokens.txt"))?;
    Ok(())
}

/// Opening a part as the simplest kind of model makes exactly one session, which saves it.
pub fn part(from: &Path, to: &Path, part: &str) -> Result<()> {
    let (file, cfg) = (format!("{part}.int8.onnx"), to.join("pack.cfg"));
    fs::write(&cfg, [
        ("optimized_model_filepath", to.join(&file).to_string_lossy().as_ref()),
        ("graph_optimization_level", "enable_extended"),
        ("optimized_model_external_initializers_file_name", &format!("weights-{part}.bin")),
        ("optimized_model_external_initializers_min_size_in_bytes", "1024"),
        ("save_external_prepacked_constant_initializers", "1"),
    ].map(|(k, v)| format!("SessionConfig.session.{k}={v}\n")).concat())?;
    let mut c = OfflineRecognizerConfig::default();
    c.model_config.nemo_ctc.model = Some(from.join(file).to_string_lossy().into_owned());
    c.model_config.tokens = Some(from.join("tokens.txt").to_string_lossy().into_owned());
    c.model_config.provider = Some(format!("cpu:{}", cfg.display()));
    OfflineRecognizer::create(&c);
    Ok(())
}
