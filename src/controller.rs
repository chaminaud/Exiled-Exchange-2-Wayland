//! The brain of the app: ports the logic of upstream
//! `Shortcuts.ts`, `OverlayWindow.ts`, `OverlayVisibility.ts`,
//! `WidgetAreaTracker.ts` and `text-box.ts`.
//!
//! Coordinates: XWayland root coordinates are converted to overlay-relative
//! CSS pixels for the renderer (Wayland has no global window position, so the
//! renderer's `window.screenX/Y` are always 0).

use crate::clipboard::Clipboard;
use crate::config_store::ConfigStore;
use crate::game_files::{FileWriter, GameConfig, GameLogWatcher};
use crate::hub::{ClientEvent, Hub, Target};
use crate::input::{Injector, Key};
use crate::keys::{Hotkey, is_mod_key, name_to_evdev};
use crate::xwayland::{ModState, Rect, XEvent, XWayland};
use evdev::KeyCode as K;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

// ------------------------------------------------------------ messages

/// Commands for the overlay window (GTK thread).
#[derive(Debug, Clone)]
pub enum OverlayCmd {
    Load(String),
    /// Game bounds in XWayland root coordinates.
    Geometry(Rect),
    Interactive(bool),
    Visible(bool),
    OverlayKey(String),
    Quit,
}

/// Events coming from the overlay window or the tray.
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// Escape / Ctrl+W pressed inside the overlay.
    FocusGame,
    /// The overlay key pressed inside the overlay.
    Toggle,
    /// Pointer moved over the overlay (overlay-relative logical px).
    Motion(f64, f64),
    /// A link was opened in the external browser.
    ExternalOpened,
    Quit,
}

pub enum Internal {
    VisTimer(u64),
    ItemText { target: String, text: String, position: (i32, i32), focus_overlay: bool },
}

