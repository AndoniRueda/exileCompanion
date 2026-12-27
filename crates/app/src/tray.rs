//! Icono en el área de notificación (T021, FR-021).
//!
//! Debe crearse en el hilo de la UI (el bucle de eventos de winit bombea sus mensajes). Sus eventos
//! se convierten en `AppEvent`s del bus, que despiertan a la UI.

use ec_core::events::{AppEvent, EventSender};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::actions::{
    OVERLAY_TOGGLE as ACTION_TOGGLE_OVERLAY, QUIT as ACTION_QUIT, WINDOW_SHOW as ACTION_SHOW,
};

pub fn create(tx: &EventSender) -> Result<TrayIcon, String> {
    let open = MenuItem::with_id("tray.open", "Abrir exileCompanion", true, None);
    let toggle = MenuItem::with_id("tray.overlay", "Mostrar/ocultar overlay", true, None);
    let quit = MenuItem::with_id("tray.quit", "Salir", true, None);
    let menu = Menu::new();
    menu.append_items(&[&open, &toggle, &PredefinedMenuItem::separator(), &quit])
        .map_err(|e| e.to_string())?;

    let icon_data =
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).map_err(|e| e.to_string())?;
    let icon = tray_icon::Icon::from_rgba(icon_data.rgba, icon_data.width, icon_data.height)
        .map_err(|e| e.to_string())?;

    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let action = match e.id.as_ref() {
            "tray.open" => ACTION_SHOW,
            "tray.overlay" => ACTION_TOGGLE_OVERLAY,
            "tray.quit" => ACTION_QUIT,
            _ => return,
        };
        menu_tx.send(AppEvent::Action(action));
    })));
    let click_tx = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            click_tx.send(AppEvent::ShowMainWindow);
        }
    }));

    TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("exileCompanion — No afiliado a GGG")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| e.to_string())
}
