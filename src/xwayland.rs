//! Game-side integration through XWayland.
//!
//! Path of Exile 2 runs through Proton/Wine as an **X11 client** (XWayland),
//! on KDE, GNOME and wlroots alike. That gives us, without any compositor
//! specific API:
//!  - game focus + geometry  (`_NET_ACTIVE_WINDOW`, set by KWin/Mutter for X clients)
//!  - hotkeys                (`XGrabKey`, active only while an X window — the game — has focus)
//!  - raw key / pointer events while the game is focused (XInput2 raw events)
//!  - the keyboard layout    (to turn "Ctrl+A" into the right physical key on AZERTY etc.)
//!
//! A game running as a native Wayland client (PROTON_ENABLE_WAYLAND=1) needs
//! a compositor backend instead (KWin script / GNOME extension) — not done yet.

use crate::keys::Hotkey;
use anyhow::{Context, Result};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::CURRENT_TIME;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ModState {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Debug, Clone)]
pub enum XEvent {
    /// Game window found for the first time (or again after a restart).
    Attached,
    ActiveChanged(bool),
    Bounds(Rect),
    Hotkey(usize),
    /// `key` is an evdev code.
    RawKey { key: u16, pressed: bool, mods: ModState },
    Motion { x: i32, y: i32, mods: ModState },
    Button { x: i32, y: i32, button: u32, mods: ModState },
}

struct Atoms {
    net_active_window: Atom,
    net_wm_name: Atom,
    utf8_string: Atom,
}

#[derive(Default)]
struct State {
    title: String,
    hotkeys: Vec<Hotkey>,
    grabs_active: bool,
    game: Option<Window>,
    active: bool,
    bounds: Rect,
    mods: ModState,
}

pub struct XWayland {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    state: Mutex<State>,
    tx: UnboundedSender<XEvent>,
}

// evdev codes of modifier keys
const LCTRL: u16 = 29;
const RCTRL: u16 = 97;
const LSHIFT: u16 = 42;
const RSHIFT: u16 = 54;
const LALT: u16 = 56;
const RALT: u16 = 100;

