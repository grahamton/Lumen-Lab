//! MIDI input engine with 1 Hz background hotplug scanning and WebMIDI-compatible message filtering.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded};
use midir::{Ignore, MidiInput, MidiInputConnection};
use parking_lot::Mutex;

const SCAN_INTERVAL: Duration = Duration::from_secs(1);
const EVENT_CHANNEL_CAPACITY: usize = 256;
const PORTS_CHANNEL_CAPACITY: usize = 16;

/// Supported MIDI message kinds matching `MidiManager.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MidiMsgKind {
    NoteOn,
    NoteOff,
    Cc,
}

impl MidiMsgKind {
    /// Returns the exact JS mapping key segment (`"noteOn"`, `"noteOff"`, `"cc"`).
    pub fn as_key_str(self) -> &'static str {
        match self {
            Self::NoteOn => "noteOn",
            Self::NoteOff => "noteOff",
            Self::Cc => "cc",
        }
    }
}

/// Parsed MIDI event normalized to match `MidiManager.js`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MidiEvent {
    /// 1-indexed MIDI channel (`1..=16`).
    pub channel: u8,
    /// Message type (`NoteOn`, `NoteOff`, or `Cc`).
    pub kind: MidiMsgKind,
    /// Note number or CC number (`0..=127`).
    pub number: u8,
    /// Normalized data2 value (`0.0..=1.0`, `data2 / 127.0`).
    pub value_norm: f32,
    /// When it came in, as events wait for the next frame.
    pub at: Instant,
}

impl MidiEvent {
    /// Formats the Lumen Lab mapping key (`"${channel}-${type}-${note}"`, e.g. `"1-cc-20"`).
    pub fn mapping_key(&self) -> String {
        format!(
            "{}-{}-{}",
            self.channel,
            self.kind.as_key_str(),
            self.number
        )
    }
}

/// Connected MIDI input port metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiPortInfo {
    pub id: String,
    pub name: String,
}

/// Parses a raw MIDI byte slice into a [`MidiEvent`], strictly filtering to Note On, Note Off, and CC.
///
/// Drops system realtime/common messages (clock `0xF8`, active sensing `0xFE`, sysex `0xF0`, etc.),
/// pitch bend (`0xE0`), program change (`0xC0`), and aftertouch (`0xA0`/`0xD0`).
pub fn parse_midi_message(data: &[u8]) -> Option<MidiEvent> {
    if data.len() < 2 {
        return None;
    }

    let status = data[0];
    if status >= 0xF0 {
        return None;
    }

    let command = status & 0xF0;
    let channel = (status & 0x0F) + 1;
    let number = data[1] & 0x7F;
    let data2 = data.get(2).copied().unwrap_or(0) & 0x7F;

    let kind = match command {
        0x90 if data2 > 0 => MidiMsgKind::NoteOn,
        0x80 | 0x90 => MidiMsgKind::NoteOff,
        0xB0 => MidiMsgKind::Cc,
        _ => return None,
    };

    Some(MidiEvent {
        channel,
        kind,
        number,
        value_norm: f32::from(data2) / 127.0,
        at: Instant::now(),
    })
}

/// Background MIDI input manager that connects to all available inputs and polls for hotplug changes at 1 Hz.
pub struct MidiEngine {
    events_rx: Receiver<MidiEvent>,
    ports_rx: Receiver<Vec<MidiPortInfo>>,
    latest_ports: Arc<Mutex<Vec<MidiPortInfo>>>,
    stop_flag: Arc<AtomicBool>,
    scanner: Option<JoinHandle<()>>,
}

impl Default for MidiEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiEngine {
    /// Starts the MIDI engine and its 1 Hz hotplug scanner thread.
    pub fn new() -> Self {
        let (events_tx, events_rx) = bounded(EVENT_CHANNEL_CAPACITY);
        let (ports_tx, ports_rx) = bounded(PORTS_CHANNEL_CAPACITY);
        let latest_ports = Arc::new(Mutex::new(Vec::new()));
        let latest_ports_worker = Arc::clone(&latest_ports);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop_flag);

        let scanner = thread::Builder::new()
            .name("lumenlab-midi".to_string())
            .spawn(move || {
                run_midi_scanner(events_tx, ports_tx, latest_ports_worker, stop_worker);
            })
            .ok();

        Self {
            events_rx,
            ports_rx,
            latest_ports,
            stop_flag,
            scanner,
        }
    }

    /// Returns a cloneable receiver for incoming [`MidiEvent`]s.
    pub fn event_receiver(&self) -> Receiver<MidiEvent> {
        self.events_rx.clone()
    }

    /// Returns a cloneable receiver for MIDI input port list updates.
    pub fn ports_receiver(&self) -> Receiver<Vec<MidiPortInfo>> {
        self.ports_rx.clone()
    }

    /// Non-blocking drain of all queued [`MidiEvent`]s since the last poll.
    pub fn poll_events(&self) -> Vec<MidiEvent> {
        self.events_rx.try_iter().collect()
    }

    /// Returns the most recently scanned list of connected MIDI input ports.
    pub fn latest_ports(&self) -> Vec<MidiPortInfo> {
        self.latest_ports.lock().clone()
    }
}

impl Drop for MidiEngine {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.scanner.take() {
            let _ = handle.join();
        }
    }
}

