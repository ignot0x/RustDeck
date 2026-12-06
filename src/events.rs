//! Messages from background threads to the UI thread.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArduinoStatus {
    Searching,
    Connected(String),
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscordStatus {
    Disconnected,
    Connecting,
    /// Waiting for the user to confirm the authorization popup in Discord.
    Authorizing,
    Connected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceEvent {
    Button(usize),
    /// Absolute encoder counter as sent by the firmware.
    Volume(i32),
    Mute,
    Media,
}

#[derive(Debug, Clone)]
pub enum Toast {
    Info(String),
    Success(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    Arduino(ArduinoStatus),
    Device(DeviceEvent),
    Discord(DiscordStatus),
    Toast(Toast),
    ShowWindow,
    Quit,
}
