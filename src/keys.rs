//! Key names as stored in EE2's config ("Ctrl + Shift + D", "F5", "Space"...).
//!
//! Names come from the browser `KeyboardEvent.code` (physical key position,
//! US-QWERTY naming), so they map 1:1 to Linux evdev scancodes.
//! X11 keycodes under XWayland are `evdev + 8`.

use evdev::KeyCode as K;

pub fn name_to_evdev(name: &str) -> Option<K> {
    Some(match name {
        "Backspace" => K::KEY_BACKSPACE,
        "Tab" => K::KEY_TAB,
        "Enter" => K::KEY_ENTER,
        "Shift" => K::KEY_LEFTSHIFT,
        "Ctrl" => K::KEY_LEFTCTRL,
        "Alt" => K::KEY_LEFTALT,
        "CapsLock" => K::KEY_CAPSLOCK,
        "Escape" => K::KEY_ESC,
        "Space" => K::KEY_SPACE,
        "PageUp" => K::KEY_PAGEUP,
        "PageDown" => K::KEY_PAGEDOWN,
        "End" => K::KEY_END,
        "Home" => K::KEY_HOME,
        "ArrowLeft" => K::KEY_LEFT,
        "ArrowUp" => K::KEY_UP,
        "ArrowRight" => K::KEY_RIGHT,
        "ArrowDown" => K::KEY_DOWN,
        "Insert" => K::KEY_INSERT,
        "Delete" => K::KEY_DELETE,
        "0" => K::KEY_0,
        "1" => K::KEY_1,
        "2" => K::KEY_2,
        "3" => K::KEY_3,
        "4" => K::KEY_4,
        "5" => K::KEY_5,
        "6" => K::KEY_6,
        "7" => K::KEY_7,
        "8" => K::KEY_8,
        "9" => K::KEY_9,
        "A" => K::KEY_A,
        "B" => K::KEY_B,
        "C" => K::KEY_C,
        "D" => K::KEY_D,
        "E" => K::KEY_E,
        "F" => K::KEY_F,
        "G" => K::KEY_G,
        "H" => K::KEY_H,
        "I" => K::KEY_I,
        "J" => K::KEY_J,
        "K" => K::KEY_K,
        "L" => K::KEY_L,
        "M" => K::KEY_M,
        "N" => K::KEY_N,
        "O" => K::KEY_O,
        "P" => K::KEY_P,
        "Q" => K::KEY_Q,
        "R" => K::KEY_R,
        "S" => K::KEY_S,
        "T" => K::KEY_T,
        "U" => K::KEY_U,
        "V" => K::KEY_V,
        "W" => K::KEY_W,
        "X" => K::KEY_X,
        "Y" => K::KEY_Y,
        "Z" => K::KEY_Z,
        "Numpad0" => K::KEY_KP0,
        "Numpad1" => K::KEY_KP1,
        "Numpad2" => K::KEY_KP2,
        "Numpad3" => K::KEY_KP3,
        "Numpad4" => K::KEY_KP4,
        "Numpad5" => K::KEY_KP5,
        "Numpad6" => K::KEY_KP6,
        "Numpad7" => K::KEY_KP7,
        "Numpad8" => K::KEY_KP8,
        "Numpad9" => K::KEY_KP9,
        "NumpadMultiply" => K::KEY_KPASTERISK,
        "NumpadAdd" => K::KEY_KPPLUS,
        "NumpadSubtract" => K::KEY_KPMINUS,
        "NumpadDecimal" => K::KEY_KPDOT,
        "NumpadDivide" => K::KEY_KPSLASH,
        "F1" => K::KEY_F1,
        "F2" => K::KEY_F2,
        "F3" => K::KEY_F3,
        "F4" => K::KEY_F4,
        "F5" => K::KEY_F5,
        "F6" => K::KEY_F6,
        "F7" => K::KEY_F7,
        "F8" => K::KEY_F8,
        "F9" => K::KEY_F9,
        "F10" => K::KEY_F10,
        "F11" => K::KEY_F11,
        "F12" => K::KEY_F12,
        "F13" => K::KEY_F13,
        "F14" => K::KEY_F14,
        "F15" => K::KEY_F15,
        "F16" => K::KEY_F16,
        "F17" => K::KEY_F17,
        "F18" => K::KEY_F18,
        "F19" => K::KEY_F19,
        "F20" => K::KEY_F20,
        "F21" => K::KEY_F21,
        "F22" => K::KEY_F22,
        "F23" => K::KEY_F23,
        "F24" => K::KEY_F24,
        "Semicolon" => K::KEY_SEMICOLON,
        "Equal" => K::KEY_EQUAL,
        "Comma" => K::KEY_COMMA,
        "Minus" => K::KEY_MINUS,
        "Period" => K::KEY_DOT,
        "Slash" => K::KEY_SLASH,
        "Backquote" => K::KEY_GRAVE,
        "BracketLeft" => K::KEY_LEFTBRACE,
        "Backslash" => K::KEY_BACKSLASH,
        "BracketRight" => K::KEY_RIGHTBRACE,
        "Quote" => K::KEY_APOSTROPHE,
        _ => return None,
    })
}

