//! Ports of `GameLogWatcher.ts`, `GameConfig.ts` and `FileWriter.ts`.

use crate::hub::Hub;
use crate::keys::{hotkey_to_string, vk_to_name};
use crate::paths;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const STEAM_POE2: &str = ".local/share/Steam/steamapps";

fn log_candidates() -> Vec<PathBuf> {
    let home = paths::home();
    vec![
        home.join(".wine/drive_c/Program Files (x86)/Grinding Gear Games/Path of Exile 2/logs/Client.txt"),
        home.join(STEAM_POE2).join("common/Path of Exile 2/logs/Client.txt"),
    ]
}

fn ini_candidates() -> Vec<PathBuf> {
    vec![
        paths::documents().join("My Games/Path of Exile 2/poe2_production_Config.ini"),
        paths::home().join(STEAM_POE2).join(
            "compatdata/2694490/pfx/drive_c/users/steamuser/Documents/My Games/Path of Exile 2/poe2_production_Config.ini",
        ),
    ]
}

// ---------------------------------------------------------------- Client.txt

pub struct GameLogWatcher {
    hub: Arc<Hub>,
    wanted: Option<String>,
    task: Option<JoinHandle<()>>,
    reparse: Arc<Notify>,
}

impl GameLogWatcher {
    pub fn new(hub: Arc<Hub>) -> Self {
        GameLogWatcher { hub, wanted: None, task: None, reparse: Arc::new(Notify::new()) }
    }

    pub fn reparse(&self) {
        self.reparse.notify_one();
    }

    pub fn restart(&mut self, log_file: &str, enabled: bool) {
        if !enabled {
            if let Some(t) = self.task.take() {
                t.abort();
            }
            self.wanted = None;
            self.hub.log("info [GameLogWatcher] disabled");
            return;
        }
        if self.wanted.as_deref() == Some(log_file) {
            return;
        }
        self.wanted = Some(log_file.to_string());
        if let Some(t) = self.task.take() {
            t.abort();
        }

        let path = if log_file.is_empty() {
            match paths::guess_file(&log_candidates()) {
                Ok(p) => p,
                Err(0) => {
                    self.hub.log("error [GameLogWatcher] No log file found");
                    return;
                }
                Err(_) => {
                    self.hub.log("error [GameLogWatcher] Found 2 log files, please enter one into settings:");
                    for p in log_candidates() {
                        self.hub.log(format!("\n {}", p.display()));
                    }
                    return;
                }
            }
        } else {
            PathBuf::from(log_file)
        };
        let hub = self.hub.clone();
        let reparse = self.reparse.clone();
        self.task = Some(tokio::spawn(async move {
            if let Err(e) = watch(hub.clone(), path, reparse).await {
                hub.log(format!("error [GameLogWatcher] Failed to watch file. ({e})"));
            }
        }));
    }
}

async fn watch(hub: Arc<Hub>, path: PathBuf, reparse: Arc<Notify>) -> std::io::Result<()> {
    let mut file = tokio::fs::File::open(&path).await?;
    let mut offset = file.metadata().await?.len();
    let mut buf = vec![0u8; 64 * 1024];
    let mut tick = tokio::time::interval(Duration::from_millis(450));
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = reparse.notified() => { offset = 0; }
        }
        let len = tokio::fs::metadata(&path).await?.len();
        if len < offset {
            // file was truncated / recreated by the game
            file = tokio::fs::File::open(&path).await?;
            offset = 0;
        }
        while offset < len {
            file.seek(std::io::SeekFrom::Start(offset)).await?;
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            // Only emit complete lines; keep a partial trailing line for the next read.
            let chunk = &buf[..n];
            let used = match chunk.iter().rposition(|&b| b == b'\n') {
                Some(i) => i + 1,
                None if n == buf.len() => n,
                None => break,
            };
            let lines: Vec<String> = String::from_utf8_lossy(&chunk[..used])
                .split('\n')
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            offset += used as u64;
            if !lines.is_empty() {
                hub.broadcast("MAIN->CLIENT::game-log", json!({ "lines": lines }));
            }
        }
    }
}

// ---------------------------------------------------------------- game .ini

#[derive(Default)]
pub struct GameConfig {
    wanted: Option<String>,
    pub show_mods_key: Option<String>,
}

