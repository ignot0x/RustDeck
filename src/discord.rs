//! Discord RPC over the local IPC named pipe.
//!
//! Everything runs on one worker thread that owns the connection, so there are
//! no races between the watchdog, button presses and the settings page (in
//! ConsoleDeck all three could touch the same client concurrently).
//! Improvements:
//! * A dead connection is detected by the watchdog instead of only on the next press.
//! * A press while disconnected reconnects and is then executed instead of
//!   being dropped silently.
//! * Errors from Discord (`evt: ERROR`) are reported instead of ignored.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use async_channel::Sender;
use serde_json::{Value, json};

use crate::config::Store;
use crate::events::{AppEvent, DiscordStatus, Toast};
use crate::model::DiscordAuth;

#[derive(Debug, Clone)]
pub enum DiscordAction {
    ToggleMute,
    ToggleDeafen,
    Leave,
    Join(String),
}

enum Cmd {
    /// (Re)connect. `interactive` allows the OAuth popup and reports errors.
    Connect { interactive: bool },
    Disconnect,
    Run(DiscordAction),
}

#[derive(Clone)]
pub struct Discord {
    tx: mpsc::Sender<Cmd>,
}

impl Discord {
    pub fn spawn(store: Store, events: Sender<AppEvent>) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("discord".into())
            .spawn(move || Worker { store, events, client: None, enabled: true }.run(rx))
            .expect("discord thread");
        let d = Discord { tx };
        d.connect(false);
        d
    }

    pub fn connect(&self, interactive: bool) {
        let _ = self.tx.send(Cmd::Connect { interactive });
    }

    pub fn disconnect(&self) {
        let _ = self.tx.send(Cmd::Disconnect);
    }

    pub fn run(&self, action: DiscordAction) {
        let _ = self.tx.send(Cmd::Run(action));
    }
}

struct Worker {
    store: Store,
    events: Sender<AppEvent>,
    client: Option<Ipc>,
    /// false after an explicit disconnect – then the watchdog stays quiet.
    enabled: bool,
}

