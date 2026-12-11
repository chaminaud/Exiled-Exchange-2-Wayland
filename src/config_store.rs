//! Port of `host-files/ConfigStore.ts`.

use std::path::PathBuf;
use tokio::sync::Mutex;

pub struct ConfigStore {
    path: Mutex<PathBuf>,
    read_only: bool,
}

impl ConfigStore {
    pub fn new(read_only: bool) -> ConfigStore {
        ConfigStore {
            path: Mutex::new(crate::paths::apt_data().join("config.json")),
            read_only,
        }
    }

    pub async fn load(&self) -> Option<String> {
        let path = self.path.lock().await.clone();
        tokio::fs::read_to_string(path).await.ok()
    }

    pub async fn save(&self, contents: &str, temporary: bool) -> std::io::Result<()> {
        if self.read_only {
            return Ok(());
        }
        let mut path = self.path.lock().await;
        if temporary && path.extension().is_some_and(|e| e != "tmp") {
            *path = path.with_extension("json.tmp");
        }
        if let Some(dir) = path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        // write + rename so a crash never leaves a half-written config
        let tmp = path.with_extension("writing");
        tokio::fs::write(&tmp, contents).await?;
        tokio::fs::rename(&tmp, &*path).await
    }
}
