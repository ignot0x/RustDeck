//! The RustDeck window: sidebar with profiles, deck grid with an inline
//! inspector, and a settings page.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use std::time::Duration;

use gpui_kit::base::motion::{Transition, transition};
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppState;
use crate::events::{ArduinoStatus, DiscordStatus, Toast};
use crate::executor::Job;
use crate::homeassistant::{self, HA_ACTIONS};
use crate::model::{ActionType, ButtonAction, Category, HaAuth, ThemePref, BUTTON_COUNT};
use crate::smooth::SmoothScroll;
use crate::win;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Deck,
    Settings,
}

struct ProfileEdit {
    rename: bool,
    input: Entity<InputState>,
    error: Option<String>,
}

#[derive(Clone, PartialEq)]
enum HaStatus {
    Idle,
    Testing,
    Ok,
    Err(String),
}

struct SettingsForm {
    discord_id: Entity<InputState>,
    discord_secret: Entity<InputState>,
    ha_url: Entity<InputState>,
    ha_token: Entity<InputState>,
    ha_status: HaStatus,
    autostart: bool,
}

struct Editor {
    index: usize,
    kind: ActionType,
    url: Entity<InputState>,
    exe: Entity<InputState>,
    focus: Entity<InputState>,
    hotkey: Entity<InputState>,
    entity: Entity<InputState>,
    channel: Entity<InputState>,
    ha_action: &'static str,
    device: Option<String>,
    toggle_a: Option<String>,
    toggle_b: Option<String>,
    error: Option<String>,
    picker_open: bool,
}

pub struct MainView {
    state: Entity<AppState>,
    page: Page,
    editor: Option<Editor>,
    profile_edit: Option<ProfileEdit>,
    confirm_delete: bool,
    settings: SettingsForm,
    /// Bumped to replay entrance animations (page switch, editor open, …).
    page_seq: usize,
    editor_seq: usize,
    hovered_card: Option<usize>,
    hovered_nav: Option<Page>,
    scroll_profiles: SmoothScroll,
    scroll_editor: SmoothScroll,
    scroll_settings: SmoothScroll,
    _subscriptions: Vec<Subscription>,
}

fn text_input(value: &str, placeholder: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let (value, placeholder) = (value.to_string(), placeholder.to_string());
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
}

fn secret_input(value: &str, placeholder: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let (value, placeholder) = (value.to_string(), placeholder.to_string());
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value).masked(true))
}

fn value_of(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_string()
}

