//! Application state shared by the UI and the background services.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_channel::Sender;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Root, Theme, ThemeMode, WindowExt as _};
use gpui_kit::*;

use crate::audio::{self, AudioDevice};
use crate::config::{DEFAULT_PROFILE, Store};
use crate::discord::Discord;
use crate::events::{AppEvent, ArduinoStatus, DeviceEvent, DiscordStatus, Toast};
use crate::executor::{Executor, Job};
use crate::model::{AppSettings, ButtonAction, HaAuth, Profile, ThemePref};
use crate::ui::MainView;

pub struct AppState {
    pub store: Store,
    pub settings: AppSettings,
    pub profiles: Vec<String>,
    pub buttons: Profile,
    profile_mtime: Option<SystemTime>,

    pub arduino: ArduinoStatus,
    pub discord_status: DiscordStatus,
    pub discord: Discord,
    pub executor: Executor,
    pub ha: Arc<Mutex<HaAuth>>,
    pub audio_devices: Vec<AudioDevice>,

    /// Last encoder counter; `None` until the first value after (re)connect.
    volume_last: Option<i32>,
    /// Button currently flashing because it was pressed on the hardware.
    pub flash: Option<usize>,
    flash_seq: u64,

    pub window: Option<WindowHandle<Root>>,
}

struct GlobalState(Entity<AppState>);
impl Global for GlobalState {}

impl AppState {
    pub fn global(cx: &App) -> Entity<AppState> {
        cx.global::<GlobalState>().0.clone()
    }

    pub fn init(store: Store, events: Sender<AppEvent>, cx: &mut App) -> Entity<AppState> {
        let mut settings = store.load_settings();
        let profiles = store.list_profiles();
        if !profiles.contains(&settings.active_profile) {
            settings.active_profile = profiles.first().cloned().unwrap_or_else(|| DEFAULT_PROFILE.into());
        }
        let buttons = store.load_profile(&settings.active_profile);
        let profile_mtime = store.profile_mtime(&settings.active_profile);
        let ha = Arc::new(Mutex::new(store.load_ha()));
        let discord = Discord::spawn(store.clone(), events.clone());
        let executor = Executor::spawn(discord.clone(), ha.clone(), events);

        let state = cx.new(|_| AppState {
            store,
            settings,
            profiles,
            buttons,
            profile_mtime,
            arduino: ArduinoStatus::Searching,
            discord_status: DiscordStatus::Disconnected,
            discord,
            executor,
            ha,
            audio_devices: audio::output_devices(),
            volume_last: None,
            flash: None,
            flash_seq: 0,
            window: None,
        });
        cx.set_global(GlobalState(state.clone()));
        state
    }

    pub fn active_profile(&self) -> &str {
        &self.settings.active_profile
    }

    fn save_settings(&self) {
        if let Err(e) = self.store.save_settings(&self.settings) {
            log::error!("Einstellungen speichern: {e}");
        }
    }

    // ── Profiles ────────────────────────────────────────────────────────────

