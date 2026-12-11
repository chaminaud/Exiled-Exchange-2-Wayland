//! Connected renderer clients + event routing.
//! Mirrors `main/src/server.ts` (sendEventTo / onEventAnyClient) and `RemoteLogger.ts`.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub struct ClientEvent {
    pub name: String,
    pub payload: Value,
}

#[derive(Debug, Clone, Copy)]
pub enum Target {
    LastActive,
    Broadcast,
}

pub struct Hub {
    clients: Mutex<HashMap<u64, mpsc::UnboundedSender<String>>>,
    next_id: AtomicU64,
    last_active: AtomicU64,
    history: Mutex<String>,
    incoming: mpsc::UnboundedSender<ClientEvent>,
}

impl Hub {
    pub fn new(incoming: mpsc::UnboundedSender<ClientEvent>) -> Hub {
        Hub {
            clients: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            last_active: AtomicU64::new(0),
            history: Mutex::new(String::new()),
            incoming,
        }
    }

    pub fn connect(&self, tx: mpsc::UnboundedSender<String>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.clients.lock().unwrap().insert(id, tx);
        self.last_active.store(id, Ordering::Relaxed);
        let history = self.history.lock().unwrap().clone();
        self.send(
            Target::LastActive,
            "MAIN->CLIENT::log-entry",
            json!({ "message": history }),
        );
        id
    }

    pub fn disconnect(&self, id: u64) {
        let mut clients = self.clients.lock().unwrap();
        clients.remove(&id);
        if clients.len() == 1 {
            let only = *clients.keys().next().unwrap();
            self.last_active.store(only, Ordering::Relaxed);
            drop(clients);
            self.dispatch(ClientEvent {
                name: "CLIENT->MAIN::used-recently".into(),
                payload: json!({ "isOverlay": true }),
            });
        }
    }

    /// A raw text frame received from client `id`.
    pub fn on_message(&self, id: u64, text: &str) {
        let Ok(mut v) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let name = v["name"].as_str().unwrap_or_default().to_string();
        if name == "CLIENT->MAIN::used-recently" {
            self.last_active.store(id, Ordering::Relaxed);
        }
        let payload = v["payload"].take();
        self.dispatch(ClientEvent { name, payload });
    }

    fn dispatch(&self, ev: ClientEvent) {
        let _ = self.incoming.send(ev);
    }

    pub fn send(&self, target: Target, name: &str, payload: Value) {
        let msg = json!({ "name": name, "payload": payload }).to_string();
        let clients = self.clients.lock().unwrap();
        match target {
            Target::Broadcast => {
                for tx in clients.values() {
                    let _ = tx.send(msg.clone());
                }
            }
            Target::LastActive => {
                let id = self.last_active.load(Ordering::Relaxed);
                if let Some(tx) = clients.get(&id) {
                    let _ = tx.send(msg);
                }
            }
        }
    }

    pub fn broadcast(&self, name: &str, payload: Value) {
        self.send(Target::Broadcast, name, payload)
    }

    /// Same format as RemoteLogger: "[HH:MM:SS] level [Module] text\n".
    pub fn log(&self, message: impl AsRef<str>) {
        let message = message.as_ref();
        tracing::info!("{message}");
        let line = format!("[{}] {}\n", local_time(), message);
        self.history.lock().unwrap().push_str(&line);
        self.broadcast("MAIN->CLIENT::log-entry", json!({ "message": line }));
    }
}

fn local_time() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}