impl MainView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (discord, ha) = {
            let s = state.read(cx);
            (s.store.load_discord(), s.store.load_ha())
        };
        let settings = SettingsForm {
            discord_id: text_input(&discord.client_id, "Application / Client ID", window, cx),
            discord_secret: secret_input(&discord.client_secret, "Client Secret", window, cx),
            ha_url: text_input(&ha.url, "http://homeassistant.local:8123", window, cx),
            ha_token: secret_input(&ha.token, "Long-Lived Access Token", window, cx),
            ha_status: HaStatus::Idle,
            autostart: win::autostart_enabled(),
        };
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |this, _window, cx| {
                if this.state.read(cx).settings.theme == ThemePref::System {
                    crate::app::apply_theme(ThemePref::System, cx);
                }
            }),
        ];
        MainView {
            state,
            page: Page::Deck,
            editor: None,
            profile_edit: None,
            confirm_delete: false,
            settings,
            page_seq: 0,
            editor_seq: 0,
            hovered_card: None,
            hovered_nav: None,
            scroll_profiles: SmoothScroll::new(),
            scroll_editor: SmoothScroll::new(),
            scroll_settings: SmoothScroll::new(),
            _subscriptions: subscriptions,
        }
    }

    fn toast(&self, toast: Toast, cx: &mut App) {
        let window = self.state.read(cx).window;
        crate::app::toast(window, toast, cx);
    }

    // ── Profiles ────────────────────────────────────────────────────────────

    fn start_profile_edit(&mut self, rename: bool, window: &mut Window, cx: &mut Context<Self>) {
        let initial = if rename { self.state.read(cx).active_profile().to_string() } else { String::new() };
        let input = text_input(&initial, "Profilname", window, cx);
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.commit_profile_edit(window, cx);
            }
        });
        self._subscriptions.push(sub);
        input.focus_handle(cx).focus(window, cx);
        self.profile_edit = Some(ProfileEdit { rename, input, error: None });
        self.confirm_delete = false;
        cx.notify();
    }

    fn commit_profile_edit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.profile_edit else { return };
        let name = value_of(&edit.input, cx);
        let rename = edit.rename;
        let result = self.state.update(cx, |s, cx| {
            if rename { s.rename_active_profile(&name, cx) } else { s.create_profile(&name, cx) }
        });
        match result {
            Ok(name) => {
                self.profile_edit = None;
                self.editor = None;
                let msg = if rename { format!("Profil in „{name}“ umbenannt") } else { format!("Profil „{name}“ erstellt") };
                self.toast(Toast::Success(msg), cx);
            }
            Err(e) => {
                if let Some(edit) = &mut self.profile_edit {
                    edit.error = Some(e);
                }
            }
        }
        cx.notify();
    }

    fn delete_profile(&mut self, cx: &mut Context<Self>) {
        if !self.confirm_delete {
            self.confirm_delete = true;
            cx.notify();
            return;
        }
        self.confirm_delete = false;
        match self.state.update(cx, |s, cx| s.delete_active_profile(cx)) {
            Ok(name) => {
                self.editor = None;
                self.toast(Toast::Success(format!("Profil „{name}“ gelöscht")), cx);
            }
            Err(e) => self.toast(Toast::Error(e), cx),
        }
        cx.notify();
    }

    // ── Editor ──────────────────────────────────────────────────────────────

    fn open_editor(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.refresh_audio_devices(cx));
        let a = self.state.read(cx).buttons[index].clone();
        let v = |kind: ActionType| if a.kind == kind { a.value.clone() } else { String::new() };
        let (toggle_a, toggle_b) = match a.value.split_once('|') {
            Some((x, y)) if a.kind == ActionType::AudioToggle => (Some(x.to_string()), Some(y.to_string())),
            _ => (None, None),
        };
        let ha_action = HA_ACTIONS
            .iter()
            .copied()
            .find(|h| Some(*h) == a.ha_action.as_deref())
            .unwrap_or("toggle");
        if self.editor.is_none() {
            self.editor_seq += 1;
        }
        self.editor = Some(Editor {
            index,
            kind: a.kind,
            url: text_input(&v(ActionType::Link), "https://example.com", window, cx),
            exe: text_input(&v(ActionType::Exe), r"C:\Programme\App\app.exe", window, cx),
            focus: text_input(a.focus.as_deref().unwrap_or(""), "z. B. Chrome, Spotify …", window, cx),
            hotkey: text_input(&v(ActionType::Hotkey), "ctrl+shift+m", window, cx),
            entity: text_input(&v(ActionType::HomeAssistant), "light.wohnzimmer", window, cx),
            channel: text_input(&v(ActionType::DiscordJoin), "123456789012345678", window, cx),
            ha_action,
            device: (a.kind == ActionType::AudioDevice).then(|| a.value.clone()),
            toggle_a,
            toggle_b,
            error: None,
            picker_open: a.kind == ActionType::None,
        });
        self.profile_edit = None;
        cx.notify();
    }

    /// Validates the editor and builds the action. ConsoleDeck saved whatever
    /// was typed (empty URLs, unknown hotkey names, …) and failed silently later.
    fn build_action(&self, cx: &App) -> Result<ButtonAction, String> {
        let e = self.editor.as_ref().ok_or("Kein Editor")?;
        let mut a = ButtonAction { kind: e.kind, ..Default::default() };
        match e.kind {
            ActionType::Link => {
                let url = win::normalize_url(&value_of(&e.url, cx));
                if url.is_empty() {
                    return Err("Bitte eine URL eingeben".into());
                }
                a.value = url;
            }
            ActionType::Exe => {
                let path = value_of(&e.exe, cx).trim_matches('"').to_string();
                if path.is_empty() {
                    return Err("Bitte eine Datei auswählen".into());
                }
                let special = path.contains("://") || path.starts_with("shell:");
                if !special && !std::path::Path::new(&path).exists() {
                    return Err("Datei nicht gefunden".into());
                }
                a.value = path;
                let focus = value_of(&e.focus, cx);
                a.focus = (!focus.is_empty()).then_some(focus);
            }
            ActionType::Hotkey => {
                let combo = value_of(&e.hotkey, cx).to_lowercase();
                win::parse_hotkey(&combo)?;
                a.value = combo;
            }
            ActionType::HomeAssistant => {
                let id = value_of(&e.entity, cx).to_lowercase();
                if !homeassistant::valid_entity_id(&id) {
                    return Err("Entity-ID im Format domain.name angeben, z. B. light.flur".into());
                }
                a.value = id;
                a.ha_action = Some(e.ha_action.to_string());
            }
            ActionType::DiscordJoin => {
                let id = value_of(&e.channel, cx);
                if id.len() < 15 || !id.chars().all(|c| c.is_ascii_digit()) {
                    return Err("Die Kanal-ID besteht aus 17–20 Ziffern".into());
                }
                a.value = id;
            }
            ActionType::AudioDevice => {
                a.value = e.device.clone().ok_or("Bitte ein Gerät auswählen")?;
            }
            ActionType::AudioToggle => {
                let (x, y) = (e.toggle_a.clone(), e.toggle_b.clone());
                match (x, y) {
                    (Some(x), Some(y)) if x != y => a.value = format!("{x}|{y}"),
                    (Some(_), Some(_)) => return Err("Zwei verschiedene Geräte wählen".into()),
                    _ => return Err("Bitte Gerät A und B auswählen".into()),
                }
            }
            _ => {}
        }
        Ok(a)
    }

    fn save_editor(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.editor.as_ref().map(|e| e.index) else { return };
        let result = self
            .build_action(cx)
            .and_then(|a| self.state.update(cx, |s, cx| s.set_button(index, a, cx)));
        match result {
            Ok(()) => {
                self.editor = None;
                self.toast(Toast::Success(format!("Taste {} gespeichert", index + 1)), cx);
            }
            Err(e) => {
                if let Some(ed) = &mut self.editor {
                    ed.error = Some(e);
                }
            }
        }
        cx.notify();
    }

    fn test_editor(&mut self, cx: &mut Context<Self>) {
        match self.build_action(cx) {
            Ok(a) => {
                if let Some(ed) = &mut self.editor {
                    ed.error = None;
                }
                self.state.read(cx).executor.submit(Job::Action(a));
            }
            Err(e) => {
                if let Some(ed) = &mut self.editor {
                    ed.error = Some(e);
                }
            }
        }
        cx.notify();
    }

    fn browse_exe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Datei auswählen".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Some(ed) = &this.editor {
                            let p = path.display().to_string();
                            ed.exe.update(cx, |s, cx| s.set_value(p, window, cx));
                        }
                    });
                }
            }
        })
        .detach();
    }

    // ── Settings ────────────────────────────────────────────────────────────

    fn save_discord(&mut self, cx: &mut Context<Self>) {
        let id = value_of(&self.settings.discord_id, cx);
        let secret = value_of(&self.settings.discord_secret, cx);
        let state = self.state.read(cx);
        let mut auth = state.store.load_discord();
        if auth.client_id != id || auth.client_secret != secret {
            auth.access_token = None;
            auth.refresh_token = None;
        }
        auth.client_id = id.clone();
        auth.client_secret = secret;
        if let Err(e) = state.store.save_discord(&auth) {
            self.toast(Toast::Error(format!("Speichern fehlgeschlagen: {e}")), cx);
            return;
        }
        if id.is_empty() {
            state.discord.disconnect();
            self.toast(Toast::Info("Discord-Integration deaktiviert".into()), cx);
        } else {
            state.discord.connect(true);
            self.toast(Toast::Info("Gespeichert – bestätige ggf. das Popup in Discord".into()), cx);
        }
    }

    fn ha_form(&self, cx: &App) -> HaAuth {
        HaAuth {
            url: value_of(&self.settings.ha_url, cx).trim_end_matches('/').to_string(),
            token: value_of(&self.settings.ha_token, cx),
        }
    }

    fn save_ha(&mut self, cx: &mut Context<Self>) {
        let auth = self.ha_form(cx);
        match self.state.update(cx, |s, _| s.save_ha(auth)) {
            Ok(()) => self.toast(Toast::Success("Home Assistant gespeichert".into()), cx),
            Err(e) => self.toast(Toast::Error(e), cx),
        }
    }

    fn test_ha(&mut self, cx: &mut Context<Self>) {
        let auth = self.ha_form(cx);
        self.settings.ha_status = HaStatus::Testing;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { homeassistant::test_connection(&auth) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.ha_status = match result {
                    Ok(()) => HaStatus::Ok,
                    Err(e) => HaStatus::Err(e.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn set_autostart(&mut self, enable: bool, cx: &mut Context<Self>) {
        match win::set_autostart(enable) {
            Ok(()) => self.settings.autostart = enable,
            Err(e) => self.toast(Toast::Error(format!("Autostart: {e}")), cx),
        }
        cx.notify();
    }
}

// ── Rendering ─────────────────────────────────────────────────────────────

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Linear blend between two colours (in RGB, including alpha).
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }.into()
}

/// Eased 0→1 value that follows `on` (CSS-like transition).
fn ease_to(id: impl Into<ElementId>, on: bool, ms: u64, window: &mut Window, cx: &mut App) -> f32 {
    let id: ElementId = id.into();
    transition(id, if on { 1.0f32 } else { 0.0 }, Transition::new(Duration::from_millis(ms)), window, cx)
}

/// Fade + slide entrance, replayed whenever `key` changes.
fn enter<E: IntoElement + Styled + 'static>(el: E, key: impl Into<ElementId>, dx: f32, dy: f32, ms: u64) -> impl IntoElement {
    el.with_animation(
        key.into(),
        Animation::new(Duration::from_millis(ms)).with_easing(ease_out_cubic),
        move |el, t| el.opacity(t).relative().left(px((1. - t) * dx)).top(px((1. - t) * dy)),
    )
}

