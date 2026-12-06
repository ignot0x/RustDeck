//! Data model. The JSON layout of a profile is kept compatible with ConsoleDeck,
//! so existing `profiles/*.json` files can be imported unchanged.

use serde::{Deserialize, Serialize};

pub const BUTTON_COUNT: usize = 9;

/// Stored as the same strings ConsoleDeck used; unknown strings become `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(from = "String", into = "&'static str")]
pub enum ActionType {
    #[default]
    None,
    Link,
    Exe,
    PlayPause,
    NextTrack,
    PrevTrack,
    Stop,
    Mute,
    Hotkey,
    DiscordMute,
    DiscordDeafen,
    DiscordLeave,
    DiscordJoin,
    HomeAssistant,
    AudioDevice,
    AudioToggle,
}

const TYPE_NAMES: [(ActionType, &str); 16] = [
    (ActionType::None, "none"),
    (ActionType::Link, "link"),
    (ActionType::Exe, "exe"),
    (ActionType::PlayPause, "play_pause"),
    (ActionType::NextTrack, "next_track"),
    (ActionType::PrevTrack, "prev_track"),
    (ActionType::Stop, "stop"),
    (ActionType::Mute, "mute"),
    (ActionType::Hotkey, "hotkey"),
    (ActionType::DiscordMute, "discord_mute"),
    (ActionType::DiscordDeafen, "discord_deafen"),
    (ActionType::DiscordLeave, "discord_leave"),
    (ActionType::DiscordJoin, "discord_join"),
    (ActionType::HomeAssistant, "homeassistant"),
    (ActionType::AudioDevice, "audio_device"),
    (ActionType::AudioToggle, "audio_toggle"),
];

impl From<String> for ActionType {
    fn from(s: String) -> Self {
        TYPE_NAMES.iter().find(|(_, n)| *n == s).map(|(t, _)| *t).unwrap_or_default()
    }
}

impl From<ActionType> for &'static str {
    fn from(t: ActionType) -> Self {
        TYPE_NAMES.iter().find(|(x, _)| *x == t).map(|(_, n)| *n).unwrap_or("none")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Launch,
    Media,
    System,
    Discord,
    SmartHome,
    Audio,
    Other,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Launch,
        Category::Media,
        Category::System,
        Category::Discord,
        Category::SmartHome,
        Category::Audio,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Launch => "Starten",
            Category::Media => "Medien",
            Category::System => "System",
            Category::Discord => "Discord",
            Category::SmartHome => "Home Assistant",
            Category::Audio => "Audio",
            Category::Other => "Sonstiges",
        }
    }

    /// Accent colour (RGB hex) used for chips and card markers.
    pub fn color(self) -> u32 {
        match self {
            Category::Launch => 0x0ea5e9,
            Category::Media => 0x6366f1,
            Category::System => 0xa855f7,
            Category::Discord => 0x5865f2,
            Category::SmartHome => 0xf59e0b,
            Category::Audio => 0x14b8a6,
            Category::Other => 0x71717a,
        }
    }

    pub fn types(self) -> &'static [ActionType] {
        use ActionType::*;
        match self {
            Category::Launch => &[Link, Exe],
            Category::Media => &[PlayPause, NextTrack, PrevTrack, Stop],
            Category::System => &[Mute, Hotkey],
            Category::Discord => &[DiscordMute, DiscordDeafen, DiscordLeave, DiscordJoin],
            Category::SmartHome => &[HomeAssistant],
            Category::Audio => &[AudioDevice, AudioToggle],
            Category::Other => &[None],
        }
    }
}

impl ActionType {
    pub fn category(self) -> Category {
        use ActionType::*;
        match self {
            Link | Exe => Category::Launch,
            PlayPause | NextTrack | PrevTrack | Stop => Category::Media,
            Mute | Hotkey => Category::System,
            DiscordMute | DiscordDeafen | DiscordLeave | DiscordJoin => Category::Discord,
            HomeAssistant => Category::SmartHome,
            AudioDevice | AudioToggle => Category::Audio,
            None => Category::Other,
        }
    }

    pub fn label(self) -> &'static str {
        use ActionType::*;
        match self {
            None => "Keine Aktion",
            Link => "Link öffnen",
            Exe => "Datei / App",
            PlayPause => "Play / Pause",
            NextTrack => "Nächster Titel",
            PrevTrack => "Vorheriger Titel",
            Stop => "Stopp",
            Mute => "System stumm",
            Hotkey => "Tastenkürzel",
            DiscordMute => "Mikro an/aus",
            DiscordDeafen => "Taub an/aus",
            DiscordLeave => "Kanal verlassen",
            DiscordJoin => "Kanal beitreten",
            HomeAssistant => "Entität steuern",
            AudioDevice => "Ausgabe setzen",
            AudioToggle => "Ausgabe wechseln",
        }
    }

    /// Short description shown for actions without extra input.
    pub fn hint(self) -> &'static str {
        use ActionType::*;
        match self {
            PlayPause => "Sendet die Medientaste Play/Pause.",
            NextTrack => "Springt zum nächsten Titel.",
            PrevTrack => "Springt zum vorherigen Titel.",
            Stop => "Sendet die Medientaste Stopp.",
            Mute => "Schaltet den Systemton stumm bzw. wieder an.",
            DiscordMute => "Schaltet dein Discord-Mikrofon stumm bzw. wieder an.",
            DiscordDeafen => "Schaltet Discord taub bzw. wieder an.",
            DiscordLeave => "Verlässt den aktuellen Discord-Sprachkanal.",
            None => "Diese Taste macht nichts.",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ButtonAction {
    #[serde(rename = "type", default)]
    pub kind: ActionType,
    #[serde(default)]
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ha_action: Option<String>,
}

impl ButtonAction {
    /// Short human readable summary for the deck card.
    pub fn preview(&self) -> String {
        match self.kind {
            ActionType::Exe => {
                let shown = self
                    .focus
                    .as_deref()
                    .filter(|f| !f.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| file_name(&self.value));
                shorten(&shown, 26)
            }
            ActionType::HomeAssistant => format!(
                "{} · {}",
                shorten(&self.value, 18),
                self.ha_action.as_deref().unwrap_or("toggle")
            ),
            ActionType::DiscordJoin if !self.value.is_empty() => {
                let n = self.value.len();
                format!("Kanal …{}", &self.value[n.saturating_sub(6)..])
            }
            // Device ids are meaningless to humans; the UI resolves names itself.
            ActionType::AudioDevice | ActionType::AudioToggle => String::new(),
            _ => shorten(&self.value, 26),
        }
    }
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

pub fn shorten(s: &str, max: usize) -> String {
    let s = s
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub type Profile = [ButtonAction; BUTTON_COUNT];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscordAuth {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HaAuth {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub active_profile: String,
    #[serde(default)]
    pub theme: ThemePref,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_consoledeck_profile() {
        let json = r#"{"type":"homeassistant","value":"light.x","ha_action":"turn_on"}"#;
        let a: ButtonAction = serde_json::from_str(json).unwrap();
        assert_eq!(a.kind, ActionType::HomeAssistant);
        assert_eq!(a.ha_action.as_deref(), Some("turn_on"));
        let unknown: ButtonAction = serde_json::from_str(r#"{"type":"whatever"}"#).unwrap();
        assert_eq!(unknown.kind, ActionType::None);
    }
}
