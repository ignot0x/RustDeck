//! Runs button actions on a dedicated worker thread so that a slow action
//! (network, process start) never blocks the serial reader or the UI.

use std::sync::{Arc, Mutex, mpsc};

use async_channel::Sender;

use crate::discord::{Discord, DiscordAction};
use crate::events::{AppEvent, Toast};
use crate::model::{ActionType, ButtonAction, HaAuth};
use crate::{audio, homeassistant, win};

pub enum Job {
    Action(ButtonAction),
    /// Positive = volume up, negative = down.
    VolumeSteps(i32),
    ToggleMute,
    PlayPause,
}

#[derive(Clone)]
pub struct Executor {
    tx: mpsc::Sender<Job>,
}

impl Executor {
    pub fn spawn(discord: Discord, ha: Arc<Mutex<HaAuth>>, events: Sender<AppEvent>) -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("executor".into())
            .spawn(move || {
                for job in rx {
                    if let Err(msg) = run(job, &discord, &ha) {
                        let _ = events.send_blocking(AppEvent::Toast(Toast::Error(msg)));
                    }
                }
            })
            .expect("executor thread");
        Executor { tx }
    }

    pub fn submit(&self, job: Job) {
        let _ = self.tx.send(job);
    }
}

fn run(job: Job, discord: &Discord, ha: &Mutex<HaAuth>) -> Result<(), String> {
    match job {
        Job::VolumeSteps(n) => {
            let vk = if n > 0 { win::VK_VOL_UP } else { win::VK_VOL_DOWN };
            for _ in 0..n.unsigned_abs() {
                win::tap_key(vk);
            }
            Ok(())
        }
        Job::ToggleMute => {
            win::tap_key(win::VK_VOL_MUTE);
            Ok(())
        }
        Job::PlayPause => {
            win::tap_key(win::VK_MEDIA_PLAY_PAUSE_);
            Ok(())
        }
        Job::Action(a) => execute(&a, discord, ha),
    }
}

fn execute(a: &ButtonAction, discord: &Discord, ha: &Mutex<HaAuth>) -> Result<(), String> {
    let value = a.value.trim();
    match a.kind {
        ActionType::None => Ok(()),
        ActionType::Link => win::shell_open(&win::normalize_url(value)),
        ActionType::Exe => {
            if let Some(hint) = a.focus.as_deref().filter(|h| !h.trim().is_empty()) {
                if win::focus_window(hint) {
                    return Ok(());
                }
            }
            win::shell_open(value)
        }
        ActionType::PlayPause => Ok(win::tap_key(win::VK_MEDIA_PLAY_PAUSE_)),
        ActionType::NextTrack => Ok(win::tap_key(win::VK_MEDIA_NEXT)),
        ActionType::PrevTrack => Ok(win::tap_key(win::VK_MEDIA_PREV)),
        ActionType::Stop => Ok(win::tap_key(win::VK_MEDIA_STOP_)),
        ActionType::Mute => Ok(win::tap_key(win::VK_VOL_MUTE)),
        ActionType::Hotkey => {
            let keys = win::parse_hotkey(value).map_err(|e| format!("Tastenkürzel: {e}"))?;
            win::send_chord(&keys);
            Ok(())
        }
        ActionType::DiscordMute => Ok(discord.run(DiscordAction::ToggleMute)),
        ActionType::DiscordDeafen => Ok(discord.run(DiscordAction::ToggleDeafen)),
        ActionType::DiscordLeave => Ok(discord.run(DiscordAction::Leave)),
        ActionType::DiscordJoin => Ok(discord.run(DiscordAction::Join(value.to_string()))),
        ActionType::HomeAssistant => {
            let auth = ha.lock().map(|g| g.clone()).unwrap_or_default();
            homeassistant::call_service(&auth, value, a.ha_action.as_deref().unwrap_or("toggle"))
                .map_err(|e| format!("Home Assistant: {e}"))
        }
        ActionType::AudioDevice => audio::set_default_output(value),
        ActionType::AudioToggle => {
            let (a, b) = value.split_once('|').ok_or("Zwei Geräte auswählen")?;
            audio::toggle_output(a, b)
        }
    }
}