fn run_midi_scanner(
    events_tx: Sender<MidiEvent>,
    ports_tx: Sender<Vec<MidiPortInfo>>,
    latest_ports: Arc<Mutex<Vec<MidiPortInfo>>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut connections: HashMap<String, MidiInputConnection<()>> = HashMap::new();
    let mut published_ports: Option<Vec<MidiPortInfo>> = None;

    while !stop_flag.load(Ordering::Relaxed) {
        if let Ok(mut scanner_in) = MidiInput::new("LumenLab-Scanner") {
            scanner_in.ignore(Ignore::All);
            let ports = scanner_in.ports();

            let mut seen_ids = HashSet::new();
            let mut current_infos = Vec::with_capacity(ports.len());
            let mut name_counts: HashMap<String, usize> = HashMap::new();

            for port in &ports {
                let name = scanner_in
                    .port_name(port)
                    .unwrap_or_else(|_| "Unknown MIDI Device".to_string());
                let count = name_counts.entry(name.clone()).or_insert(0);
                let id = if *count == 0 {
                    name.clone()
                } else {
                    format!("{name} #{count}")
                };
                *count += 1;

                seen_ids.insert(id.clone());
                current_infos.push(MidiPortInfo {
                    id: id.clone(),
                    name: name.clone(),
                });

                if let std::collections::hash_map::Entry::Vacant(entry) = connections.entry(id)
                    && let Ok(mut conn_in) = MidiInput::new("LumenLab-Input")
                {
                    // `Ignore::All` in midir ignores sysex, timing/clock (0xF8), and active sensing (0xFE).
                    conn_in.ignore(Ignore::All);
                    let tx = events_tx.clone();
                    let port_label = name.clone();
                    if let Ok(conn) = conn_in.connect(
                        port,
                        &port_label,
                        move |_stamp, message, ()| {
                            if let Some(ev) = parse_midi_message(message) {
                                let _ = tx.try_send(ev);
                            }
                        },
                        (),
                    ) {
                        log::info!("MIDI listener attached to: {name}");
                        entry.insert(conn);
                    }
                }
            }

            // Drop connections for ports that disappeared.
            connections.retain(|id, _| seen_ids.contains(id));

            let changed = published_ports.as_ref() != Some(&current_infos);
            if changed {
                *latest_ports.lock() = current_infos.clone();
                let _ = ports_tx.try_send(current_infos.clone());
                published_ports = Some(current_infos);
            }
        }

        // Sleep in short slices so Drop exits promptly instead of waiting up to 1s.
        let mut slept = Duration::ZERO;
        while slept < SCAN_INTERVAL && !stop_flag.load(Ordering::Relaxed) {
            let step = Duration::from_millis(50);
            thread::sleep(step);
            slept += step;
        }
    }

    connections.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_note_on_note_off_and_cc() {
        let cc = parse_midi_message(&[0xB0, 20, 127]).expect("CC should parse");
        assert_eq!(cc.channel, 1);
        assert_eq!(cc.kind, MidiMsgKind::Cc);
        assert_eq!(cc.number, 20);
        assert!((cc.value_norm - 1.0).abs() < 1e-6);
        assert_eq!(cc.mapping_key(), "1-cc-20");

        let note_on = parse_midi_message(&[0x92, 60, 64]).expect("NoteOn should parse");
        assert_eq!(note_on.channel, 3);
        assert_eq!(note_on.kind, MidiMsgKind::NoteOn);
        assert_eq!(note_on.number, 60);
        assert!((note_on.value_norm - (64.0 / 127.0)).abs() < 1e-6);
        assert_eq!(note_on.mapping_key(), "3-noteOn-60");

        // Note On with velocity 0 is normalized to Note Off.
        let note_off_zero =
            parse_midi_message(&[0x90, 60, 0]).expect("NoteOn vel=0 should be NoteOff");
        assert_eq!(note_off_zero.kind, MidiMsgKind::NoteOff);
        assert_eq!(note_off_zero.value_norm, 0.0);

        // Explicit Note Off (0x80).
        let note_off = parse_midi_message(&[0x8F, 72, 100]).expect("NoteOff should parse");
        assert_eq!(note_off.channel, 16);
        assert_eq!(note_off.kind, MidiMsgKind::NoteOff);
        assert_eq!(note_off.number, 72);
    }

    #[test]
    fn filters_clock_active_sensing_pitch_bend_and_short_messages() {
        assert_eq!(parse_midi_message(&[0xF8]), None); // MIDI Clock
        assert_eq!(parse_midi_message(&[0xF8, 0, 0]), None);
        assert_eq!(parse_midi_message(&[0xFE]), None); // Active Sensing
        assert_eq!(parse_midi_message(&[0xFE, 0, 0]), None);
        assert_eq!(parse_midi_message(&[0xF0, 0x7E, 0x7F, 0xF7]), None); // SysEx
        assert_eq!(parse_midi_message(&[0xE0, 0, 64]), None); // Pitch Bend
        assert_eq!(parse_midi_message(&[0xC0, 5]), None); // Program Change
        assert_eq!(parse_midi_message(&[0xA0, 60, 64]), None); // Poly Aftertouch
        assert_eq!(parse_midi_message(&[0xD0, 64]), None); // Channel Pressure
        assert_eq!(parse_midi_message(&[]), None);
        assert_eq!(parse_midi_message(&[0xB0]), None);
    }
}
