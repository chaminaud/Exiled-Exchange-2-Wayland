# Exiled Exchange 2 — Wayland edition

> **This is an unofficial port.** All the price-check logic, UI, item parsing and data come from
> **[Kvan7/Exiled-Exchange-2](https://github.com/Kvan7/Exiled-Exchange-2)**, itself a fork of
> [SnosMe/awakened-poe-trade](https://github.com/SnosMe/awakened-poe-trade).
> Please report UI / pricing bugs there only if they also happen with the official Electron build;
> Wayland-specific issues belong here.

A Rust rewrite of the **host process** of [Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2)
(the Path of Exile 2 price-check overlay), built for Linux Wayland (KDE Plasma, GNOME, wlroots).

> ⚠️ **Only tested on KDE Plasma 6 (Wayland). It has not been tested on GNOME at all.**
> GNOME (Mutter) does not support layer-shell, so the overlay falls back to a plain fullscreen
> window that may not stay above the game; a GNOME Shell extension is still to be written.

The upstream **Vue renderer is reused unchanged** (git submodule `upstream/`): the Rust host serves
the same localhost HTTP/WebSocket contract as upstream's Electron `main/` process.

| Upstream (Electron, X11 only)            | Here (Wayland)                                                    |
| ---------------------------------------- | ----------------------------------------------------------------- |
| `electron-overlay-window` (window track) | XWayland `_NET_ACTIVE_WINDOW` (the game runs under Proton = X11)  |
| Electron `globalShortcut`                | `XGrabKey` on XWayland, only while the game is focused            |
| `uiohook-napi` key injection             | uinput virtual keyboard, layout-aware (AZERTY, QWERTZ, Dvorak...) |
| `uiohook-napi` key/mouse hooks           | XInput2 raw events on XWayland                                    |
| Electron clipboard                       | X11 clipboard via XWayland (readable without focus; GNOME untested) |
| Electron `BrowserWindow` overlay         | GTK4 + WebKitGTK 6 + **wlr-layer-shell** (transparent, click-through) |
| Node HTTP server + proxy                 | axum + reqwest                                                    |

## Status

`[x]` = implemented; not all of it has been tested in game yet.

- [x] HTTP/WS server, `/config`, `/proxy`, `/uploads`, static renderer
- [x] Config store (reuses `~/.config/exiled-exchange-2/apt-data/config.json`)
- [x] `Client.txt` watcher, game `.ini` reader, file writer
- [x] Hotkeys, copy item (price check), paste in chat, stash search, Ctrl+scroll in stash
- [x] Overlay visibility on Alt, widget area tracking
- [x] Tray (StatusNotifierItem)
- [x] Overlay window, KDE / wlroots (layer-shell)
- [ ] GNOME: Shell extension to keep the overlay above the game (Mutter has no layer-shell)
- [ ] Game running as a *native* Wayland client (`PROTON_ENABLE_WAYLAND=1`): KWin script / GNOME extension backend
- [ ] HiDPI / fractional scaling coordinate mapping (scale 1 only for now)
- [ ] Built-in browser widget (`<webview>` is Electron-only)
- [ ] Heist gem OCR (Windows-only upstream too)
- [x] AppImage (`scripts/build-appimage.sh`)
- [ ] Packaging: AUR, Flatpak

## Requirements

Arch / CachyOS:

```sh
sudo pacman -S --needed rust nodejs npm webkitgtk-6.0 gtk4-layer-shell
```

Write access to `/dev/uinput` (Steam and KDE Connect usually already grant it). Otherwise:

```sh
sudo cp packaging/60-ee2-uinput.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger /dev/uinput
```

## Build & run

```sh
git submodule update --init
scripts/build-renderer.sh        # builds upstream/renderer into renderer/dist
cargo run --release              # overlay
cargo run --release -- --no-overlay   # server only, open the UI in a browser
cargo run --release -- --debug   # enables WebKit inspector (right click > Inspect)
```

Logs: `RUST_LOG=ee2=debug`.

## AppImage

Download `Exiled_Exchange_2-Wayland-*.AppImage` from the
[releases](https://github.com/chaminaud/Exiled-Exchange-2-Wayland/releases), then:

```sh
chmod +x Exiled_Exchange_2-Wayland-*.AppImage
./Exiled_Exchange_2-Wayland-*.AppImage
```

The AppImage contains the host and the prebuilt upstream renderer. **GTK4, WebKitGTK 6 and
gtk4-layer-shell are taken from the system** (WebKitGTK does not relocate reliably), so install them:

| Distro          | Packages                                                   |
| --------------- | ---------------------------------------------------------- |
| Arch / CachyOS  | `webkitgtk-6.0 gtk4-layer-shell`                           |
| Fedora          | `webkitgtk6.0 gtk4-layer-shell`                            |
| Debian / Ubuntu | `libwebkitgtk-6.0-4 libgtk4-layer-shell0`                  |

It is built on a rolling distro and needs a recent glibc. Build it yourself with
`scripts/build-appimage.sh` (output in `dist/`).

## Credits & license

- [Kvan7/Exiled-Exchange-2](https://github.com/Kvan7/Exiled-Exchange-2) — the PoE2 overlay this
  port wraps (renderer used unchanged, as the `upstream/` submodule).
- [SnosMe/awakened-poe-trade](https://github.com/SnosMe/awakened-poe-trade) — the original PoE1 tool.

MIT, same as upstream — see [LICENSE](LICENSE).
