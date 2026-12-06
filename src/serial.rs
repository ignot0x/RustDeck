//! Finds the deck on a COM port and forwards its messages.
//!
//! Fixes compared to ConsoleDeck:
//! * The port that answered the `WHO` handshake is kept open. ConsoleDeck closed
//!   it and opened it again, which resets the Arduino a second time (DTR) and
//!   loses two seconds plus every key press in that window.
//! * Bluetooth COM ports are skipped (opening them can block for a long time),
//!   USB ports with known Arduino/USB-serial vendor ids are probed first.
//! * Partial lines across read timeouts are kept instead of being dropped.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use async_channel::Sender;
use serialport::{ClearBuffer, SerialPort, SerialPortType};

use crate::events::{AppEvent, ArduinoStatus, DeviceEvent};

const BAUD: u32 = 9600;
const KNOWN_VIDS: [u16; 6] = [0x2341, 0x2A03, 0x1A86, 0x0403, 0x10C4, 0x239A];

pub fn spawn(tx: Sender<AppEvent>) {
    std::thread::Builder::new()
        .name("serial".into())
        .spawn(move || run(tx))
        .expect("serial thread");
}

fn run(tx: Sender<AppEvent>) {
    loop {
        let _ = tx.send_blocking(AppEvent::Arduino(ArduinoStatus::Searching));
        match find_deck() {
            Some((name, port)) => {
                let _ = tx.send_blocking(AppEvent::Arduino(ArduinoStatus::Connected(name.clone())));
                read_loop(&name, port, &tx);
                log::info!("Verbindung zu {name} verloren");
                let _ = tx.send_blocking(AppEvent::Arduino(ArduinoStatus::Disconnected));
                std::thread::sleep(Duration::from_secs(2));
            }
            None => std::thread::sleep(Duration::from_secs(4)),
        }
        if tx.is_closed() {
            return;
        }
    }
}

fn find_deck() -> Option<(String, Box<dyn SerialPort>)> {
    let mut ports = serialport::available_ports().ok()?;
    ports.retain(|p| !matches!(p.port_type, SerialPortType::BluetoothPort));
    ports.sort_by_key(|p| match &p.port_type {
        SerialPortType::UsbPort(usb) if KNOWN_VIDS.contains(&usb.vid) => 0,
        SerialPortType::UsbPort(_) => 1,
        _ => 2,
    });
    ports.into_iter().find_map(|p| probe(&p.port_name).map(|port| (p.port_name, port)))
}

fn probe(name: &str) -> Option<Box<dyn SerialPort>> {
    let mut port = serialport::new(name, BAUD).timeout(Duration::from_millis(300)).open().ok()?;
    let _ = port.write_data_terminal_ready(true);
    // Opening the port resets classic Arduinos; give the bootloader time.
    std::thread::sleep(Duration::from_millis(2000));
    let _ = port.clear(ClearBuffer::Input);
    port.write_all(b"WHO\n").ok()?;
    let _ = port.flush();

    let deadline = Instant::now() + Duration::from_millis(2500);
    let mut lines = LineBuffer::default();
    let mut buf = [0u8; 128];
    while Instant::now() < deadline {
        match port.read(&mut buf) {
            Ok(n) if n > 0 => {
                for line in lines.push(&buf[..n]) {
                    if line == "CONSOLEDECK" {
                        return Some(port);
                    }
                }
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => return None,
        }
    }
    None
}

fn read_loop(name: &str, mut port: Box<dyn SerialPort>, tx: &Sender<AppEvent>) {
    let _ = port.set_timeout(Duration::from_millis(500));
    let mut last_check = Instant::now();
    let mut lines = LineBuffer::default();
    let mut buf = [0u8; 256];
    loop {
        match port.read(&mut buf) {
            Ok(0) => {}
            Ok(n) => {
                for line in lines.push(&buf[..n]) {
                    if let Some(ev) = parse_line(&line) {
                        if tx.send_blocking(AppEvent::Device(ev)).is_err() {
                            return;
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                // Unplugging doesn't always produce a read error on Windows,
                // so check every few seconds whether the port still exists.
                if last_check.elapsed() > Duration::from_secs(3) {
                    last_check = Instant::now();
                    let present = serialport::available_ports()
                        .map(|ps| ps.iter().any(|p| p.port_name == name))
                        .unwrap_or(true);
                    if !present {
                        return;
                    }
                }
            }
            Err(_) => return,
        }
    }
}

pub fn parse_line(line: &str) -> Option<DeviceEvent> {
    if let Some(v) = line.strip_prefix("VOLUME_") {
        return v.trim().parse().ok().map(DeviceEvent::Volume);
    }
    if let Some(n) = line.strip_prefix("BUTTON_") {
        let n: usize = n.trim().parse().ok()?;
        return (1..=crate::model::BUTTON_COUNT).contains(&n).then(|| DeviceEvent::Button(n - 1));
    }
    match line {
        "MUTE" => Some(DeviceEvent::Mute),
        "MEDIA" => Some(DeviceEvent::Media),
        _ => None,
    }
}

#[derive(Default)]
struct LineBuffer(Vec<u8>);

impl LineBuffer {
    fn push(&mut self, data: &[u8]) -> Vec<String> {
        self.0.extend_from_slice(data);
        let mut out = Vec::new();
        while let Some(pos) = self.0.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.0.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&line).trim().to_string();
            if !text.is_empty() {
                out.push(text);
            }
        }
        if self.0.len() > 1024 {
            self.0.clear(); // garbage without newlines – don't grow forever
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let mut b = LineBuffer::default();
        assert!(b.push(b"BUTT").is_empty());
        assert_eq!(b.push(b"ON_3\r\nMUTE\r\n"), vec!["BUTTON_3", "MUTE"]);
        assert_eq!(parse_line("BUTTON_3"), Some(DeviceEvent::Button(2)));
        assert_eq!(parse_line("BUTTON_10"), None);
        assert_eq!(parse_line("VOLUME_-4"), Some(DeviceEvent::Volume(-4)));
    }
}