/// Windows virtual-key codes, used by `poe2_production_Config.ini`.
pub fn vk_to_name(vk: u32) -> Option<&'static str> {
    Some(match vk {
        8 => "Backspace",
        9 => "Tab",
        13 => "Enter",
        16 => "Shift",
        17 => "Ctrl",
        18 => "Alt",
        20 => "CapsLock",
        27 => "Escape",
        32 => "Space",
        33 => "PageUp",
        34 => "PageDown",
        35 => "End",
        36 => "Home",
        37 => "ArrowLeft",
        38 => "ArrowUp",
        39 => "ArrowRight",
        40 => "ArrowDown",
        45 => "Insert",
        46 => "Delete",
        48..=57 => ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"][(vk - 48) as usize],
        65..=90 => [
            "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q",
            "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
        ][(vk - 65) as usize],
        112..=135 => [
            "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13",
            "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
        ][(vk - 112) as usize],
        186 => "Semicolon",
        187 => "Equal",
        188 => "Comma",
        189 => "Minus",
        190 => "Period",
        191 => "Slash",
        192 => "Backquote",
        219 => "BracketLeft",
        220 => "Backslash",
        221 => "BracketRight",
        222 => "Quote",
        _ => return None,
    })
}

const ALL_NAMES: &[&str] = &[
    "Backspace", "Tab", "Enter", "Shift", "Ctrl", "Alt", "CapsLock", "Escape", "Space", "PageUp",
    "PageDown", "End", "Home", "ArrowLeft", "ArrowUp", "ArrowRight", "ArrowDown", "Insert", "Delete",
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "A", "B", "C", "D", "E", "F", "G", "H", "I",
    "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "Numpad0",
    "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7", "Numpad8",
    "Numpad9", "NumpadMultiply", "NumpadAdd", "NumpadSubtract", "NumpadDecimal", "NumpadDivide",
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24", "Semicolon", "Equal", "Comma",
    "Minus", "Period", "Slash", "Backquote", "BracketLeft", "Backslash", "BracketRight", "Quote",
];

pub fn evdev_to_name(code: u16) -> Option<&'static str> {
    match code {
        97 => return Some("Ctrl"),
        54 => return Some("Shift"),
        100 => return Some("Alt"),
        _ => {}
    }
    ALL_NAMES.iter().copied().find(|n| name_to_evdev(n).map(|k| k.code()) == Some(code))
}

pub fn is_mod_key(k: &str) -> bool {
    matches!(k, "Ctrl" | "Shift" | "Alt")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A parsed hotkey: modifiers + one main key (physical evdev code).
/// A modifier-only hotkey (e.g. "Alt") has `key == None`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub mods: Mods,
    pub key: Option<K>,
}

impl Hotkey {
    pub fn parse(s: &str) -> Option<Hotkey> {
        let mut mods = Mods::default();
        let mut key = None;
        for part in s.split(" + ") {
            match part {
                "Ctrl" => mods.ctrl = true,
                "Shift" => mods.shift = true,
                "Alt" => mods.alt = true,
                other => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(name_to_evdev(other)?);
                }
            }
        }
        Some(Hotkey { mods, key })
    }
}

/// Same output as `hotkeyToString` in ipc/KeyToCode.ts.
pub fn hotkey_to_string(keys: &[&str], mut ctrl: bool, mut shift: bool, mut alt: bool) -> String {
    ctrl |= keys.contains(&"Ctrl");
    shift |= keys.contains(&"Shift");
    alt |= keys.contains(&"Alt");
    let rest: Vec<&str> = keys.iter().copied().filter(|k| !is_mod_key(k)).collect();
    let m = match (ctrl, shift, alt) {
        (true, true, true) => "Ctrl + Shift + Alt",
        (false, true, true) => "Shift + Alt",
        (true, true, false) => "Ctrl + Shift",
        (true, false, true) => "Ctrl + Alt",
        (false, false, true) => "Alt",
        (true, false, false) => "Ctrl",
        (false, true, false) => "Shift",
        _ => "",
    };
    let joined = rest.join(" + ");
    if !m.is_empty() && !rest.is_empty() {
        format!("{m} + {joined}")
    } else if !joined.is_empty() {
        joined
    } else {
        m.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hotkeys() {
        let h = Hotkey::parse("Ctrl + Shift + D").unwrap();
        assert!(h.mods.ctrl && h.mods.shift && !h.mods.alt);
        assert_eq!(h.key, Some(K::KEY_D));
        assert_eq!(Hotkey::parse("Alt").unwrap().key, None);
        assert!(Hotkey::parse("Ctrl + Nope").is_none());
    }

    #[test]
    fn to_string() {
        assert_eq!(hotkey_to_string(&["D"], true, false, true), "Ctrl + Alt + D");
        assert_eq!(hotkey_to_string(&["Ctrl"], false, false, false), "Ctrl");
        assert_eq!(vk_to_name(68), Some("D"));
        assert_eq!(evdev_to_name(K::KEY_D.code()), Some("D"));
    }
}