const GREEN: u32 = 0x22c55e;
const AMBER: u32 = 0xf59e0b;
const GRAY: u32 = 0x8a8a93;
const RED: u32 = 0xef4444;

fn status_pill(label: impl Into<SharedString>, dot: u32, cx: &App) -> Div {
    let label: SharedString = label.into();
    let dot_el = div().size(px(8.)).rounded_full().bg(color(dot));
    let dot_el: AnyElement = if dot == AMBER {
        dot_el
            .with_animation(
                SharedString::from(format!("pulse-{label}")),
                Animation::new(Duration::from_millis(1400)).repeat().with_easing(pulsating_between(0.25, 1.0)),
                |el, t| el.opacity(t),
            )
            .into_any_element()
    } else {
        dot_el.into_any_element()
    };
    h_flex()
        .gap_2()
        .items_center()
        .child(dot_el)
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(label))
}

fn arduino_status(s: &ArduinoStatus) -> (String, u32) {
    match s {
        ArduinoStatus::Connected(port) => (format!("Deck verbunden · {port}"), GREEN),
        ArduinoStatus::Searching => ("Deck wird gesucht …".into(), AMBER),
        ArduinoStatus::Disconnected => ("Deck getrennt".into(), GRAY),
    }
}

fn discord_status(s: DiscordStatus) -> (&'static str, u32) {
    match s {
        DiscordStatus::Connected => ("Discord verbunden", GREEN),
        DiscordStatus::Connecting => ("Discord verbindet …", AMBER),
        DiscordStatus::Authorizing => ("Discord: Popup bestätigen", AMBER),
        DiscordStatus::Disconnected => ("Discord getrennt", GRAY),
    }
}