impl Worker {
    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        loop {
            match rx.recv_timeout(Duration::from_secs(15)) {
                Ok(Cmd::Connect { interactive }) => {
                    self.enabled = true;
                    self.client = None;
                    self.connect(interactive, true);
                }
                Ok(Cmd::Disconnect) => {
                    self.enabled = false;
                    self.client = None;
                    self.status(DiscordStatus::Disconnected);
                }
                Ok(Cmd::Run(action)) => self.execute(action),
                Err(RecvTimeoutError::Timeout) => self.watchdog(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn status(&self, s: DiscordStatus) {
        let _ = self.events.send_blocking(AppEvent::Discord(s));
    }

    fn toast(&self, t: Toast) {
        let _ = self.events.send_blocking(AppEvent::Toast(t));
    }

    fn watchdog(&mut self) {
        if let Some(client) = &mut self.client {
            if client.ping().is_err() {
                self.client = None;
                self.status(DiscordStatus::Disconnected);
            }
        } else if self.enabled {
            // Quiet retry: only report a status change when it succeeds.
            self.connect(false, false);
        }
    }

    fn execute(&mut self, action: DiscordAction) {
        if self.client.is_none() {
            self.connect(false, true);
        }
        let Some(client) = &mut self.client else {
            self.toast(Toast::Error("Discord ist nicht verbunden".into()));
            return;
        };
        if let Err(err) = run_action(client, &action) {
            // Maybe Discord restarted – reconnect once and retry.
            self.client = None;
            self.connect(false, true);
            match &mut self.client {
                Some(client) => {
                    if let Err(err) = run_action(client, &action) {
                        self.toast(Toast::Error(format!("Discord: {err}")));
                    }
                }
                None => self.toast(Toast::Error(format!("Discord: {err}"))),
            }
        }
    }

    fn connect(&mut self, interactive: bool, announce: bool) {
        let mut auth = self.store.load_discord();
        if auth.client_id.trim().is_empty() {
            if announce {
                self.status(DiscordStatus::Disconnected);
            }
            return;
        }
        if announce {
            self.status(DiscordStatus::Connecting);
        }
        match self.try_connect(&mut auth, interactive) {
            Ok(client) => {
                self.client = Some(client);
                self.status(DiscordStatus::Connected);
                if interactive {
                    self.toast(Toast::Success("Mit Discord verbunden".into()));
                }
            }
            Err(err) => {
                log::info!("Discord-Verbindung fehlgeschlagen: {err}");
                if announce {
                    self.status(DiscordStatus::Disconnected);
                }
                if interactive {
                    self.toast(Toast::Error(format!("Discord: {err}")));
                }
            }
        }
    }

    fn try_connect(&self, auth: &mut DiscordAuth, interactive: bool) -> Result<Ipc> {
        let mut client = Ipc::connect(&auth.client_id)?;

        if let Some(token) = auth.access_token.clone() {
            if client.authenticate(&token).is_ok() {
                return Ok(client);
            }
        }
        if auth.refresh_token.is_some() && !auth.client_secret.is_empty() {
            if let Ok(()) = refresh(auth) {
                if client.authenticate(auth.access_token.as_deref().unwrap_or_default()).is_ok() {
                    let _ = self.store.save_discord(auth);
                    return Ok(client);
                }
            }
        }
        if !interactive {
            bail!("nicht autorisiert");
        }
        if auth.client_secret.is_empty() {
            bail!("Client Secret fehlt");
        }
        self.status(DiscordStatus::Authorizing);
        let code = client.authorize(&auth.client_id)?;
        exchange_code(auth, &code)?;
        client.authenticate(auth.access_token.as_deref().unwrap_or_default())?;
        self.store.save_discord(auth)?;
        Ok(client)
    }
}

fn run_action(c: &mut Ipc, action: &DiscordAction) -> Result<()> {
    match action {
        DiscordAction::ToggleMute => {
            let s = c.command("GET_VOICE_SETTINGS", json!({}))?;
            let muted = s["data"]["mute"].as_bool().unwrap_or(false);
            c.command("SET_VOICE_SETTINGS", json!({ "mute": !muted }))?;
        }
        DiscordAction::ToggleDeafen => {
            let s = c.command("GET_VOICE_SETTINGS", json!({}))?;
            let deaf = s["data"]["deaf"].as_bool().unwrap_or(false);
            c.command("SET_VOICE_SETTINGS", json!({ "deaf": !deaf }))?;
        }
        DiscordAction::Leave => {
            c.command("SELECT_VOICE_CHANNEL", json!({ "channel_id": null }))?;
        }
        DiscordAction::Join(id) => {
            c.command("SELECT_VOICE_CHANNEL", json!({ "channel_id": id, "force": true }))?;
        }
    }
    Ok(())
}

const TOKEN_URL: &str = "https://discord.com/api/oauth2/token";

fn refresh(auth: &mut DiscordAuth) -> Result<()> {
    let refresh = auth.refresh_token.clone().unwrap_or_default();
    let resp = post_form(&[
        ("client_id", auth.client_id.as_str()),
        ("client_secret", auth.client_secret.as_str()),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.as_str()),
    ])?;
    apply_tokens(auth, &resp)
}

fn exchange_code(auth: &mut DiscordAuth, code: &str) -> Result<()> {
    let resp = post_form(&[
        ("client_id", auth.client_id.as_str()),
        ("client_secret", auth.client_secret.as_str()),
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", "http://localhost"),
    ])?;
    apply_tokens(auth, &resp)
}

fn post_form(fields: &[(&str, &str)]) -> Result<Value> {
    let mut resp = ureq::post(TOKEN_URL)
        .config()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .send_form(fields.iter().copied())?;
    Ok(resp.body_mut().read_json::<Value>()?)
}

fn apply_tokens(auth: &mut DiscordAuth, resp: &Value) -> Result<()> {
    let access = resp["access_token"].as_str().ok_or_else(|| {
        anyhow!(
            "Token abgelehnt: {}",
            resp["error_description"].as_str().or(resp["error"].as_str()).unwrap_or("unbekannter Fehler")
        )
    })?;
    auth.access_token = Some(access.to_string());
    if let Some(r) = resp["refresh_token"].as_str() {
        auth.refresh_token = Some(r.to_string());
    }
    Ok(())
}

// ── IPC transport ─────────────────────────────────────────────────────────

struct Ipc {
    pipe: File,
}

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;

impl Ipc {
    fn connect(client_id: &str) -> Result<Ipc> {
        for i in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{i}");
            let Ok(pipe) = OpenOptions::new().read(true).write(true).open(&path) else { continue };
            let mut ipc = Ipc { pipe };
            if ipc.write(OP_HANDSHAKE, &json!({ "v": 1, "client_id": client_id })).is_err() {
                continue;
            }
            match ipc.read() {
                Ok((_, v)) if v["evt"] == "READY" => return Ok(ipc),
                Ok((_, v)) => {
                    if let Some(msg) = v["message"].as_str() {
                        bail!("{msg}");
                    }
                }
                Err(_) => continue,
            }
        }
        bail!("Discord läuft nicht")
    }

    fn write(&mut self, op: u32, data: &Value) -> Result<()> {
        let payload = serde_json::to_vec(data)?;
        let mut frame = Vec::with_capacity(8 + payload.len());
        frame.extend_from_slice(&op.to_le_bytes());
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(&payload);
        self.pipe.write_all(&frame)?;
        Ok(())
    }

    fn read(&mut self) -> Result<(u32, Value)> {
        let mut header = [0u8; 8];
        self.pipe.read_exact(&mut header)?;
        let op = u32::from_le_bytes(header[..4].try_into()?);
        let len = u32::from_le_bytes(header[4..].try_into()?) as usize;
        if len > 1 << 20 {
            bail!("ungültiges Paket");
        }
        let mut data = vec![0u8; len];
        self.pipe.read_exact(&mut data)?;
        Ok((op, serde_json::from_slice(&data)?))
    }

    fn command(&mut self, cmd: &str, args: Value) -> Result<Value> {
        let nonce = uuid::Uuid::new_v4().to_string();
        self.write(OP_FRAME, &json!({ "cmd": cmd, "args": args, "nonce": nonce }))?;
        loop {
            let (op, v) = self.read()?;
            if op == 2 {
                bail!("Verbindung von Discord geschlossen");
            }
            if v["nonce"] == nonce.as_str() {
                if v["evt"] == "ERROR" {
                    bail!("{}", v["data"]["message"].as_str().unwrap_or("Fehler"));
                }
                return Ok(v);
            }
        }
    }

    fn authenticate(&mut self, token: &str) -> Result<()> {
        self.command("AUTHENTICATE", json!({ "access_token": token })).map(|_| ())
    }

    fn authorize(&mut self, client_id: &str) -> Result<String> {
        let v = self.command(
            "AUTHORIZE",
            json!({ "client_id": client_id, "scopes": ["rpc", "rpc.voice.read", "rpc.voice.write"] }),
        )?;
        v["data"]["code"].as_str().map(str::to_string).ok_or_else(|| anyhow!("Autorisierung abgelehnt"))
    }

    /// Non-blocking liveness check: a closed pipe makes PeekNamedPipe fail.
    fn ping(&mut self) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Pipes::PeekNamedPipe;
        let handle = HANDLE(self.pipe.as_raw_handle() as _);
        unsafe { PeekNamedPipe(handle, None, 0, None, None, None)? };
        Ok(())
    }
}