// ------------------------------------------------------------ host config

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostConfig {
    shortcuts: Vec<ShortcutAction>,
    restore_clipboard: bool,
    client_log: Option<String>,
    game_config: Option<String>,
    stash_scroll: bool,
    overlay_key: String,
    log_keys: bool,
    window_title: String,
    #[allow(dead_code)]
    language: String,
    read_client_log: bool,
    library_alpha: bool,
    library_output_path: Option<String>,
    initial_delay: u64,
    hide_overlay_on_blur: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShortcutAction {
    shortcut: String,
    keep_mod_keys: Option<bool>,
    action: Value,
}

impl ShortcutAction {
    fn kind(&self) -> &str {
        self.action["type"].as_str().unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
struct AreaTracker {
    hold_key: String,
    from: (f64, f64),
    area: (f64, f64, f64, f64),
    close_threshold: f64,
}

// ------------------------------------------------------------ controller

pub struct Controller {
    hub: Arc<Hub>,
    config_store: Arc<ConfigStore>,
    x: Arc<XWayland>,
    injector: Option<Arc<Injector>>,
    clipboard: Option<Clipboard>,
    overlay: Option<async_channel::Sender<OverlayCmd>>,
    internal_tx: UnboundedSender<Internal>,

    log_watcher: GameLogWatcher,
    game_config: GameConfig,
    file_writer: FileWriter,

    actions: Vec<ShortcutAction>,
    stash_scroll: bool,
    log_keys: bool,
    restore_clipboard: bool,
    initial_delay: u64,
    overlay_key: String,
    hide_on_blur: bool,

    // OverlayWindow.ts
    interactable: bool,
    was_used_recently: bool,
    should_show: bool,
    overlay_key_used: bool,
    window_visible: bool,
    game_active: bool,
    bounds: Rect,
    scale: f64,

    // OverlayVisibility.ts
    overlay_visible: bool,
    vis_timer: Option<u64>,
    vis_gen: u64,

    // WidgetAreaTracker.ts
    tracker: Option<AreaTracker>,

    /// throttle for paste-in-chat / stash-search ("Too many actions" protection)
    busy: Arc<AtomicBool>,
}

impl Controller {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hub: Arc<Hub>,
        config_store: Arc<ConfigStore>,
        x: Arc<XWayland>,
        injector: Option<Arc<Injector>>,
        clipboard: Option<Clipboard>,
        overlay: Option<async_channel::Sender<OverlayCmd>>,
    ) -> (Controller, UnboundedReceiver<Internal>) {
        let (internal_tx, internal_rx) = tokio::sync::mpsc::unbounded_channel();
        let c = Controller {
            log_watcher: GameLogWatcher::new(hub.clone()),
            game_config: GameConfig::default(),
            file_writer: FileWriter::new(hub.clone()),
            hub,
            config_store,
            x,
            injector,
            clipboard,
            overlay,
            internal_tx,
            actions: vec![],
            stash_scroll: false,
            log_keys: false,
            restore_clipboard: true,
            initial_delay: 48,
            overlay_key: "Shift + Space".into(),
            hide_on_blur: false,
            interactable: false,
            was_used_recently: true,
            should_show: true,
            overlay_key_used: false,
            window_visible: false,
            game_active: false,
            bounds: Rect::default(),
            scale: 1.0,
            overlay_visible: true,
            vis_timer: None,
            vis_gen: 0,
            tracker: None,
            busy: Arc::new(AtomicBool::new(false)),
        };
        (c, internal_rx)
    }

    pub async fn run(
        mut self,
        mut internal_rx: UnboundedReceiver<Internal>,
        mut client_rx: UnboundedReceiver<ClientEvent>,
        mut x_rx: UnboundedReceiver<XEvent>,
        mut ui_rx: UnboundedReceiver<UiEvent>,
    ) {
        loop {
            tokio::select! {
                Some(e) = client_rx.recv() => self.on_client(e).await,
                Some(e) = x_rx.recv() => self.on_x(e),
                Some(e) = ui_rx.recv() => {
                    if matches!(e, UiEvent::Quit) {
                        self.log("info Quit requested from the tray");
                        self.cmd(OverlayCmd::Quit);
                        break;
                    }
                    self.on_ui(e)
                }
                Some(e) = internal_rx.recv() => self.on_internal(e),
                else => break,
            }
        }
    }

    fn cmd(&self, c: OverlayCmd) {
        if let Some(tx) = &self.overlay {
            let _ = tx.try_send(c);
        }
    }

    fn log(&self, m: impl AsRef<str>) {
        self.hub.log(m);
    }

    // -------------------------------------------------------- renderer events

    async fn on_client(&mut self, e: ClientEvent) {
        let p = &e.payload;
        match e.name.as_str() {
            "CLIENT->MAIN::update-host-config" => match serde_json::from_value::<HostConfig>(p.clone()) {
                Ok(cfg) => self.apply_host_config(cfg),
                Err(err) => self.log(format!("error [HostConfig] {err}")),
            },
            "CLIENT->MAIN::save-config" => {
                let contents = p["contents"].as_str().unwrap_or_default();
                let tmp = p["isTemporary"].as_bool().unwrap_or(false);
                if let Err(err) = self.config_store.save(contents, tmp).await {
                    self.log(format!("error [ConfigStore] {err}"));
                }
                self.hub.broadcast("MAIN->CLIENT::config-changed", json!({ "contents": contents }));
            }
            "CLIENT->MAIN::used-recently" => {
                self.was_used_recently = p["isOverlay"].as_bool().unwrap_or(false);
            }
            "CLIENT->MAIN::user-action" => match p["action"].as_str() {
                Some("quit") => {
                    self.log("info Quit requested from the overlay menu");
                    self.cmd(OverlayCmd::Quit);
                }
                Some("stash-search") => {
                    let text = p["text"].as_str().unwrap_or_default().to_string();
                    self.stash_search(text);
                }
                _ => {} // updater actions: handled by the package manager
            },
            "CLIENT->MAIN::write-data" => self.file_writer.handle(p).await,
            "CLIENT->MAIN::re-parse-log" => {
                self.file_writer.flush_client_log();
                self.log_watcher.reparse();
            }
            "OVERLAY->MAIN::focus-game" => {
                if self.interactable {
                    self.assert_game_active();
                } else {
                    // Out of sync with the renderer: it still shows a widget, close it anyway.
                    self.release_overlay();
                }
            }
            "OVERLAY->MAIN::render-state" => {
                self.should_show = p["shouldShow"].as_bool().unwrap_or(true);
                self.sync_visibility();
            }
            "OVERLAY->MAIN::track-area" => self.start_tracking(p),
            _ => {}
        }
    }

    fn apply_host_config(&mut self, cfg: HostConfig) {
        self.overlay_key = cfg.overlay_key.clone();
        self.hide_on_blur = cfg.hide_overlay_on_blur;
        self.cmd(OverlayCmd::OverlayKey(cfg.overlay_key.clone()));
        self.x.set_title(&cfg.window_title);

        self.stash_scroll = cfg.stash_scroll;
        self.log_keys = cfg.log_keys;
        self.restore_clipboard = cfg.restore_clipboard;
        self.initial_delay = cfg.initial_delay;
        self.update_actions(cfg.shortcuts);

        self.log_watcher.restart(cfg.client_log.as_deref().unwrap_or(""), cfg.read_client_log);
        self.game_config.read(&self.hub, cfg.game_config.as_deref().unwrap_or(""));
        self.file_writer.restart(cfg.library_alpha, cfg.library_output_path.as_deref());
        self.sync_visibility();
    }

    fn update_actions(&mut self, actions: Vec<ShortcutAction>) {
        let reserved = [
            "Ctrl + C", "Ctrl + V", "Ctrl + A", "Ctrl + F", "Ctrl + Enter", "Home", "Delete", "Enter", "ArrowUp",
            "ArrowRight", "ArrowLeft",
        ];
        let mut used: std::collections::HashSet<String> = reserved.iter().map(|s| s.to_string()).collect();
        let mut kept = Vec::new();
        for a in actions {
            if reserved.contains(&a.shortcut.as_str()) {
                if a.kind() != "test-only" {
                    self.log(format!(
                        "error [Shortcuts] Hotkey \"{}\" reserved by the game will not be registered.",
                        a.shortcut
                    ));
                }
                continue;
            }
            if !used.insert(a.shortcut.clone()) && a.kind() != "toggle-overlay" {
                self.log(format!(
                    "error [Shortcuts] It is not possible to use the same hotkey \"{}\" for multiple actions.",
                    a.shortcut
                ));
                continue;
            }
            if a.kind() == "test-only" {
                continue;
            }
            if Hotkey::parse(&a.shortcut).and_then(|h| h.key).is_none() {
                self.log(format!("error [Shortcuts] Failed to register a shortcut \"{}\".", a.shortcut));
                continue;
            }
            kept.push(a);
        }
        let hotkeys = kept.iter().map(|a| Hotkey::parse(&a.shortcut).unwrap()).collect();
        self.actions = kept;
        self.x.set_hotkeys(hotkeys);
    }

    // -------------------------------------------------------- game events

    fn on_x(&mut self, e: XEvent) {
        match e {
            XEvent::Attached => {
                self.hub.broadcast("MAIN->OVERLAY::overlay-attached", Value::Null);
                self.log("info [Overlay] Game window found");
                self.sync_visibility();
            }
            XEvent::Bounds(b) => {
                self.bounds = b;
                self.cmd(OverlayCmd::Geometry(b));
            }
            XEvent::ActiveChanged(active) => {
                // Our own overlay taking keyboard focus also "blurs" the game: ignore that.
                if !active && self.interactable {
                    return;
                }
                self.set_game_active(active);
            }
            XEvent::Hotkey(i) => self.on_hotkey(i),
            XEvent::RawKey { key, pressed, mods } => {
                if self.log_keys {
                    let name = crate::keys::evdev_to_name(key).unwrap_or("not_supported_key");
                    self.log(format!("debug [Shortcuts] Key{} {}", if pressed { "down" } else { "up" }, name));
                }
                // OverlayVisibility.ts
                let is_alt = key == K::KEY_LEFTALT.code() || key == K::KEY_RIGHTALT.code();
                if pressed {
                    if mods.alt && !mods.shift && !mods.ctrl && is_alt {
                        self.make_invisible();
                    } else {
                        self.make_visible();
                    }
                } else if !mods.alt {
                    self.make_visible();
                }
            }
            XEvent::Motion { x, y, mods } => {
                if !mods.alt {
                    self.make_visible();
                }
                self.track_motion(x as f64, y as f64, mods);
            }
            XEvent::Button { x, y, button, mods } => {
                if let Some(t) = &self.tracker {
                    if inside(t.area, x as f64, y as f64) {
                        self.tracker = None;
                        self.assert_overlay_active();
                    }
                }
                if (button == 4 || button == 5) && mods.ctrl && self.game_active && self.stash_scroll && !self.is_stash_area(x, y) {
                    let key = if button == 5 { K::KEY_RIGHT } else { K::KEY_LEFT };
                    self.inject(move |inj| inj.tap(Key::Phys(key), &[]));
                }
            }
        }
    }

    fn on_ui(&mut self, e: UiEvent) {
        match e {
            UiEvent::FocusGame => self.assert_game_active(),
            UiEvent::Toggle => self.toggle_active_state(),
            UiEvent::Motion(x, y) => {
                let rx = self.bounds.x as f64 + x * self.scale;
                let ry = self.bounds.y as f64 + y * self.scale;
                self.track_motion(rx, ry, ModState::default());
            }
            UiEvent::ExternalOpened => {
                // Leave interactive mode without refocusing the game: the browser gets focus.
                if self.interactable {
                    self.release_overlay();
                }
            }
            UiEvent::Quit => {}
        }
    }

    fn on_internal(&mut self, e: Internal) {
        match e {
            Internal::VisTimer(generation) => {
                if self.vis_timer == Some(generation) {
                    self.vis_timer = None;
                    self.overlay_visible = false;
                    self.hub.broadcast("MAIN->OVERLAY::visibility", json!({ "isVisible": false }));
                }
            }
            Internal::ItemText { target, text, position, focus_overlay } => {
                tracing::debug!(
                    "item-text target={target} pos={position:?} lines={} text={:?}",
                    text.lines().count(),
                    text.chars().take(300).collect::<String>()
                );
                self.tracker = None;
                let (px, py) = self.to_css(position.0 as f64, position.1 as f64);
                self.hub.send(
                    Target::LastActive,
                    "MAIN->CLIENT::item-text",
                    json!({
                        "target": target,
                        "clipboard": text,
                        "position": { "x": px, "y": py },
                        "focusOverlay": focus_overlay,
                    }),
                );
                if focus_overlay && self.was_used_recently {
                    self.assert_overlay_active();
                }
            }
        }
    }

    // -------------------------------------------------------- hotkeys

    fn on_hotkey(&mut self, i: usize) {
        let Some(entry) = self.actions.get(i).cloned() else { return };
        if self.log_keys {
            self.log(format!("debug [Shortcuts] Action type: {}", entry.kind()));
        }

        // Release the hotkey's keys so the game doesn't see them held.
        let parts: Vec<String> = entry.shortcut.split(" + ").map(String::from).collect();
        let keep_mods = entry.keep_mod_keys.unwrap_or(false);
        let release: Vec<K> = parts
            .iter()
            .rev()
            .filter(|k| !(keep_mods && is_mod_key(k)))
            .filter_map(|k| name_to_evdev(k))
            .collect();
        self.inject(move |inj| {
            for k in release {
                inj.toggle(Key::Phys(k), false);
            }
        });

        let a = &entry.action;
        match entry.kind() {
            "toggle-overlay" => {
                self.tracker = None;
                self.overlay_key_used = true;
                self.toggle_active_state();
            }
            "paste-in-chat" => {
                let text = a["text"].as_str().unwrap_or_default().to_string();
                let send = a["send"].as_bool().unwrap_or(false);
                self.type_in_chat(text, send);
            }
            "trigger-event" => {
                self.hub.broadcast("MAIN->CLIENT::widget-action", json!({ "target": a["target"] }));
            }
            "stash-search" => {
                let text = a["text"].as_str().unwrap_or_default().to_string();
                self.stash_search(text);
            }
            "copy-item" => {
                let target = a["target"].as_str().unwrap_or_default().to_string();
                let focus_overlay = a["focusOverlay"].as_bool().unwrap_or(false);
                let pressed_mods: Vec<String> = if keep_mods {
                    parts.iter().filter(|k| is_mod_key(k)).cloned().collect()
                } else {
                    vec![]
                };
                self.copy_item(target, focus_overlay, pressed_mods);
            }
            "ocr-text" => self.log("warn [Shortcuts] OCR (heist gems) is not supported on Linux."),
            _ => {}
        }
    }

    fn copy_item(&mut self, target: String, focus_overlay: bool, pressed_mods: Vec<String>) {
        let (Some(cb), Some(inj)) = (self.clipboard.clone(), self.injector.clone()) else {
            self.log("error [Shortcuts] Clipboard or virtual keyboard unavailable");
            return;
        };
        let position = self.x.pointer().unwrap_or((0, 0));
        let restore = self.restore_clipboard;
        let delay = Duration::from_millis(self.initial_delay);
        let tx = self.internal_tx.clone();
        let hub = self.hub.clone();
        // Upstream forces "Ctrl" (advanced mod descriptions) regardless of the game setting.
        let _ = &self.game_config.show_mods_key;
        tokio::task::spawn_blocking(move || {
            let press = || {
                let mods: Vec<Key> = if pressed_mods.iter().any(|m| m == "Ctrl") {
                    vec![]
                } else {
                    vec![Key::Phys(K::KEY_LEFTCTRL)]
                };
                for m in &mods {
                    inj.toggle(*m, true);
                }
                inj.tap(Key::Char('c'), &[]);
                std::thread::sleep(Duration::from_millis(10));
                for m in mods.iter().rev() {
                    inj.toggle(*m, false);
                }
            };
            match cb.read_item_text(delay, restore, press) {
                Some(text) => {
                    let _ = tx.send(Internal::ItemText { target, text, position, focus_overlay });
                }
                None => hub.log("warn [ClipboardPoller] No item text found."),
            }
        });
    }

    fn type_in_chat(&self, text: String, send: bool) {
        let (Some(cb), Some(inj)) = (self.clipboard.clone(), self.injector.clone()) else { return };
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let busy = self.busy.clone();
        let restore = self.restore_clipboard;
        tokio::task::spawn_blocking(move || {
            const LAST: &str = "@last";
            let ctrl = [Key::Phys(K::KEY_LEFTCTRL)];
            let (text, mode) = if let Some(rest) = text.strip_prefix(LAST) {
                (rest.strip_prefix(' ').unwrap_or(rest).to_string(), 1)
            } else if let Some(rest) = text.strip_suffix(LAST) {
                (rest.to_string(), 2)
            } else {
                (text, 0)
            };
            cb.with_text(&text, restore, || {
                match mode {
                    1 => inj.tap(Key::Phys(K::KEY_ENTER), &ctrl),
                    2 => {
                        inj.tap(Key::Phys(K::KEY_ENTER), &ctrl);
                        inj.tap(Key::Phys(K::KEY_HOME), &[]);
                        inj.tap(Key::Phys(K::KEY_HOME), &[]);
                        inj.tap(Key::Phys(K::KEY_DELETE), &[]);
                    }
                    _ => {
                        inj.tap(Key::Phys(K::KEY_ENTER), &[]);
                        if !text.starts_with(['#', '%', '@', '$', '&', '/']) {
                            inj.tap(Key::Char('a'), &ctrl);
                        }
                    }
                }
                inj.tap(Key::Char('v'), &ctrl);
                if send {
                    inj.tap(Key::Phys(K::KEY_ENTER), &[]);
                    inj.tap(Key::Phys(K::KEY_ENTER), &[]);
                    inj.tap(Key::Phys(K::KEY_UP), &[]);
                    inj.tap(Key::Phys(K::KEY_UP), &[]);
                    inj.tap(Key::Phys(K::KEY_ESC), &[]);
                }
            });
            busy.store(false, Ordering::SeqCst);
        });
    }

    fn stash_search(&mut self, text: String) {
        let (Some(cb), Some(inj)) = (self.clipboard.clone(), self.injector.clone()) else { return };
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        self.assert_game_active();
        let busy = self.busy.clone();
        let restore = self.restore_clipboard;
        let x = self.x.clone();
        tokio::task::spawn_blocking(move || {
            // Wayland focus changes are asynchronous: wait for the game to get it.
            for _ in 0..30 {
                if x.is_active() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let ctrl = [Key::Phys(K::KEY_LEFTCTRL)];
            cb.with_text(&text, restore, || {
                inj.tap(Key::Char('f'), &ctrl);
                inj.tap(Key::Char('v'), &ctrl);
                inj.tap(Key::Phys(K::KEY_ENTER), &[]);
            });
            busy.store(false, Ordering::SeqCst);
        });
    }

    fn inject(&self, f: impl FnOnce(&Injector) + Send + 'static) {
        if let Some(inj) = self.injector.clone() {
            tokio::task::spawn_blocking(move || f(&inj));
        }
    }

    // -------------------------------------------------------- overlay state

    fn set_game_active(&mut self, active: bool) {
        if self.game_active == active {
            return;
        }
        self.game_active = active;
        if active && self.interactable {
            self.interactable = false;
            self.cmd(OverlayCmd::Interactive(false));
        }
        self.hub.broadcast(
            "MAIN->OVERLAY::focus-change",
            json!({ "game": active, "overlay": self.interactable, "usingHotkey": self.overlay_key_used }),
        );
        self.overlay_key_used = false;
        self.sync_visibility();
    }

    fn assert_overlay_active(&mut self) {
        if self.interactable {
            return;
        }
        self.interactable = true;
        self.show_overlay();
        self.cmd(OverlayCmd::Interactive(true));
        self.set_game_active(false);
    }

    /// Make the overlay click-through and let the renderer hide its "hide-on-blur"
    /// widgets: once click-through, their close button can't be clicked anymore.
    fn release_overlay(&mut self) {
        self.interactable = false;
        self.tracker = None;
        self.cmd(OverlayCmd::Interactive(false));
        self.hub.broadcast(
            "MAIN->OVERLAY::focus-change",
            json!({ "game": self.game_active, "overlay": false, "usingHotkey": false }),
        );
        self.sync_visibility();
    }

    fn assert_game_active(&mut self) {
        if !self.interactable {
            return;
        }
        self.interactable = false;
        // Upstream stops tracking on mousedown, but clicks on our Wayland surface never
        // reach XWayland. Without this, closing with the hold key (Ctrl) still down
        // re-activates the overlay on the next pointer motion.
        self.tracker = None;
        self.cmd(OverlayCmd::Interactive(false));
        self.x.activate_game();
        self.set_game_active(true);
        self.sync_visibility();
    }

    fn toggle_active_state(&mut self) {
        self.overlay_key_used = true;
        if self.interactable {
            self.assert_game_active();
        } else {
            self.assert_overlay_active();
        }
    }

    fn sync_visibility(&mut self) {
        if !self.hide_on_blur {
            self.show_overlay();
            return;
        }
        if self.interactable || (self.should_show && self.game_active) {
            self.show_overlay();
        } else if self.window_visible {
            self.window_visible = false;
            self.cmd(OverlayCmd::Visible(false));
        }
    }

    fn show_overlay(&mut self) {
        if !self.window_visible {
            self.window_visible = true;
            self.cmd(OverlayCmd::Visible(true));
        }
    }

    // OverlayVisibility.ts
    fn make_visible(&mut self) {
        if self.overlay_visible && self.vis_timer.is_none() {
            return;
        }
        if self.vis_timer.take().is_none() {
            self.overlay_visible = true;
            self.hub.broadcast("MAIN->OVERLAY::visibility", json!({ "isVisible": true }));
        }
    }

    fn make_invisible(&mut self) {
        if !self.overlay_visible || self.vis_timer.is_some() {
            return;
        }
        self.vis_gen += 1;
        let generation = self.vis_gen;
        self.vis_timer = Some(generation);
        let delay = if self.interactable { 85 } else { 275 };
        let tx = self.internal_tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let _ = tx.send(Internal::VisTimer(generation));
        });
    }

    // WidgetAreaTracker.ts — everything in XWayland root coordinates
    fn start_tracking(&mut self, p: &Value) {
        let f = |v: &Value| v.as_f64().unwrap_or(0.0);
        let dpr = p["dpr"].as_f64().unwrap_or(1.0);
        let (ox, oy) = (self.bounds.x as f64, self.bounds.y as f64);
        self.tracker = Some(AreaTracker {
            hold_key: p["holdKey"].as_str().unwrap_or_default().to_string(),
            close_threshold: f(&p["closeThreshold"]) * dpr,
            from: (ox + f(&p["from"]["x"]) * dpr, oy + f(&p["from"]["y"]) * dpr),
            area: (
                ox + f(&p["area"]["x"]) * dpr,
                oy + f(&p["area"]["y"]) * dpr,
                f(&p["area"]["width"]) * dpr,
                f(&p["area"]["height"]) * dpr,
            ),
        });
    }

    fn track_motion(&mut self, x: f64, y: f64, mods: ModState) {
        let Some(t) = self.tracker.clone() else { return };
        let modifier = if mods.ctrl {
            "Ctrl"
        } else if mods.alt {
            "Alt"
        } else {
            ""
        };
        if !self.interactable && modifier != t.hold_key {
            if (x - t.from.0).hypot(y - t.from.1) > t.close_threshold {
                self.hub.broadcast("MAIN->OVERLAY::hide-exclusive-widget", Value::Null);
                self.tracker = None;
            }
        } else if inside(t.area, x, y) {
            self.assert_overlay_active();
        } else if self.interactable {
            self.tracker = None;
            self.assert_game_active();
        }
    }

    fn to_css(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - self.bounds.x as f64) / self.scale, (y - self.bounds.y as f64) / self.scale)
    }

    fn is_stash_area(&self, x: i32, y: i32) -> bool {
        let b = self.bounds;
        let sidebar = (b.height as f64 * 370.0 / 600.0).round() as i32;
        if x > b.x + sidebar {
            return false;
        }
        let (y, h) = (y as f64, b.height as f64);
        y > b.y as f64 + h * 154.0 / 1600.0 && y < b.y as f64 + h * 1192.0 / 1600.0
    }
}

fn inside(area: (f64, f64, f64, f64), x: f64, y: f64) -> bool {
    x > area.0 && x < area.0 + area.2 && y > area.1 && y < area.1 + area.3
}
