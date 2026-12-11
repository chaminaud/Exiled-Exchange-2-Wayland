use std::path::PathBuf;

/// Same folder Electron uses (`app.getPath("userData")`), so existing
/// EE2 settings in ~/.config/exiled-exchange-2/apt-data are reused as-is.
pub fn user_data() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| home().join(".config"))
        .join("exiled-exchange-2")
}

pub fn apt_data() -> PathBuf {
    user_data().join("apt-data")
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

pub fn documents() -> PathBuf {
    dirs::document_dir().unwrap_or_else(|| home().join("Documents"))
}

/// Built Vue renderer (`renderer/dist` of upstream EE2).
pub fn renderer_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(p) = std::env::var("EE2_RENDERER_DIR") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("renderer"));
            candidates.push(dir.join("../share/ee2/renderer"));
            // cargo run: target/{debug,release}/ee2 -> repo root
            candidates.push(dir.join("../../renderer/dist"));
        }
    }
    candidates.push(PathBuf::from("renderer/dist"));
    candidates
        .into_iter()
        .find(|p| p.join("index.html").is_file())
        .and_then(|p| p.canonicalize().ok())
}

/// First existing path; `None` if zero or several exist (same rule as upstream `guessFileLocation`).
pub fn guess_file(paths: &[PathBuf]) -> Result<PathBuf, usize> {
    let found: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        other => Err(other.len()),
    }
}