impl GameConfig {
    pub fn read(&mut self, hub: &Hub, file: &str) {
        if self.wanted.as_deref() == Some(file) {
            return;
        }
        self.wanted = Some(file.to_string());
        let path = if file.is_empty() {
            match paths::guess_file(&ini_candidates()) {
                Ok(p) => p,
                Err(_) => {
                    hub.log("error [GameConfig] Failed to find game configuration file in the default location.");
                    return;
                }
            }
        } else {
            PathBuf::from(file)
        };
        let Ok(contents) = std::fs::read_to_string(&path) else {
            hub.log("error [GameConfig] Failed to read game configuration file.");
            return;
        };
        let contents = contents.trim_start_matches('\u{feff}');
        let Ok(ini) = ini::Ini::load_from_str(contents) else {
            hub.log("error [GameConfig] Failed to read game configuration file.");
            return;
        };
        let raw = ini.section(Some("ACTION_KEYS")).and_then(|s| s.get("show_advanced_item_descriptions"));
        self.show_mods_key = raw.and_then(|r| parse_config_hotkey(hub, r));
    }
}

fn parse_config_hotkey(hub: &Hub, cfg: &str) -> Option<String> {
    let mut it = cfg.split(' ');
    let main = it.next()?.parse::<u32>().ok().and_then(vk_to_name);
    let Some(main) = main else {
        hub.log(format!("error [GameConfig] Failed to read key: {cfg}."));
        return None;
    };
    let (mut c, mut s, mut a) = (false, false, false);
    match it.next() {
        None => {}
        Some("1") => s = true,
        Some("2") => c = true,
        Some("3") => a = true,
        Some(_) => {
            hub.log(format!("error [GameConfig] Failed to read modifier key: {cfg}."));
            return None;
        }
    }
    Some(hotkey_to_string(&[main], c, s, a))
}

// ---------------------------------------------------------------- FileWriter

pub struct FileWriter {
    hub: Arc<Hub>,
    enabled: bool,
    dir: PathBuf,
    item: Option<tokio::fs::File>,
    client_log: Option<tokio::fs::File>,
}

impl FileWriter {
    pub fn new(hub: Arc<Hub>) -> Self {
        FileWriter { hub, enabled: false, dir: default_dir(), item: None, client_log: None }
    }

    pub fn restart(&mut self, enabled: bool, out: Option<&str>) {
        self.enabled = enabled;
        self.dir = out.filter(|p| !p.is_empty()).map(PathBuf::from).unwrap_or_else(default_dir);
    }

    pub fn flush_client_log(&mut self) {
        self.client_log = None;
    }

    pub async fn handle(&mut self, e: &Value) {
        if !self.enabled {
            return;
        }
        let res = match e["action"].as_str() {
            Some("client-log-event") => {
                if self.client_log.is_none() {
                    let _ = tokio::fs::create_dir_all(&self.dir).await;
                    self.client_log = tokio::fs::File::create(self.dir.join("client-log.ndjson")).await.ok();
                }
                let r = write_line(&mut self.client_log, &e["data"].to_string()).await;
                if e["close"].as_bool() == Some(true) {
                    self.client_log = None;
                    self.hub.log("info [FileWriter] Channel client-log closed.");
                }
                r
            }
            Some("log-item") => write_line(&mut self.item, e["text"].as_str().unwrap_or_default()).await,
            Some("session") if e["start"].as_bool() == Some(true) => {
                let (Some(name), Some(header)) = (e["name"].as_str(), e["header"].as_str()) else {
                    self.hub.log("error [FileWriter] Invalid session start event.");
                    return;
                };
                let path = self.dir.join(format!("{name}.csv"));
                let is_new = !path.exists();
                let _ = tokio::fs::create_dir_all(&self.dir).await;
                self.item = tokio::fs::OpenOptions::new().create(true).append(true).open(&path).await.ok();
                if is_new { write_line(&mut self.item, header).await } else { Ok(()) }
            }
            Some("session") => {
                self.item = None;
                self.hub.log("info [FileWriter] Channel item closed.");
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(err) = res {
            self.hub.log(format!("error [FileWriter] {err}"));
        }
    }
}

fn default_dir() -> PathBuf {
    paths::apt_data().join("csv-data")
}

async fn write_line(f: &mut Option<tokio::fs::File>, line: &str) -> std::io::Result<()> {
    let Some(f) = f else {
        return Err(std::io::Error::other("channel closed"));
    };
    f.write_all(line.as_bytes()).await?;
    f.write_all(b"\n").await
}
