//! The overlay window: GTK4 + WebKitGTK 6, placed with wlr-layer-shell
//! (KDE Plasma, Hyprland, Sway, ...). Transparent and click-through while
//! the game has focus; takes keyboard + pointer when made interactive.

use crate::controller::{OverlayCmd, UiEvent};
use crate::keys::{evdev_to_name, is_mod_key};
use crate::xwayland::Rect;
use gtk4::prelude::*;
use gtk4::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tokio::sync::mpsc::UnboundedSender;
use webkit6::prelude::*;

pub fn run(
    cmd_rx: async_channel::Receiver<OverlayCmd>,
    ui_tx: UnboundedSender<UiEvent>,
    debug: bool,
) -> anyhow::Result<()> {
    gtk4::init()?;
    let display = gdk::Display::default().ok_or_else(|| anyhow::anyhow!("no display"))?;

    let css = gtk4::CssProvider::new();
    css.load_from_string("window, window.background { background: transparent; box-shadow: none; }");
    gtk4::style_context_add_provider_for_display(&display, &css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);

    let window = gtk4::Window::new();
    window.set_title(Some("Exiled Exchange 2"));
    window.set_decorated(false);

    let layer_shell = gtk4_layer_shell::is_supported();
    if layer_shell {
        window.init_layer_shell();
        window.set_namespace(Some("exiled-exchange-2"));
        window.set_layer(Layer::Overlay);
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::None);
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(e, true);
        }
    } else {
        // GNOME (Mutter) has no layer-shell: a Shell extension is required to keep
        // the overlay above the game. Until then: plain fullscreen window.
        tracing::warn!("wlr-layer-shell not supported by this compositor: overlay can't stay on top");
        window.fullscreen();
    }

    let webview = webkit6::WebView::new();
    webview.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
    if let Some(settings) = WebViewExt::settings(&webview) {
        // The renderer enables its overlay features when the UA contains "Electron".
        let ua = format!(
            "{} Electron/40.0.0 ExiledExchange2-Wayland",
            settings.user_agent().unwrap_or_default()
        );
        settings.set_user_agent(Some(&ua));
        settings.set_enable_developer_extras(debug);
        settings.set_javascript_can_access_clipboard(true);
        settings.set_javascript_can_open_windows_automatically(true);
    }
    window.set_child(Some(&webview));

    // window.open() / target="_blank" (Trade, wiki, poe2db...): open in the default
    // browser, like Electron's setWindowOpenHandler + shell.openExternal upstream.
    {
        let tx = ui_tx.clone();
        let display = display.clone();
        webview.connect_create(move |_, action| {
            if let Some(uri) = action.request().and_then(|r| r.uri()) {
                if uri.starts_with("https://") || uri.starts_with("http://") {
                    // The launch context carries an xdg-activation token so the
                    // compositor lets the browser come to the front.
                    let ctx = display.app_launch_context();
                    if let Err(e) = gtk4::gio::AppInfo::launch_default_for_uri(&uri, Some(&ctx)) {
                        tracing::error!("cannot open {uri}: {e}");
                    }
                    // release the keyboard so the browser can take focus
                    let _ = tx.send(UiEvent::ExternalOpened);
                }
            }
            None
        });
    }

    let interactive = Rc::new(Cell::new(false));
    let overlay_key = Rc::new(RefCell::new(String::from("Shift + Space")));

    // click-through as soon as the surface exists
    {
        let interactive = interactive.clone();
        window.connect_map(move |w| apply_input(w, interactive.get()));
    }

    // Escape / Ctrl+W / overlay key while the overlay has keyboard focus
    // (same as `handleExtraCommands` in upstream OverlayWindow.ts).
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    {
        let tx = ui_tx.clone();
        let overlay_key = overlay_key.clone();
        keys.connect_key_pressed(move |_, _keyval, keycode, state| {
            let Some(name) = evdev_to_name(keycode.saturating_sub(8) as u16) else {
                return glib::Propagation::Proceed;
            };
            if is_mod_key(name) {
                return glib::Propagation::Proceed;
            }
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
            let alt = state.contains(gdk::ModifierType::ALT_MASK);
            let code = match (ctrl, shift, alt) {
                (_, true, true) => format!("Shift + Alt + {name}"),
                (true, true, false) => format!("Ctrl + Shift + {name}"),
                (true, false, true) => format!("Ctrl + Alt + {name}"),
                (false, false, true) => format!("Alt + {name}"),
                (true, false, false) => format!("Ctrl + {name}"),
                (false, true, false) => format!("Shift + {name}"),
                _ => name.to_string(),
            };
            if code == "Escape" || code == "Ctrl + W" {
                let _ = tx.send(UiEvent::FocusGame);
                glib::Propagation::Stop
            } else if code == *overlay_key.borrow() {
                let _ = tx.send(UiEvent::Toggle);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }
    window.add_controller(keys);

    let motion = gtk4::EventControllerMotion::new();
    {
        let tx = ui_tx.clone();
        motion.connect_motion(move |_, x, y| {
            let _ = tx.send(UiEvent::Motion(x, y));
        });
    }
    window.add_controller(motion);

    window.connect_close_request(|_| glib::Propagation::Stop);

    let main_loop = glib::MainLoop::new(None, false);
    {
        let main_loop = main_loop.clone();
        let window = window.clone();
        let webview = webview.clone();
        glib::spawn_future_local(async move {
            while let Ok(cmd) = cmd_rx.recv().await {
                match cmd {
                    OverlayCmd::Load(url) => webview.load_uri(&url),
                    OverlayCmd::Geometry(r) => {
                        if layer_shell {
                            place(&window, &display, r);
                        }
                    }
                    OverlayCmd::Visible(v) => window.set_visible(v),
                    OverlayCmd::Interactive(on) => {
                        interactive.set(on);
                        if layer_shell {
                            window.set_keyboard_mode(if on { KeyboardMode::Exclusive } else { KeyboardMode::None });
                        }
                        apply_input(&window, on);
                        if on {
                            webview.grab_focus();
                        }
                    }
                    OverlayCmd::OverlayKey(k) => *overlay_key.borrow_mut() = k,
                    OverlayCmd::Quit => {
                        main_loop.quit();
                        break;
                    }
                }
            }
        });
    }
    main_loop.run();
    Ok(())
}

/// Empty input region = every click goes to the game below.
fn apply_input(window: &gtk4::Window, interactive: bool) {
    if let Some(surface) = window.surface() {
        if interactive {
            surface.set_input_region(None);
        } else {
            surface.set_input_region(Some(&gtk4::cairo::Region::create()));
        }
    }
}

/// Cover exactly the game window: pick its monitor, then use margins.
fn place(window: &gtk4::Window, display: &gdk::Display, r: Rect) {
    let (cx, cy) = (r.x + r.width / 2, r.y + r.height / 2);
    let monitors = display.monitors();
    for i in 0..monitors.n_items() {
        let Some(m) = monitors.item(i).and_downcast::<gdk::Monitor>() else { continue };
        let g = m.geometry();
        if cx >= g.x() && cx < g.x() + g.width() && cy >= g.y() && cy < g.y() + g.height() {
            window.set_monitor(Some(&m));
            window.set_margin(Edge::Left, (r.x - g.x()).max(0));
            window.set_margin(Edge::Top, (r.y - g.y()).max(0));
            window.set_margin(Edge::Right, (g.x() + g.width() - r.x - r.width).max(0));
            window.set_margin(Edge::Bottom, (g.y() + g.height() - r.y - r.height).max(0));
            return;
        }
    }
}