fn panel(cx: &App) -> Div {
    v_flex()
        .gap_4()
        .p_5()
        .rounded(px(14.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().group_box)
}

fn field_label(text: &'static str, cx: &App) -> Div {
    div().text_sm().font_medium().text_color(cx.theme().foreground).child(text)
}

fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().muted_foreground).child(text.into())
}

fn chip(id: impl Into<ElementId>, label: &'static str, accent: u32, selected: bool, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let accent = color(accent);
    let id: ElementId = id.into();
    let t = ease_to(ElementId::from(SharedString::from(format!("chip-sel-{id}"))), selected, 180, window, cx);
    let theme = cx.theme();
    let (border, fg, bg) = (theme.border, theme.foreground, theme.group_box);
    div()
        .id(id)
        .px_3()
        .py(px(5.))
        .rounded_full()
        .text_sm()
        .cursor_pointer()
        .border_1()
        .bg(mix(bg.opacity(0.), accent, t))
        .border_color(mix(border, accent, t))
        .text_color(mix(fg, gpui_kit::white(), t))
        .when(!selected, |d| d.hover(move |s| s.border_color(accent)))
        .child(label)
}

impl MainView {
    fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state.read(cx);
        let active = state.active_profile().to_string();
        let profiles = state.profiles.clone();
        let (a_label, a_dot) = arduino_status(&state.arduino);
        let (d_label, d_dot) = discord_status(state.discord_status);