impl XWayland {
    pub fn start(tx: UnboundedSender<XEvent>) -> Result<Arc<XWayland>> {
        let (conn, screen) = x11rb::connect(None).context("no X11 display (is XWayland running? DISPLAY unset?)")?;
        let root = conn.setup().roots[screen].root;
        let intern = |name: &[u8]| -> Result<Atom> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
        let atoms = Atoms {
            net_active_window: intern(b"_NET_ACTIVE_WINDOW")?,
            net_wm_name: intern(b"_NET_WM_NAME")?,
            utf8_string: intern(b"UTF8_STRING")?,
        };
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;

        conn.xinput_xi_query_version(2, 2)?.reply().context("XInput2 missing")?;
        let mask = XIEventMask::RAW_KEY_PRESS
            | XIEventMask::RAW_KEY_RELEASE
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_MOTION;
        conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask { deviceid: 1 /* XIAllMasterDevices */, mask: vec![mask] }],
        )?;
        conn.flush()?;

        let this = Arc::new(XWayland { conn, root, atoms, state: Mutex::new(State::default()), tx });
        let worker = this.clone();
        std::thread::Builder::new().name("xwayland".into()).spawn(move || {
            if let Err(e) = worker.event_loop() {
                tracing::error!("xwayland event loop stopped: {e:#}");
            }
        })?;
        Ok(this)
    }

    pub fn set_title(&self, title: &str) {
        let changed = {
            let mut st = self.state.lock().unwrap();
            let changed = st.title != title;
            st.title = title.to_string();
            changed
        };
        if changed {
            let _ = self.check_active_window();
        }
    }

    /// Hotkeys are only grabbed while the game is the focused window.
    pub fn set_hotkeys(&self, hotkeys: Vec<Hotkey>) {
        let mut st = self.state.lock().unwrap();
        if st.grabs_active {
            self.ungrab_all(&st);
        }
        st.hotkeys = hotkeys;
        if st.active {
            self.grab_all(&mut st);
        }
        let _ = self.conn.flush();
    }

    pub fn is_active(&self) -> bool {
        self.state.lock().unwrap().active
    }

    pub fn pointer(&self) -> Option<(i32, i32)> {
        let r = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some((r.root_x as i32, r.root_y as i32))
    }

    /// Ask the window manager to give focus back to the game.
    pub fn activate_game(&self) {
        let Some(game) = self.state.lock().unwrap().game else { return };
        let ev = ClientMessageEvent::new(32, game, self.atoms.net_active_window, [2u32 /* pager */, CURRENT_TIME, 0, 0, 0]);
        let _ = self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ev,
        );
        let _ = self.conn.flush();
    }

    /// Physical key (evdev code) that produces `keysym` without modifiers in the
    /// current layout, e.g. 'a' -> KEY_Q on AZERTY.
    pub fn keysym_to_evdev(&self, keysym: u32) -> Option<u16> {
        let setup = self.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let map = self.conn.get_keyboard_mapping(min, max - min + 1).ok()?.reply().ok()?;
        let per = map.keysyms_per_keycode as usize;
        for col in 0..per.min(2) {
            for (i, syms) in map.keysyms.chunks(per).enumerate() {
                if syms.get(col) == Some(&keysym) {
                    return Some((min as u16 + i as u16).saturating_sub(8));
                }
            }
        }
        None
    }

    // ------------------------------------------------------------ internals

    fn grab_all(&self, st: &mut State) {
        // also grab with CapsLock / NumLock on, or hotkeys break when they are enabled
        let locks = [ModMask::from(0u16), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2];
        for hk in &st.hotkeys {
            let Some(key) = hk.key else { continue };
            let mut m = ModMask::from(0u16);
            if hk.mods.ctrl { m |= ModMask::CONTROL; }
            if hk.mods.shift { m |= ModMask::SHIFT; }
            if hk.mods.alt { m |= ModMask::M1; }
            for l in locks {
                let _ = self.conn.grab_key(false, self.root, m | l, (key.code() + 8) as u8, GrabMode::ASYNC, GrabMode::ASYNC);
            }
        }
        st.grabs_active = true;
    }

    fn ungrab_all(&self, _st: &State) {
        let _ = self.conn.ungrab_key(Grab::ANY, self.root, ModMask::ANY);
    }

    fn set_active(&self, active: bool) {
        let mut st = self.state.lock().unwrap();
        if st.active == active {
            return;
        }
        st.active = active;
        if active {
            self.grab_all(&mut st);
        } else {
            self.ungrab_all(&st);
            st.grabs_active = false;
        }
        let _ = self.conn.flush();
        drop(st);
        let _ = self.tx.send(XEvent::ActiveChanged(active));
    }

    fn window_title(&self, win: Window) -> Option<String> {
        let r = self.conn.get_property(false, win, self.atoms.net_wm_name, self.atoms.utf8_string, 0, 256).ok()?.reply().ok()?;
        if !r.value.is_empty() {
            return Some(String::from_utf8_lossy(&r.value).into_owned());
        }
        let r = self.conn.get_property(false, win, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256).ok()?.reply().ok()?;
        Some(String::from_utf8_lossy(&r.value).into_owned())
    }

    fn window_bounds(&self, win: Window) -> Option<Rect> {
        let g = self.conn.get_geometry(win).ok()?.reply().ok()?;
        let t = self.conn.translate_coordinates(win, self.root, 0, 0).ok()?.reply().ok()?;
        Some(Rect { x: t.dst_x as i32, y: t.dst_y as i32, width: g.width as i32, height: g.height as i32 })
    }

    fn check_active_window(&self) -> Result<()> {
        let r = self.conn.get_property(false, self.root, self.atoms.net_active_window, AtomEnum::WINDOW, 0, 1)?.reply()?;
        let win = r.value32().and_then(|mut v| v.next()).unwrap_or(0);
        if win != 0 {
            // Wine may set the title after the window got focus: watch it.
            self.conn.change_window_attributes(
                win,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
            )?;
        }
        let title = self.state.lock().unwrap().title.clone();
        let is_game = win != 0 && !title.is_empty() && self.window_title(win).as_deref() == Some(title.as_str());

        if is_game {
            let (changed, first) = {
                let mut st = self.state.lock().unwrap();
                let changed = st.game != Some(win);
                let first = st.game.is_none();
                st.game = Some(win);
                (changed, first)
            };
            if changed {
                tracing::debug!("game window 0x{win:x}");
                self.update_bounds(win);
            }
            // Wine may recreate its window: only announce the game once per launch.
            if first {
                let _ = self.tx.send(XEvent::Attached);
            }
        }
        self.set_active(is_game);
        Ok(())
    }

    fn update_bounds(&self, win: Window) {
        if let Some(b) = self.window_bounds(win) {
            let mut st = self.state.lock().unwrap();
            if st.bounds != b {
                st.bounds = b;
                let _ = self.tx.send(XEvent::Bounds(b));
            }
        }
    }

    fn track_mod(&self, key: u16, pressed: bool) -> ModState {
        let mut st = self.state.lock().unwrap();
        match key {
            LCTRL | RCTRL => st.mods.ctrl = pressed,
            LSHIFT | RSHIFT => st.mods.shift = pressed,
            LALT | RALT => st.mods.alt = pressed,
            _ => {}
        }
        st.mods
    }

    fn event_loop(&self) -> Result<()> {
        self.check_active_window()?;
        self.conn.flush()?;
        loop {
            let mut ev = Some(self.conn.wait_for_event()?);
            let mut moved = false;
            // Drain the queue so a 1000 Hz mouse costs one pointer query per batch.
            while let Some(e) = ev {
                match e {
                    Event::PropertyNotify(p) if p.atom == self.atoms.net_active_window => {
                        self.check_active_window()?;
                    }
                    Event::PropertyNotify(p) if p.atom == self.atoms.net_wm_name || p.atom == u32::from(AtomEnum::WM_NAME) => {
                        self.check_active_window()?;
                    }
                    Event::ConfigureNotify(c) => {
                        if self.state.lock().unwrap().game == Some(c.window) {
                            self.update_bounds(c.window);
                        }
                    }
                    Event::DestroyNotify(d) => {
                        let mut st = self.state.lock().unwrap();
                        if st.game == Some(d.window) {
                            st.game = None;
                        }
                    }
                    Event::KeyPress(k) => {
                        // A passive grab became active: release it right away so the
                        // keys we inject next (Ctrl+C...) reach the game, not us.
                        let _ = self.conn.ungrab_keyboard(CURRENT_TIME);
                        let _ = self.conn.flush();
                        let code = k.detail as u16 - 8;
                        let state = u16::from(k.state);
                        let ctrl = state & u16::from(ModMask::CONTROL) != 0;
                        let shift = state & u16::from(ModMask::SHIFT) != 0;
                        let alt = state & u16::from(ModMask::M1) != 0;
                        let idx = {
                            let st = self.state.lock().unwrap();
                            st.hotkeys.iter().position(|h| {
                                h.key.map(|k| k.code()) == Some(code)
                                    && h.mods.ctrl == ctrl
                                    && h.mods.shift == shift
                                    && h.mods.alt == alt
                            })
                        };
                        if let Some(i) = idx {
                            let _ = self.tx.send(XEvent::Hotkey(i));
                        }
                    }
                    Event::XinputRawKeyPress(k) => {
                        let key = (k.detail as u16).saturating_sub(8);
                        let mods = self.track_mod(key, true);
                        let _ = self.tx.send(XEvent::RawKey { key, pressed: true, mods });
                    }
                    Event::XinputRawKeyRelease(k) => {
                        let key = (k.detail as u16).saturating_sub(8);
                        let mods = self.track_mod(key, false);
                        let _ = self.tx.send(XEvent::RawKey { key, pressed: false, mods });
                    }
                    Event::XinputRawMotion(_) => moved = true,
                    Event::XinputRawButtonPress(b) => {
                        if let Some((x, y)) = self.pointer() {
                            let mods = self.state.lock().unwrap().mods;
                            let _ = self.tx.send(XEvent::Button { x, y, button: b.detail, mods });
                        }
                    }
                    _ => {}
                }
                ev = self.conn.poll_for_event()?;
            }
            if moved {
                if let Some((x, y)) = self.pointer() {
                    let mods = self.state.lock().unwrap().mods;
                    let _ = self.tx.send(XEvent::Motion { x, y, mods });
                }
            }
        }
    }
}
