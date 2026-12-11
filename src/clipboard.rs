//! Port of `shortcuts/HostClipboard.ts`.
//!
//! Uses the **X11** clipboard through XWayland: the game (Wine) is an X client,
//! and X11 lets us read it without having focus — unlike the Wayland clipboard
//! on GNOME. XWayland keeps it in sync with the Wayland clipboard.

use std::sync::mpsc;
use std::time::{Duration, Instant};

const POLL_DELAY: Duration = Duration::from_millis(48);
const POLL_LIMIT: Duration = Duration::from_millis(500);
/// PoE must read the clipboard within this time, then we restore it.
const RESTORE_AFTER: Duration = Duration::from_millis(120);

enum Cmd {
    Read(mpsc::Sender<String>),
    Write(String),
}

/// arboard's clipboard must stay alive to keep serving what we wrote,
/// so it lives on its own thread.
#[derive(Clone)]
pub struct Clipboard {
    tx: mpsc::Sender<Cmd>,
}

impl Clipboard {
    pub fn new() -> anyhow::Result<Clipboard> {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::Builder::new().name("clipboard".into()).spawn(move || {
            let mut cb = match arboard::Clipboard::new() {
                Ok(cb) => {
                    let _ = ready_tx.send(Ok(()));
                    cb
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            for cmd in rx {
                match cmd {
                    Cmd::Read(reply) => {
                        let _ = reply.send(cb.get_text().unwrap_or_default());
                    }
                    Cmd::Write(t) => {
                        let _ = cb.set_text(t);
                    }
                }
            }
        })?;
        ready_rx.recv()??;
        Ok(Clipboard { tx })
    }

    pub fn read(&self) -> String {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(Cmd::Read(tx));
        rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default()
    }

    pub fn write(&self, text: impl Into<String>) {
        let _ = self.tx.send(Cmd::Write(text.into()));
    }

    fn force_empty(&self) {
        // KDE's "prevent empty clipboard" + Proton 10 quirks: write a unique marker
        self.write(format!("__EE2_FORCE_EMPTY_{}", chrono::Utc::now().timestamp_millis()));
    }

    /// Blocking. Call `press_copy` to make the game copy the item, then poll.
    pub fn read_item_text(&self, initial_delay: Duration, restore: bool, press_copy: impl FnOnce()) -> Option<String> {
        let mut before = self.read();
        if is_poe_item(&before) {
            before.clear();
        }
        self.force_empty();
        press_copy();

        std::thread::sleep(initial_delay);
        let start = Instant::now();
        loop {
            let now = self.read();
            if is_poe_item(&now) {
                if restore {
                    self.write(before);
                }
                return Some(now);
            }
            if start.elapsed() >= POLL_LIMIT {
                if restore {
                    self.write(before);
                }
                return None;
            }
            std::thread::sleep(POLL_DELAY);
        }
    }

    /// Put `text` on the clipboard, run `paste`, then restore the old content.
    pub fn with_text(&self, text: &str, restore: bool, paste: impl FnOnce()) {
        let saved = self.read();
        self.write(text);
        std::thread::sleep(Duration::from_millis(20));
        paste();
        if restore {
            std::thread::sleep(RESTORE_AFTER);
            self.write(saved);
        }
    }
}

const LANGUAGE_DETECTOR: &[(&str, &str)] = &[
    ("Item Class: ", "Rarity: "),
    ("Класс предмета: ", "Редкость: "),
    ("Classe d'objet: ", "Rareté: "),
    ("Gegenstandsklasse: ", "Seltenheit: "),
    ("Classe do Item: ", "Raridade: "),
    ("Clase de objeto: ", "Rareza: "),
    ("ชนิดไอเทม: ", "Rarity: "),
    ("아이템 종류: ", "아이템 희귀도: "),
    ("物品種類: ", "稀有度: "),
    ("物品类别: ", "Rarity: "),
    ("アイテムクラス: ", "レアリティ: "),
];

pub fn is_poe_item(text: &str) -> bool {
    LANGUAGE_DETECTOR.iter().any(|(a, b)| text.starts_with(a) || text.starts_with(b))
}

#[cfg(test)]
mod tests {
    #[test]
    fn detects_items() {
        assert!(super::is_poe_item("Item Class: Rings\nRarity: Rare"));
        assert!(super::is_poe_item("Classe d'objet: Anneaux"));
        assert!(!super::is_poe_item("hello"));
    }
}
