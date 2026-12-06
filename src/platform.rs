//! Single-instance guard and system tray.

use async_channel::Sender;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, OpenEventW, SetEvent, EVENT_MODIFY_STATE, WaitForSingleObject,
};
use windows::core::w;

use crate::events::AppEvent;

/// Returns `false` if another instance is already running (and asks that one
/// to show its window). Otherwise starts listening for such requests.
pub fn acquire_single_instance(tx: Sender<AppEvent>) -> bool {
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\RustDeck-SingleInstance"));
        if mutex.is_err() || GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\RustDeck-ShowWindow")) {
                let _ = SetEvent(ev);
            }
            return false;
        }
        // Intentionally leaked: the mutex must live as long as the process.
        std::mem::forget(mutex);

        let Ok(event) = CreateEventW(None, false, false, w!("Local\\RustDeck-ShowWindow")) else {
            return true;
        };
        let raw = event.0 as usize;
        std::thread::Builder::new()
            .name("instance".into())
            .spawn(move || loop {
                WaitForSingleObject(HANDLE(raw as _), INFINITE);
                if tx.send_blocking(AppEvent::ShowWindow).is_err() {
                    return;
                }
            })
            .ok();
    }
    true
}

/// Creates the tray icon. Must be called on the UI thread (it owns the
/// message loop the icon's hidden window needs).
pub fn create_tray(tx: Sender<AppEvent>) {
    let open = MenuItem::new("RustDeck öffnen", true, None);
    let quit = MenuItem::new("Beenden", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]);

    let size = 32;
    let icon = Icon::from_rgba(crate::icon::icon_rgba(size), size, size).ok();
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("RustDeck");
    if let Some(icon) = icon {
        builder = builder.with_icon(icon);
    }
    match builder.build() {
        // The tray icon lives for the whole process.
        Ok(tray) => std::mem::forget(tray),
        Err(e) => log::error!("Tray-Icon konnte nicht erstellt werden: {e}"),
    }

    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            let _ = menu_tx.try_send(AppEvent::ShowWindow);
        } else if e.id == quit_id {
            let _ = menu_tx.try_send(AppEvent::Quit);
        }
    })));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = tx.try_send(AppEvent::ShowWindow);
        }
    }));
}