    pub fn switch_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        if !self.store.profile_exists(name) {
            return;
        }
        self.settings.active_profile = name.to_string();
        self.buttons = self.store.load_profile(name);
        self.profile_mtime = self.store.profile_mtime(name);
        self.save_settings();
        cx.notify();
    }

    pub fn create_profile(&mut self, name: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let name = self.store.create_profile(name).map_err(|e| e.to_string())?;
        self.profiles = self.store.list_profiles();
        self.switch_profile(&name, cx);
        Ok(name)
    }

    pub fn rename_active_profile(&mut self, new: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let old = self.settings.active_profile.clone();
        let new = self.store.rename_profile(&old, new).map_err(|e| e.to_string())?;
        self.profiles = self.store.list_profiles();
        self.settings.active_profile = new.clone();
        self.profile_mtime = self.store.profile_mtime(&new);
        self.save_settings();
        cx.notify();
        Ok(new)
    }

    pub fn delete_active_profile(&mut self, cx: &mut Context<Self>) -> Result<String, String> {
        let current = self.settings.active_profile.clone();
        self.store.delete_profile(&current).map_err(|e| e.to_string())?;
        self.profiles = self.store.list_profiles();
        let next = self.profiles.first().cloned().unwrap_or_else(|| DEFAULT_PROFILE.into());
        self.switch_profile(&next, cx);
        Ok(current)
    }

    pub fn set_button(&mut self, index: usize, action: ButtonAction, cx: &mut Context<Self>) -> Result<(), String> {
        let mut buttons = self.buttons.clone();
        buttons[index] = action;
        self.store
            .save_profile(&self.settings.active_profile, &buttons)
            .map_err(|e| format!("Speichern fehlgeschlagen: {e}"))?;
        self.buttons = buttons;
        self.profile_mtime = self.store.profile_mtime(&self.settings.active_profile);
        cx.notify();
        Ok(())
    }

    /// Picks up edits made to the profile file outside the app.
    fn reload_if_changed(&mut self, cx: &mut Context<Self>) {
        let profiles = self.store.list_profiles();
        if profiles != self.profiles {
            self.profiles = profiles;
            if !self.profiles.contains(&self.settings.active_profile) {
                if let Some(first) = self.profiles.first().cloned() {
                    self.switch_profile(&first, cx);
                }
            }
            cx.notify();
        }
        let mtime = self.store.profile_mtime(&self.settings.active_profile);
        if mtime != self.profile_mtime {
            self.profile_mtime = mtime;
            self.buttons = self.store.load_profile(&self.settings.active_profile);
            cx.notify();
        }
    }

    // ── Settings ────────────────────────────────────────────────────────────

    pub fn set_theme(&mut self, pref: ThemePref, cx: &mut Context<Self>) {
        self.settings.theme = pref;
        self.save_settings();
        apply_theme(pref, cx);
        cx.notify();
    }

    pub fn save_ha(&mut self, auth: HaAuth) -> Result<(), String> {
        self.store.save_ha(&auth).map_err(|e| e.to_string())?;
        if let Ok(mut g) = self.ha.lock() {
            *g = auth;
        }
        Ok(())
    }

    pub fn refresh_audio_devices(&mut self, cx: &mut Context<Self>) {
        self.audio_devices = audio::output_devices();
        cx.notify();
    }

    pub fn device_name(&self, id: &str) -> String {
        self.audio_devices
            .iter()
            .find(|d| d.id == id)
            .map(|d| if d.active { d.name.clone() } else { format!("{} (nicht verbunden)", d.name) })
            .unwrap_or_else(|| "Unbekanntes Gerät".into())
    }

    // ── Events ──────────────────────────────────────────────────────────────

    pub fn handle_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::Arduino(status) => {
                if matches!(status, ArduinoStatus::Connected(_)) {
                    // The board was just reset by opening the port → counter is 0.
                    self.volume_last = Some(0);
                } else {
                    self.volume_last = None;
                }
                self.arduino = status;
                cx.notify();
            }
            AppEvent::Device(ev) => self.handle_device(ev, cx),
            AppEvent::Discord(status) => {
                self.discord_status = status;
                cx.notify();
            }
            AppEvent::Toast(t) => self.toast(t, cx),
            // Handled in main.rs outside of any entity update.
            AppEvent::ShowWindow | AppEvent::Quit => {}
        }
    }

    fn handle_device(&mut self, ev: DeviceEvent, cx: &mut Context<Self>) {
        match ev {
            DeviceEvent::Button(i) => {
                self.executor.submit(Job::Action(self.buttons[i].clone()));
                self.flash_button(i, cx);
            }
            DeviceEvent::Volume(value) => {
                // ConsoleDeck kept the last value across reconnects: after the
                // Arduino reset (counter back to 0) the next turn sent dozens
                // of volume steps. Counter overflow on the 16-bit int did the
                // same. Use a fresh baseline and clamp the step count.
                let last = self.volume_last.replace(value).unwrap_or(value);
                let delta = ((value as i16).wrapping_sub(last as i16) as i32).clamp(-8, 8);
                if delta != 0 {
                    self.executor.submit(Job::VolumeSteps(delta));
                }
            }
            DeviceEvent::Mute => self.executor.submit(Job::ToggleMute),
            DeviceEvent::Media => self.executor.submit(Job::PlayPause),
        }
    }

    fn flash_button(&mut self, index: usize, cx: &mut Context<Self>) {
        self.flash = Some(index);
        self.flash_seq += 1;
        let seq = self.flash_seq;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            let _ = this.update(cx, |this, cx| {
                if this.flash_seq == seq {
                    this.flash = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn toast(&self, toast: Toast, cx: &mut App) {
        toast_to(self.window, toast, cx);
    }
}

pub fn toast(window: Option<WindowHandle<Root>>, toast: Toast, cx: &mut App) {
    toast_to(window, toast, cx);
}

fn toast_to(window: Option<WindowHandle<Root>>, toast: Toast, cx: &mut App) {
    {
        let Some(window) = window else { return };
        let note = match toast {
            Toast::Info(m) => Notification::info(m),
            Toast::Success(m) => Notification::success(m),
            Toast::Error(m) => Notification::error(m),
        };
        let _ = window.update(cx, |_, window, cx| window.push_notification(note, cx));
    }
}

pub fn apply_theme(pref: ThemePref, cx: &mut App) {
    match pref {
        ThemePref::System => Theme::sync_system_appearance(None, cx),
        ThemePref::Light => Theme::change(ThemeMode::Light, None, cx),
        ThemePref::Dark => Theme::change(ThemeMode::Dark, None, cx),
    }
}

/// Opens the main window, or brings it to the front if it is already open.
pub fn show_window(cx: &mut App) {
    let state = AppState::global(cx);
    if let Some(handle) = state.read(cx).window {
        let ok = handle.update(cx, |_, window, _| window.activate_window()).is_ok();
        if ok {
            return;
        }
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(820.)), cx)),
        window_min_size: Some(size(px(1040.), px(660.))),
        titlebar: Some(TitlebarOptions { title: Some("RustDeck".into()), ..Default::default() }),
        app_id: Some("RustDeck".into()),
        ..Default::default()
    };
    let state2 = state.clone();
    match cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| MainView::new(state2.clone(), window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    }) {
        Ok(handle) => {
            state.update(cx, |s, _| s.window = Some(handle));
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                let state = state.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    // Closing only hides RustDeck into the tray.
                    state.update(cx, |s, _| s.window = None);
                    true
                });
            });
        }
        Err(e) => log::error!("Fenster konnte nicht geöffnet werden: {e}"),
    }
}

/// Polls the profile folder for external changes.
pub fn watch_profiles(state: Entity<AppState>, cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = state.update(cx, |s, cx| s.reload_if_changed(cx));
        }
    })
    .detach();
}