        let current_page = self.page;
        let hovered_nav = self.hovered_nav;
        let nav_item = |id: &'static str, icon: IconName, label: &'static str, page: Page, window: &mut Window, cx: &mut Context<Self>| {
            let selected = current_page == page;
            let sel_t = ease_to(SharedString::from(format!("{id}-sel")), selected, 200, window, cx);
            let hov_t = ease_to(SharedString::from(format!("{id}-hov")), hovered_nav == Some(page), 140, window, cx);
            let bg = mix(theme.sidebar_accent.opacity(0.), theme.sidebar_accent, (sel_t + hov_t * 0.6).min(1.));
            h_flex()
                .id(id)
                .gap_3()
                .px_3()
                .py_2()
                .rounded_lg()
                .cursor_pointer()
                .text_sm()
                .bg(bg)
                .text_color(mix(theme.sidebar_foreground, theme.sidebar_accent_foreground, sel_t))
                .when(selected, |d| d.font_medium())
                .child(Icon::new(icon).size_4())
                .child(label)
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.hovered_nav = Some(page);
                    } else if this.hovered_nav == Some(page) {
                        this.hovered_nav = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.page != page {
                        this.page = page;
                        this.page_seq += 1;
                    }
                    cx.notify();
                }))
        };

        let mut list = v_flex().gap_1();
        for (i, name) in profiles.iter().enumerate() {
            let is_active = *name == active;
            let name_for_click = name.clone();
            let renaming = is_active && self.profile_edit.as_ref().is_some_and(|e| e.rename);
            if renaming {
                continue;
            }
            list = list.child(
                h_flex()
                    .id(("profile", i))
                    .group("profile-row")
                    .px_3()
                    .py(px(6.))
                    .gap_2()
                    .rounded_lg()
                    .text_sm()
                    .cursor_pointer()
                    .when(is_active, |d| d.bg(theme.sidebar_accent).text_color(theme.sidebar_accent_foreground))
                    .when(!is_active, |d| d.text_color(theme.sidebar_foreground).hover(|s| s.bg(theme.sidebar_accent.opacity(0.6))))
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .bg(if is_active { theme.primary } else { theme.border }),
                    )
                    .child(div().flex_1().truncate().child(name.clone()))
                    .when(is_active, |d| {
                        d.child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new("rename-profile")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Settings2)
                                        .tooltip("Umbenennen")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.start_profile_edit(true, window, cx)
                                        })),
                                )
                                .child(
                                    Button::new("delete-profile")
                                        .ghost()
                                        .xsmall()
                                        .when(self.confirm_delete, |b| b.danger())
                                        .icon(IconName::Delete)
                                        .tooltip(if self.confirm_delete { "Nochmal klicken zum Löschen" } else { "Löschen" })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.delete_profile(cx)
                                        })),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let name = name_for_click.clone();
                        if is_active {
                            return;
                        }
                        this.editor = None;
                        this.confirm_delete = false;
                        this.state.update(cx, |s, cx| s.switch_profile(&name, cx));
                    })),
            );
        }
        if let Some(edit) = &self.profile_edit {
            list = list.child(
                v_flex()
                    .gap_2()
                    .p_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .child(Input::new(&edit.input).small())
                    .when_some(edit.error.clone(), |d, e| d.child(div().text_xs().text_color(color(RED)).child(e)))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                Button::new("profile-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("Abbrechen")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.profile_edit = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("profile-ok")
                                    .primary()
                                    .xsmall()
                                    .label(if edit.rename { "Umbenennen" } else { "Erstellen" })
                                    .on_click(cx.listener(|this, _, window, cx| this.commit_profile_edit(window, cx))),
                            ),
                    ),
            );
        }

        v_flex()
            .w(px(250.))
            .h_full()
            .flex_none()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .p_4()
            .gap_6()
            .child(
                h_flex()
                    .gap_3()
                    .px_1()
                    .pt_1()
                    .child(logo())
                    .child(
                        v_flex()
                            .child(div().text_base().font_semibold().child("RustDeck"))
                            .child(div().text_xs().text_color(theme.muted_foreground).child("Macro Deck")),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(nav_item("nav-deck", IconName::LayoutDashboard, "Deck", Page::Deck, window, cx))
                    .child(nav_item("nav-settings", IconName::Settings, "Einstellungen", Page::Settings, window, cx)),
            )
            .child(
                v_flex()
                    .gap_2()
                    .flex_1()
                    .min_h_0()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .px_1()
                            .child(div().text_xs().font_semibold().text_color(theme.muted_foreground).child("PROFILE"))
                            .child(
                                Button::new("add-profile")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Plus)
                                    .tooltip("Neues Profil")
                                    .on_click(cx.listener(|this, _, window, cx| this.start_profile_edit(false, window, cx))),
                            ),
                    )
                    .child(
                        div()
                            .id("profile-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_profiles.handle())
                            .child(self.scroll_profiles.content(list, cx)),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .px_1()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.sidebar_border)
                    .child(status_pill(a_label, a_dot, cx))
                    .child(status_pill(d_label, d_dot, cx)),
            )
    }

    fn render_card(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state.read(cx);
        let action = &state.buttons[index];
        let cat = action.kind.category();
        let accent = color(cat.color());
        let selected = self.editor.as_ref().is_some_and(|e| e.index == index);
        let flashing = state.flash == Some(index);
        let empty = action.kind == ActionType::None;
        let preview = match action.kind {
            ActionType::AudioDevice => state.device_name(&action.value),
            ActionType::AudioToggle => match action.value.split_once('|') {
                Some((a, b)) => format!("{} ⇄ {}", short(&state.device_name(a)), short(&state.device_name(b))),
                None => String::new(),
            },
            _ => action.preview(),
        };
        let kind_label = action.kind.label();
        let profile = state.active_profile().to_string();
        let hovered = self.hovered_card == Some(index);
        let hov = ease_to(("card-hov", index), hovered, 160, window, cx);
        let sel = ease_to(("card-sel", index), selected, 200, window, cx);
        let fl = ease_to(("card-flash", index), flashing, if flashing { 60 } else { 420 }, window, cx);
        let border = mix(mix(theme.border, accent.opacity(0.85), hov), theme.primary, sel);
        let border = mix(border, accent, fl);
        let bg = mix(theme.group_box, mix(theme.group_box, accent, 0.10), (hov * 0.5 + fl).min(1.));
        let lift = hov * 3.;
        let stagger = index as f32 * 35.;

        v_flex()
            .id(("card", index))
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .h_full()
            .p_4()
            .gap_2()
            .rounded(px(16.))
            .border_1()
            .cursor_pointer()
            .bg(bg)
            .border_color(border)
            .mt(px(-lift))
            .mb(px(lift))
            .shadow(vec![BoxShadow {
                color: hsla(0., 0., 0., 0.35 * hov),
                offset: point(px(0.), px(10. * hov)),
                blur_radius: px(28.),
                spread_radius: px(-8.),
                inset: false,
            }])
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered_card = Some(index);
                } else if this.hovered_card == Some(index) {
                    this.hovered_card = None;
                }
                cx.notify();
            }))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .size(px(26.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_semibold()
                            .bg(theme.muted)
                            .text_color(theme.muted_foreground)
                            .child(format!("{}", index + 1)),
                    )
                    .when(!empty, |d| {
                        d.child(
                            div()
                                .px_2()
                                .py(px(2.))
                                .rounded_full()
                                .text_xs()
                                .font_medium()
                                .bg(accent.opacity(0.14))
                                .text_color(accent)
                                .child(cat.label()),
                        )
                    }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .truncate()
                    .text_color(if empty { theme.muted_foreground } else { theme.foreground })
                    .child(if empty { "Nicht belegt" } else { kind_label }),
            )
            .child(
                div()
                    .text_sm()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child(if empty { "Klicken zum Belegen".to_string() } else if preview.is_empty() { " ".to_string() } else { preview }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.editor.as_ref().is_some_and(|e| e.index == index) {
                    this.editor = None;
                    cx.notify();
                } else {
                    this.open_editor(index, window, cx);
                }
            }))
            // Staggered entrance whenever the profile or page changes.
            .with_animation(
                SharedString::from(format!("card-in-{profile}-{}-{index}", self.page_seq)),
                Animation::new(Duration::from_millis(320 + stagger as u64)),
                move |el, t| {
                    let total = 320. + stagger;
                    let local = ((t * total - stagger) / 320.).clamp(0., 1.);
                    let e = ease_out_cubic(local);
                    el.opacity(e).relative().top(px((1. - e) * 14.))
                },
            )
    }

    fn render_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let profile = self.state.read(cx).active_profile().to_string();
        let mut grid = v_flex().gap_4().flex_1().min_h_0();
        for row in 0..3 {
            let mut r = h_flex().gap_4().flex_1();
            for col in 0..3 {
                r = r.child(self.render_card(row * 3 + col, window, cx));
            }
            grid = grid.child(r);
        }
        debug_assert_eq!(BUTTON_COUNT, 9);

        v_flex()
            .size_full()
            .p_8()
            .gap_6()
            .child(
                h_flex().justify_between().items_end().child(
                    v_flex()
                        .gap_1()
                        .child(div().text_2xl().font_semibold().child("Deck"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(format!("Profil „{profile}“ · Taste anklicken, um sie zu belegen")),
                        ),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_6()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .gap_4()
                            .child(grid)
                            .child(
                                h_flex()
                                    .gap_5()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("Drehregler: Lautstärke")
                                    .child("Drehregler drücken: Stumm")
                                    .child("Media-Taste: Play / Pause"),
                            ),
                    )
                    .when(self.editor.is_some(), |d| d.child(self.render_editor(window, cx))),
            )
    }

    fn render_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let devices = self.state.read(cx).audio_devices.clone();
        let Some(e) = &self.editor else { return div().into_any_element() };
        let index = e.index;
        let kind = e.kind;

        let mut types = v_flex().gap_3();
        for cat in Category::ALL {
            let mut row = h_flex().flex_wrap().gap_2();
            for &t in cat.types() {
                row = row.child(chip(SharedString::from(format!("type-{t:?}")), t.label(), cat.color(), kind == t, window, cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if let Some(ed) = &mut this.editor {
                            ed.kind = t;
                            ed.error = None;
                            ed.picker_open = false;
                        }
                        cx.notify();
                    }),
                ));
            }
            types = types.child(
                v_flex()
                    .gap_1p5()
                    .child(div().text_xs().font_semibold().text_color(theme.muted_foreground).child(cat.label().to_uppercase()))
                    .child(row),
            );
        }

        let picker_open = e.picker_open;
        let current = h_flex()
            .gap_3()
            .items_center()
            .p_3()
            .rounded_lg()
            .bg(theme.muted)
            .child(div().size(px(10.)).rounded_full().bg(color(kind.category().color())))
            .child(
                v_flex()
                    .flex_1()
                    .child(div().text_xs().text_color(theme.muted_foreground).child(kind.category().label()))
                    .child(div().text_sm().font_semibold().child(kind.label())),
            )
            .child(
                Button::new("toggle-picker")
                    .ghost()
                    .small()
                    .label(if picker_open { "Fertig" } else { "Ändern" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ed) = &mut this.editor {
                            ed.picker_open = !ed.picker_open;
                        }
                        cx.notify();
                    })),
            );

        let fields: AnyElement = match kind {
            ActionType::Link => v_flex()
                .gap_2()
                .child(field_label("URL", cx))
                .child(Input::new(&e.url))
                .child(hint("Ohne https:// wird es automatisch ergänzt.", cx))
                .into_any_element(),
            ActionType::Exe => v_flex()
                .gap_2()
                .child(field_label("Datei, Programm oder Verknüpfung", cx))
                .child(
                    h_flex().gap_2().child(div().flex_1().child(Input::new(&e.exe))).child(
                        Button::new("browse")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .on_click(cx.listener(|this, _, window, cx| this.browse_exe(window, cx))),
                    ),
                )
                .child(div().h_2())
                .child(field_label("Fenster fokussieren (optional)", cx))
                .child(Input::new(&e.focus))
                .child(hint("Ist ein Fenster mit diesem Titelteil offen, wird es nach vorne geholt statt neu gestartet.", cx))
                .into_any_element(),
            ActionType::Hotkey => v_flex()
                .gap_2()
                .child(field_label("Tastenkombination", cx))
                .child(Input::new(&e.hotkey))
                .child(hint(
                    "Beispiele: ctrl+shift+m · alt+f4 · win+left · ctrl+plus\nModifier: ctrl, shift, alt, altgr, win · Tasten: a–z, 0–9, f1–f24, enter, space, …",
                    cx,
                ))
                .into_any_element(),
            ActionType::HomeAssistant => {
                let mut seg = h_flex().gap_2();
                for action in HA_ACTIONS {
                    seg = seg.child(chip(SharedString::from(format!("ha-{action}")), action, Category::SmartHome.color(), e.ha_action == action, window, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.ha_action = action;
                            }
                            cx.notify();
                        }),
                    ));
                }
                v_flex()
                    .gap_2()
                    .child(field_label("Entity-ID", cx))
                    .child(Input::new(&e.entity))
                    .child(hint("Home Assistant → Einstellungen → Entitäten", cx))
                    .child(div().h_2())
                    .child(field_label("Aktion", cx))
                    .child(seg)
                    .into_any_element()
            }
            ActionType::DiscordJoin => v_flex()
                .gap_2()
                .child(field_label("Sprachkanal-ID", cx))
                .child(Input::new(&e.channel))
                .child(hint("Discord: Entwicklermodus aktivieren, dann Rechtsklick auf den Kanal → ID kopieren.", cx))
                .into_any_element(),
            ActionType::AudioDevice | ActionType::AudioToggle => {
                let toggle = kind == ActionType::AudioToggle;
                let selected_ids = [e.device.clone(), e.toggle_a.clone(), e.toggle_b.clone()];
                let devices: Vec<_> = devices
                    .into_iter()
                    .filter(|d| d.active || selected_ids.iter().any(|s| s.as_deref() == Some(d.id.as_str())))
                    .collect();
                let mut list = v_flex().gap_1();
                if devices.is_empty() {
                    list = list.child(hint("Keine aktiven Ausgabegeräte gefunden.", cx));
                }
                for (i, d) in devices.iter().enumerate() {
                    let id = d.id.clone();
                    let row = h_flex()
                        .gap_2()
                        .items_center()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .child(Icon::new(IconName::Inbox).size_4().text_color(color(Category::Audio.color())))
                        .child(div().flex_1().text_sm().truncate().child(d.name.clone()))
                        .when(!d.active, |r| r.child(hint("getrennt", cx)));
                    let row = if toggle {
                        let is_a = e.toggle_a.as_deref() == Some(id.as_str());
                        let is_b = e.toggle_b.as_deref() == Some(id.as_str());
                        let (ida, idb) = (id.clone(), id.clone());
                        row.child(chip(("dev-a", i), "A", Category::Audio.color(), is_a, window, cx).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.toggle_a = Some(ida.clone());
                            }
                            cx.notify();
                        })))
                        .child(chip(("dev-b", i), "B", Category::Audio.color(), is_b, window, cx).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                ed.toggle_b = Some(idb.clone());
                            }
                            cx.notify();
                        })))
                        .into_any_element()
                    } else {
                        let selected = e.device.as_deref() == Some(id.as_str());
                        row.id(("dev", i))
                            .cursor_pointer()
                            .when(selected, |r| r.border_color(color(Category::Audio.color())).bg(color(Category::Audio.color()).opacity(0.1)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(ed) = &mut this.editor {
                                    ed.device = Some(id.clone());
                                }
                                cx.notify();
                            }))
                            .into_any_element()
                    };
                    list = list.child(row);
                }
                v_flex()
                    .gap_2()
                    .child(field_label(if toggle { "Zwischen Gerät A und B wechseln" } else { "Ausgabegerät" }, cx))
                    .child(list)
                    .into_any_element()
            }
            other => hint(other.hint(), cx).into_any_element(),
        };

        let editor_seq = self.editor_seq;
        let scroll = self.scroll_editor.clone();
        let types = enter(div().child(types), SharedString::from(format!("types-{editor_seq}-{picker_open}")), 0., 6., 220);
        let fields = enter(div().child(fields), SharedString::from(format!("fields-{editor_seq}-{index}-{kind:?}")), 0., 6., 220);
        let panel_el = panel(cx)
            .w(px(360.))
            .flex_none()
            .max_h_full()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_lg().font_semibold().child(format!("Taste {}", index + 1)))
                    .child(Button::new("close-editor").ghost().small().icon(IconName::Close).on_click(cx.listener(|this, _, _, cx| {
                        this.editor = None;
                        cx.notify();
                    }))),
            )
            .child(
                div()
                    .id("editor-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll.handle())
                    .child(scroll.content(
                        v_flex()
                            .gap_5()
                            .child(current)
                            .when(picker_open, |d| d.child(types))
                            .when(!picker_open, |d| d.child(fields)),
                        cx,
                    )),
            )
            .when_some(e.error.clone(), |d, err| {
                d.child(
                    h_flex()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(color(RED).opacity(0.12))
                        .text_sm()
                        .text_color(color(RED))
                        .child(Icon::new(IconName::CircleAlert).size_4())
                        .child(err),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("test-action")
                            .outline()
                            .icon(IconName::Play)
                            .label("Testen")
                            .on_click(cx.listener(|this, _, _, cx| this.test_editor(cx))),
                    )
                    .child(div().flex_1())
                    .child(Button::new("cancel-editor").ghost().label("Abbrechen").on_click(cx.listener(|this, _, _, cx| {
                        this.editor = None;
                        cx.notify();
                    })))
                    .child(Button::new("save-editor").primary().label("Speichern").on_click(cx.listener(|this, _, _, cx| this.save_editor(cx)))),
            );
        enter(panel_el, ("editor-in", editor_seq), 28., 0., 280).into_any_element()
    }

    fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state.read(cx);
        let theme_pref = state.settings.theme;
        let (a_label, a_dot) = arduino_status(&state.arduino);
        let (d_label, d_dot) = discord_status(state.discord_status);
        let data_dir = state.store.dir().display().to_string();

        let mut theme_seg = h_flex().gap_2();
        for (i, (pref, label)) in [(ThemePref::System, "System"), (ThemePref::Light, "Hell"), (ThemePref::Dark, "Dunkel")]
            .into_iter()
            .enumerate()
        {
            theme_seg = theme_seg.child(chip(("theme", i), label, 0x6366f1, theme_pref == pref, window, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.state.update(cx, |s, cx| s.set_theme(pref, cx));
                },
            )));
        }

        let card_header = |title: &'static str, subtitle: &'static str, cx: &App| {
            v_flex()
                .gap_1()
                .child(div().text_base().font_semibold().child(title))
                .child(hint(subtitle, cx))
        };

        let ha_status = match &self.settings.ha_status {
            HaStatus::Idle => div(),
            HaStatus::Testing => hint("Teste Verbindung …", cx),
            HaStatus::Ok => div().text_sm().text_color(color(GREEN)).child("✓ Verbindung erfolgreich"),
            HaStatus::Err(e) => div().text_sm().text_color(color(RED)).child(format!("✗ {e}")),
        };

        let scroll = self.scroll_settings.clone();
        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll.handle())
            .child(scroll.content(
            v_flex()
                .w_full()
                .max_w(px(760.))
                .p_8()
                .gap_6()
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_2xl().font_semibold().child("Einstellungen"))
                        .child(div().text_sm().text_color(theme.muted_foreground).child("Dienste, Darstellung und Systemstart")),
                )
                // General
                .child(
                    panel(cx)
                        .child(card_header("Allgemein", "RustDeck läuft im Hintergrund weiter, wenn du das Fenster schließt.", cx))
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    v_flex()
                                        .child(field_label("Mit Windows starten", cx))
                                        .child(hint("Startet unsichtbar im Infobereich.", cx)),
                                )
                                .child(
                                    Switch::new("autostart")
                                        .checked(self.settings.autostart)
                                        .on_click(cx.listener(|this, checked: &bool, _, cx| this.set_autostart(*checked, cx))),
                                ),
                        )
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(field_label("Darstellung", cx))
                                .child(theme_seg),
                        ),
                )
                // Arduino
                .child(
                    panel(cx)
                        .child(card_header("Deck (Arduino)", "Wird automatisch an jedem USB-COM-Port gesucht.", cx))
                        .child(status_pill(a_label, a_dot, cx))
                        .child(hint(
                            "Pins: Encoder CLK/DT/SW = 5/4/3 · Tasten 1–7 = 6–12 · Tasten 8–9 = A0/A1 · Media = 2",
                            cx,
                        )),
                )
                // Discord
                .child(
                    panel(cx)
                        .child(
                            h_flex()
                                .justify_between()
                                .items_start()
                                .child(card_header("Discord", "Stummschalten, taub stellen, Kanäle wechseln über Discord RPC.", cx))
                                .child(status_pill(d_label, d_dot, cx)),
                        )
                        .child(v_flex().gap_2().child(field_label("Client ID", cx)).child(Input::new(&self.settings.discord_id)))
                        .child(
                            v_flex()
                                .gap_2()
                                .child(field_label("Client Secret", cx))
                                .child(Input::new(&self.settings.discord_secret).mask_toggle()),
                        )
                        .child(hint(
                            "discord.com/developers/applications → deine App → OAuth2. Redirect-URI „http://localhost“ hinzufügen.",
                            cx,
                        ))
                        .child(
                            h_flex()
                                .gap_2()
                                .justify_end()
                                .child(
                                    Button::new("discord-disconnect")
                                        .ghost()
                                        .label("Trennen")
                                        .on_click(cx.listener(|this, _, _, cx| this.state.read(cx).discord.disconnect())),
                                )
                                .child(
                                    Button::new("discord-save")
                                        .primary()
                                        .label("Speichern & verbinden")
                                        .on_click(cx.listener(|this, _, _, cx| this.save_discord(cx))),
                                ),
                        ),
                )
                // Home Assistant
                .child(
                    panel(cx)
                        .child(card_header("Home Assistant", "Lichter, Schalter & Szenen per Taste steuern.", cx))
                        .child(v_flex().gap_2().child(field_label("URL", cx)).child(Input::new(&self.settings.ha_url)))
                        .child(
                            v_flex()
                                .gap_2()
                                .child(field_label("Long-Lived Access Token", cx))
                                .child(Input::new(&self.settings.ha_token).mask_toggle()),
                        )
                        .child(hint("Home Assistant → Profil → Sicherheit → Langlebige Zugangstoken.", cx))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(ha_status)
                                .child(div().flex_1())
                                .child(
                                    Button::new("ha-test")
                                        .outline()
                                        .label("Verbindung testen")
                                        .loading(self.settings.ha_status == HaStatus::Testing)
                                        .on_click(cx.listener(|this, _, _, cx| this.test_ha(cx))),
                                )
                                .child(Button::new("ha-save").primary().label("Speichern").on_click(cx.listener(|this, _, _, cx| this.save_ha(cx)))),
                        ),
                )
                // Data
                .child(
                    panel(cx)
                        .child(card_header("Daten", "Profile und Zugangsdaten (Secrets sind mit Windows DPAPI verschlüsselt).", cx))
                        .child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(div().flex_1().text_sm().font_family("Consolas").truncate().child(data_dir.clone()))
                                .child(Button::new("open-data").outline().icon(IconName::FolderOpen).label("Öffnen").on_click(
                                    move |_, _, _| {
                                        let _ = win::shell_open(&data_dir);
                                    },
                                )),
                        ),
                ),
            cx))
    }
}

fn short(name: &str) -> String {
    crate::model::shorten(name, 14)
}

fn logo() -> impl IntoElement {
    let dot = |c: u32| div().size(px(6.)).rounded(px(2.)).bg(color(c));
    let row = |center: bool| {
        h_flex().gap(px(2.)).child(dot(0xffffff)).child(dot(if center { 0x22d3ee } else { 0xffffff })).child(dot(0xffffff))
    };
    v_flex()
        .size(px(34.))
        .rounded(px(9.))
        .items_center()
        .justify_center()
        .gap(px(2.))
        .bg(linear_gradient(180., linear_color_stop(color(0x818cf8), 0.), linear_color_stop(color(0x4f46e5), 1.)))
        .child(row(false))
        .child(row(true))
        .child(row(false))
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let content: AnyElement = match self.page {
            Page::Deck => self.render_deck(window, cx).into_any_element(),
            Page::Settings => self.render_settings(window, cx).into_any_element(),
        };
        let content = enter(div().size_full().child(content), ("page", self.page_seq), 0., 10., 260);
        h_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_sidebar(window, cx))
            .child(div().flex_1().h_full().min_w_0().child(content))
    }
}
