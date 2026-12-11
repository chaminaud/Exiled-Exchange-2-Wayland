//! Synthetic keyboard input through a uinput virtual keyboard.
//!
//! Works under every Wayland compositor (the compositor sees a real keyboard),
//! needs write access to /dev/uinput (udev `uaccess` rule, shipped in packaging/).

use crate::xwayland::XWayland;
use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Injector {
    dev: Mutex<VirtualDevice>,
    x: Arc<XWayland>,
}

/// A key to press: either physical (layout independent: Enter, Home, Ctrl...)
/// or a character resolved through the current keyboard layout (Ctrl+**A**).
#[derive(Debug, Clone, Copy)]
pub enum Key {
    Phys(KeyCode),
    Char(char),
}

impl Injector {
    pub fn new(x: Arc<XWayland>) -> Result<Injector> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for code in 1..=248u16 {
            keys.insert(KeyCode(code));
        }
        let dev = VirtualDevice::builder()
            .context("cannot open /dev/uinput (see packaging/60-ee2-uinput.rules)")?
            .name("Exiled Exchange 2 virtual keyboard")
            .with_keys(&keys)?
            .build()?;
        // Give the compositor time to pick up the new device.
        std::thread::sleep(Duration::from_millis(200));
        Ok(Injector { dev: Mutex::new(dev), x })
    }

    fn resolve(&self, k: Key) -> Option<KeyCode> {
        match k {
            Key::Phys(c) => Some(c),
            Key::Char(c) => {
                let keysym = c.to_ascii_lowercase() as u32; // Latin-1 keysyms == code points
                self.x.keysym_to_evdev(keysym).map(KeyCode)
            }
        }
    }

    pub fn toggle(&self, k: Key, down: bool) {
        let Some(code) = self.resolve(k) else {
            tracing::warn!("no key for {k:?} in the current layout");
            return;
        };
        let ev = InputEvent::new(EventType::KEY.0, code.code(), down as i32);
        let _ = self.dev.lock().unwrap().emit(&[ev]);
    }

    /// Press `mods` + `key`, release in reverse order.
    pub fn tap(&self, key: Key, mods: &[Key]) {
        for m in mods {
            self.toggle(*m, true);
        }
        self.toggle(key, true);
        self.toggle(key, false);
        for m in mods.iter().rev() {
            self.toggle(*m, false);
        }
        // let the game process each chord before the next one
        std::thread::sleep(Duration::from_millis(8));
    }
}
