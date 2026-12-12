//! StatusNotifierItem tray (KDE natively; GNOME with the AppIndicator extension).

use crate::controller::UiEvent;
use tokio::sync::mpsc::UnboundedSender;

pub struct Tray {
    pub port: u16,
    pub ui_tx: UnboundedSender<UiEvent>,
}

fn open(target: String) {
    let _ = std::process::Command::new("xdg-open").arg(target).spawn();
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "exiled-exchange-2".into()
    }
    fn title(&self) -> String {
        format!("Exiled Exchange 2 v{}", crate::server::UPSTREAM_VERSION)
    }
    fn icon_name(&self) -> String {
        "exiled-exchange-2".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        crate::icon::tray_icon().into_iter().collect()
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: "Open in Browser".into(),
                activate: Box::new(|t: &mut Self| open(format!("http://localhost:{}", t.port))),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Exiled Exchange 2 (upstream project)".into(),
                activate: Box::new(|_| open(crate::server::UPSTREAM_REPO.to_string())),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Wayland edition (this port)".into(),
                activate: Box::new(|_| open(env!("CARGO_PKG_REPOSITORY").to_string())),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Open config folder".into(),
                activate: Box::new(|_| open(crate::paths::apt_data().display().to_string())),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.ui_tx.send(UiEvent::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}
