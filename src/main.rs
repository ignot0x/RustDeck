#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod config;
mod discord;
mod events;
mod executor;
mod homeassistant;
mod icon;
mod model;
mod platform;
mod secure;
mod serial;
mod smooth;
mod ui;
mod win;

use gpui_kit::*;

use crate::app::AppState;
use crate::config::Store;
use crate::events::AppEvent;

fn main() {
    let silent = std::env::args().any(|a| a == "--silent");
    let (tx, rx) = async_channel::unbounded::<AppEvent>();

    if !platform::acquire_single_instance(tx.clone()) {
        // Another instance is running and was asked to show its window.
        return;
    }

    let store = match Store::open() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("RustDeck: Datenverzeichnis nicht verfügbar: {e}");
            return;
        }
    };

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);

            let state = AppState::init(store, tx.clone(), cx);
            app::apply_theme(state.read(cx).settings.theme, cx);
            platform::create_tray(tx.clone());
            serial::spawn(tx.clone());
            app::watch_profiles(state.clone(), cx);

            let events_state = state.clone();
            cx.spawn(async move |cx| {
                while let Ok(event) = rx.recv().await {
                    // Window/app level events must not run inside an entity
                    // update: opening the window reads the state again.
                    match event {
                        AppEvent::ShowWindow => {
                            let _ = cx.update(app::show_window);
                        }
                        AppEvent::Quit => {
                            let _ = cx.update(|cx| cx.quit());
                        }
                        event => {
                            let _ = events_state.update(cx, |s, cx| s.handle_event(event, cx));
                        }
                    }
                }
            })
            .detach();

            if !silent {
                app::show_window(cx);
            }
        });
}
