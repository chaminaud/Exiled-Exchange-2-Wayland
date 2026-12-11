//! Exiled Exchange 2 — Wayland-native host for the EE2 Vue renderer.

mod clipboard;
mod config_store;
mod controller;
mod game_files;
mod hub;
mod icon;
mod input;
mod keys;
#[cfg(feature = "overlay")]
mod overlay;
mod paths;
mod server;
mod tray;
mod xwayland;

use anyhow::{Context, Result};
use std::net::SocketAddr;
use std::sync::Arc;

struct Args {
    no_overlay: bool,
    debug: bool,
    listen: SocketAddr,
}

fn parse_args() -> Args {
    let mut args = Args { no_overlay: false, debug: false, listen: "127.0.0.1:0".parse().unwrap() };
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--no-overlay" => args.no_overlay = true,
            "--debug" => args.debug = true,
            s if s.starts_with("--listen=") => {
                let v = &s["--listen=".len()..];
                let (host, port) = v.split_once(':').unwrap_or((v, "0"));
                let host = if host.is_empty() { "127.0.0.1" } else { host };
                if let Ok(addr) = format!("{host}:{port}").parse() {
                    args.listen = addr;
                }
            }
            "--help" | "-h" => {
                println!("ee2 [--no-overlay] [--debug] [--listen=[host][:port]]");
                std::process::exit(0);
            }
            _ => {}
        }
    }
    if cfg!(not(feature = "overlay")) {
        args.no_overlay = true;
    }
    args
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "ee2=info".into()),
        )
        .init();
    let args = parse_args();
    let rt = tokio::runtime::Runtime::new()?;

    let (client_tx, client_rx) = tokio::sync::mpsc::unbounded_channel();
    let (x_tx, x_rx) = tokio::sync::mpsc::unbounded_channel();
    let (ui_tx, ui_rx) = tokio::sync::mpsc::unbounded_channel();
    let (overlay_tx, overlay_rx) = async_channel::unbounded();

    let hub = Arc::new(hub::Hub::new(client_tx));
    let config = Arc::new(config_store::ConfigStore::new(false));

    let port = rt.block_on(async {
        let renderer = paths::renderer_dir();
        if renderer.is_none() {
            tracing::warn!("renderer not found: build it with scripts/build-renderer.sh or set EE2_RENDERER_DIR");
        }
        let http = reqwest::Client::builder()
            .cookie_store(true)
            .user_agent(server::user_agent())
            .build()?;
        let state = Arc::new(server::AppState {
            hub: hub.clone(),
            config: config.clone(),
            http,
            uploads: paths::apt_data().join("files"),
        });
        server::start(state, renderer, args.listen).await
    })?;
    tracing::info!("listening on http://localhost:{port}");

    let x = xwayland::XWayland::start(x_tx).context("XWayland connection")?;
    tracing::info!(
        "keyboard layout check: 'a' -> evdev {:?}, 'c' -> {:?} (QWERTY: 30, 46)",
        x.keysym_to_evdev('a' as u32),
        x.keysym_to_evdev('c' as u32)
    );
    let injector = match input::Injector::new(x.clone()) {
        Ok(i) => Some(Arc::new(i)),
        Err(e) => {
            hub.log(format!("error [Input] {e:#}"));
            None
        }
    };
    let clipboard = match clipboard::Clipboard::new() {
        Ok(c) => Some(c),
        Err(e) => {
            hub.log(format!("error [Clipboard] {e:#}"));
            None
        }
    };
    hub.log(format!(
        "info Linux {} / Wayland host v{} (renderer v{})",
        std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim(),
        env!("CARGO_PKG_VERSION"),
        server::UPSTREAM_VERSION
    ));

    let overlay = (!args.no_overlay).then_some(overlay_tx.clone());
    let (ctl, internal_rx) = controller::Controller::new(hub.clone(), config, x, injector, clipboard, overlay);

    rt.spawn({
        let ui_tx = ui_tx.clone();
        async move {
            use ksni::TrayMethods;
            if let Err(e) = (tray::Tray { port, ui_tx }).spawn().await {
                tracing::warn!("tray unavailable: {e}");
            }
        }
    });

    let url = format!("http://127.0.0.1:{port}/index.html");
    if args.no_overlay {
        hub.log(format!("info Open {url} in a browser (or use the tray menu)"));
        rt.block_on(ctl.run(internal_rx, client_rx, x_rx, ui_rx));
        return Ok(());
    }

    let ctl_task = rt.spawn(ctl.run(internal_rx, client_rx, x_rx, ui_rx));
    let _ = overlay_tx.try_send(controller::OverlayCmd::Load(url));

    #[cfg(feature = "overlay")]
    overlay::run(overlay_rx, ui_tx, args.debug)?;
    #[cfg(not(feature = "overlay"))]
    drop(overlay_rx);

    ctl_task.abort();
    rt.shutdown_timeout(std::time::Duration::from_millis(200));
    Ok(())
}
