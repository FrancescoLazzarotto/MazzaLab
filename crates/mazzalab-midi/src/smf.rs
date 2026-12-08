//! Standard MIDI Files (format 0 and 1) read into a list of messages with
//! their time in seconds, tempo changes already worked out, and a player
//! that sends them in time.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// One message of a file: a channel message, or System Exclusive.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Seconds from the start of the file, at the file's own tempo.
    pub time: f64,
    pub bytes: Vec<u8>,
}

/// A file as a list of messages in time order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sequence {
    pub events: Vec<Event>,
    /// Seconds from the start to the end of the longest track.
    pub duration: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SmfError {
    #[error("not a MIDI file")]
    NotMidi,
    #[error("MIDI file format 2 (separate sequences) is not supported")]
    Format2,
    #[error("the MIDI file is damaged: {0}")]
    Damaged(&'static str),
}

/// What a track holds, at a position in ticks.
enum Item {
    Tempo(u32),
    Message(Vec<u8>),
    End,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], SmfError> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.data.len())
            .ok_or(SmfError::Damaged("it ends too soon"))?;
        let slice = &self.data[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn byte(&mut self) -> Result<u8, SmfError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, SmfError> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, SmfError> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// A variable-length quantity: seven bits a byte, up to four bytes.
    fn variable(&mut self) -> Result<u32, SmfError> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let byte = self.byte()?;
            value = (value << 7) | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(SmfError::Damaged("a length is too long"))
    }
}

/// Reads one track's items with their absolute position in ticks.
fn read_track(data: &[u8]) -> Result<Vec<(u64, Item)>, SmfError> {
    let mut reader = Reader { data, at: 0 };
    let mut items = Vec::new();
    let mut ticks = 0_u64;
    let mut running: Option<u8> = None;
    while reader.at < data.len() {
        ticks += u64::from(reader.variable()?);
        let first = reader.byte()?;
        let status = if first >= 0x80 {
            first
        } else {
            // Running status: the data byte belongs to the last channel message.
            reader.at -= 1;
            running.ok_or(SmfError::Damaged("a message has no status"))?
        };
        match status {
            0xFF => {
                running = None;
                let kind = reader.byte()?;
                let length = reader.variable()? as usize;
                let body = reader.take(length)?;
                match kind {
                    0x51 if body.len() == 3 => items.push((
                        ticks,
                        Item::Tempo(u32::from_be_bytes([0, body[0], body[1], body[2]])),
                    )),
                    0x2F => {
                        items.push((ticks, Item::End));
                        break;
                    }
                    _ => {}
                }
            }
            0xF0 | 0xF7 => {
                running = None;
                let length = reader.variable()? as usize;
                let body = reader.take(length)?;
                let mut bytes = Vec::with_capacity(body.len() + 1);
                if status == 0xF0 {
                    bytes.push(0xF0);
                }
                bytes.extend_from_slice(body);
                items.push((ticks, Item::Message(bytes)));
            }
            0x80..=0xEF => {
                running = Some(status);
                let count = if matches!(status & 0xF0, 0xC0 | 0xD0) {
                    1
                } else {
                    2
                };
                let mut bytes = vec![status];
                bytes.extend_from_slice(reader.take(count)?);
                items.push((ticks, Item::Message(bytes)));
            }
            _ => return Err(SmfError::Damaged("a message is not one a file holds")),
        }
    }
    Ok(items)
}

/// Reads a Standard MIDI File.
pub fn parse(data: &[u8]) -> Result<Sequence, SmfError> {
    let mut reader = Reader { data, at: 0 };
    if reader.take(4).map_err(|_| SmfError::NotMidi)? != b"MThd" {
        return Err(SmfError::NotMidi);
    }
    let header = reader.u32()? as usize;
    if header < 6 {
        return Err(SmfError::Damaged("the header is too short"));
    }
    let format = reader.u16()?;
    let tracks = reader.u16()?;
    let division = reader.u16()?;
    reader.take(header - 6)?;
    if format > 1 {
        return Err(SmfError::Format2);
    }
    if division == 0 {
        return Err(SmfError::Damaged("the time division is zero"));
    }

    let mut items: Vec<(u64, usize, Item)> = Vec::new();
    for track in 0..tracks {
        // Chunks of other kinds are skipped, as the format asks.
        while let Ok(kind) = reader.take(4) {
            let length = reader.u32()? as usize;
            let body = reader.take(length)?;
            if kind == b"MTrk" {
                items.extend(
                    read_track(body)?
                        .into_iter()
                        .map(|(ticks, item)| (ticks, usize::from(track), item)),
                );
                break;
            }
        }
    }
    // By time; at the same time, in track order (the sort is stable).
    items.sort_by_key(|(ticks, track, _)| (*ticks, *track));

    // Seconds a tick lasts: from the tempo for a division in beats, fixed
    // for one in frames.
    let smpte = (division & 0x8000 != 0).then(|| {
        let frames = f64::from(256 - (division >> 8));
        frames * f64::from(division & 0xFF)
    });
    let tick_seconds = |tempo: u32| match smpte {
        Some(per_second) => 1.0 / per_second,
        None => f64::from(tempo) / 1_000_000.0 / f64::from(division),
    };
    let mut tempo = 500_000_u32;
    let (mut time, mut last_ticks) = (0.0_f64, 0_u64);
    let mut sequence = Sequence::default();
    for (ticks, _, item) in items {
        time += (ticks - last_ticks) as f64 * tick_seconds(tempo);
        last_ticks = ticks;
        match item {
            Item::Tempo(next) => tempo = next.max(1),
            Item::Message(bytes) => sequence.events.push(Event { time, bytes }),
            Item::End => {}
        }
        sequence.duration = sequence.duration.max(time);
    }
    Ok(sequence)
}

/// Sends a [`Sequence`] in time for as long as it lives; dropping it stops
/// and turns off the notes still sounding.
#[derive(Debug)]
pub struct FilePlayer {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FilePlayer {
    /// Plays `sequence` from `from` seconds into it at `rate` times its
    /// speed, handing each message to `sink`, which says whether it could
    /// take it. A start into the file first sends the programs and
    /// controllers that were set before it.
    pub fn start_into(
        sequence: Arc<Sequence>,
        from: f64,
        rate: f64,
        mut sink: impl FnMut(Vec<u8>) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let (stopping, pausing) = (stop.clone(), paused.clone());
        let thread = std::thread::Builder::new()
            .name("mazzalab-midi-file".into())
            .spawn(move || {
                run(
                    &sequence,
                    from.max(0.0),
                    if rate.is_finite() && rate > 0.0 {
                        rate
                    } else {
                        1.0
                    },
                    &mut sink,
                    &stopping,
                    &pausing,
                );
            })?;
        Ok(Self {
            stop,
            paused,
            thread: Some(thread),
        })
    }

    /// Holds the file where it is, with the notes off.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    /// Whether every message has been sent.
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for FilePlayer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Channel messages that set a state (program, controller, bend) and are
/// worth sending again after jumping into the file, by what they set.
fn state_key(bytes: &[u8]) -> Option<(u8, u8)> {
    let status = *bytes.first()?;
    match status & 0xF0 {
        0xB0 => Some((status, *bytes.get(1)?)),
        0xC0 | 0xE0 => Some((status, 0)),
        _ => None,
    }
}

/// Every note off and sustain off on the channels the file uses.
fn silence(channels: u16, sink: &mut impl FnMut(Vec<u8>) -> bool) {
    for channel in 0..16_u8 {
        if channels & (1 << channel) != 0 {
            let _ = sink(vec![0xB0 | channel, 64, 0]);
            let _ = sink(vec![0xB0 | channel, 123, 0]);
        }
    }
}

fn run(
    sequence: &Sequence,
    from: f64,
    rate: f64,
    sink: &mut impl FnMut(Vec<u8>) -> bool,
    stop: &AtomicBool,
    paused: &AtomicBool,
) {
    let events = &sequence.events;
    let channels = events
        .iter()
        .fold(0_u16, |channels, event| match event.bytes.first() {
            Some(status) if (0x80..0xF0).contains(status) => channels | 1 << (status & 0x0F),
            _ => channels,
        });
    let mut index = events.partition_point(|event| event.time < from);
    // Where the file was set up before the point it starts from.
    let mut state: HashMap<(u8, u8), &[u8]> = HashMap::new();
    for event in &events[..index] {
        if let Some(key) = state_key(&event.bytes) {
            state.insert(key, &event.bytes);
        }
    }
    let mut chase: Vec<_> = state.into_iter().collect();
    chase.sort_by_key(|(key, _)| *key);
    for (_, bytes) in chase {
        sink(bytes.to_vec());
    }

    let (mut position, mut since) = (from, Instant::now());
    let mut was_paused = false;
    while index < events.len() && !stop.load(Ordering::Relaxed) {
        if paused.load(Ordering::Relaxed) {
            if !was_paused {
                was_paused = true;
                position += since.elapsed().as_secs_f64() * rate;
                silence(channels, sink);
            }
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        if was_paused {
            was_paused = false;
            since = Instant::now();
        }
        let now = position + since.elapsed().as_secs_f64() * rate;
        while index < events.len() && events[index].time <= now {
            if !sink(events[index].bytes.clone()) {
                return;
            }
            index += 1;
        }
        if let Some(next) = events.get(index) {
            let wait = (next.time - now) / rate;
            std::thread::sleep(Duration::from_secs_f64(wait.clamp(0.0005, 0.005)));
        }
    }
    if stop.load(Ordering::Relaxed) {
        silence(channels, sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A format 0 file with one track.
    fn file(division: u16, track: &[u8]) -> Vec<u8> {
        let mut bytes = b"MThd".to_vec();
        bytes.extend_from_slice(&6_u32.to_be_bytes());
        bytes.extend_from_slice(&0_u16.to_be_bytes());
        bytes.extend_from_slice(&1_u16.to_be_bytes());
        bytes.extend_from_slice(&division.to_be_bytes());
        bytes.extend_from_slice(b"MTrk");
        bytes.extend_from_slice(&(track.len() as u32).to_be_bytes());
        bytes.extend_from_slice(track);
        bytes
    }

    const END: [u8; 4] = [0x00, 0xFF, 0x2F, 0x00];

    #[test]
    fn times_follow_the_tempo_and_it_can_change() {
        // 96 ticks to a beat. At the default 120 bpm a beat lasts half a
        // second; then the tempo goes to 60 bpm (a second a beat).
        let mut track = vec![0x00, 0x90, 60, 100]; // note on at 0
        track.extend([0x60, 0x80, 60, 0]); // note off, one beat later
        track.extend([0x00, 0xFF, 0x51, 0x03, 0x0F, 0x42, 0x40]); // 1,000,000 µs
        track.extend([0x60, 0x90, 62, 100]); // a beat later at the new tempo
        track.extend(END);
        let sequence = parse(&file(96, &track)).unwrap();
        let times: Vec<f64> = sequence.events.iter().map(|event| event.time).collect();
        assert_eq!(times.len(), 3);
        assert!((times[0] - 0.0).abs() < 1e-9);
        assert!((times[1] - 0.5).abs() < 1e-9);
        assert!((times[2] - 1.5).abs() < 1e-9);
        assert!((sequence.duration - 1.5).abs() < 1e-9);
        assert_eq!(sequence.events[2].bytes, vec![0x90, 62, 100]);
    }

    #[test]
    fn running_status_and_two_byte_messages_are_read() {
        let mut track = vec![0x00, 0xC1, 5]; // program change: one data byte
        track.extend([0x00, 0x91, 60, 90]);
        track.extend([0x10, 62, 90]); // running status
        track.extend([0x00, 0xE1, 0x00, 0x40]); // pitch bend
        track.extend(END);
        let sequence = parse(&file(480, &track)).unwrap();
        let messages: Vec<&[u8]> = sequence.events.iter().map(|e| e.bytes.as_slice()).collect();
        assert_eq!(
            messages,
            vec![
                &[0xC1, 5][..],
                &[0x91, 60, 90],
                &[0x91, 62, 90],
                &[0xE1, 0x00, 0x40]
            ]
        );
    }

    #[test]
    fn system_exclusive_keeps_its_bytes_and_other_meta_is_dropped() {
        let mut track = vec![0x00, 0xFF, 0x03, 0x04, b'n', b'a', b'm', b'e']; // track name
        track.extend([0x00, 0xF0, 0x04, 0x7E, 0x7F, 0x09, 0xF7]);
        track.extend(END);
        let sequence = parse(&file(480, &track)).unwrap();
        assert_eq!(sequence.events.len(), 1);
        assert_eq!(sequence.events[0].bytes, vec![0xF0, 0x7E, 0x7F, 0x09, 0xF7]);
    }

    #[test]
    fn a_smpte_division_counts_in_frames_not_beats() {
        // 25 frames a second, 40 ticks a frame: a tick is a thousandth.
        let division = (((-25_i8) as u8 as u16) << 8) | 40;
        let mut track = vec![0x00, 0x90, 60, 100];
        track.extend([0x87, 0x68, 0x80, 60, 0]); // 1000 ticks
        track.extend(END);
        let sequence = parse(&file(division, &track)).unwrap();
        assert!((sequence.events[1].time - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_end_of_the_track_sets_the_length() {
        let mut track = vec![0x00, 0x90, 60, 100];
        track.extend([0x83, 0x00, 0xFF, 0x2F, 0x00]); // 384 ticks: four beats, two seconds
        let sequence = parse(&file(96, &track)).unwrap();
        assert!((sequence.duration - 2.0).abs() < 1e-9);
    }

    #[test]
    fn what_is_not_a_readable_file_is_refused() {
        assert_eq!(parse(b"RIFF....").unwrap_err(), SmfError::NotMidi);
        assert_eq!(parse(b"").unwrap_err(), SmfError::NotMidi);
        let mut format2 = file(96, &END);
        format2[9] = 2;
        assert_eq!(parse(&format2).unwrap_err(), SmfError::Format2);
        let mut cut = file(96, &[0x00, 0x90, 60]);
        assert!(matches!(parse(&cut), Err(SmfError::Damaged(_))));
        cut.truncate(20);
        assert!(parse(&cut).is_err());
    }

    fn collect(sequence: Sequence, from: f64, rate: f64) -> (FilePlayer, Arc<Mutex<Vec<Vec<u8>>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let into = sent.clone();
        let player = FilePlayer::start_into(Arc::new(sequence), from, rate, move |bytes| {
            into.lock().unwrap().push(bytes);
            true
        })
        .unwrap();
        (player, sent)
    }

    fn two_notes() -> Sequence {
        Sequence {
            events: vec![
                Event {
                    time: 0.0,
                    bytes: vec![0xB0, 7, 100],
                },
                Event {
                    time: 0.0,
                    bytes: vec![0x90, 60, 100],
                },
                Event {
                    time: 0.1,
                    bytes: vec![0x80, 60, 0],
                },
            ],
            duration: 0.1,
        }
    }

    fn wait_for(player: &FilePlayer) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !player.finished() {
            assert!(Instant::now() < deadline, "the file did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_messages_go_out_in_time_and_at_the_rate() {
        let started = Instant::now();
        let (player, sent) = collect(two_notes(), 0.0, 1.0);
        wait_for(&player);
        assert!(started.elapsed() >= Duration::from_millis(95));
        assert_eq!(sent.lock().unwrap().len(), 3);

        let started = Instant::now();
        let (player, _) = collect(two_notes(), 0.0, 4.0);
        wait_for(&player);
        assert!(started.elapsed() < Duration::from_millis(90));
    }

    #[test]
    fn starting_inside_the_file_sets_the_scene_first() {
        let mut sequence = two_notes();
        sequence.events.insert(
            1,
            Event {
                time: 0.0,
                bytes: vec![0xC0, 12],
            },
        );
        sequence.events.push(Event {
            time: 0.2,
            bytes: vec![0x90, 62, 100],
        });
        sequence.duration = 0.2;
        let (player, sent) = collect(sequence, 0.15, 1.0);
        wait_for(&player);
        let sent = sent.lock().unwrap().clone();
        // The program and the volume, then only what comes after.
        assert_eq!(
            sent,
            vec![vec![0xB0, 7, 100], vec![0xC0, 12], vec![0x90, 62, 100]]
        );
    }

    #[test]
    fn stopping_turns_the_notes_off_and_a_pause_holds_the_file() {
        let sequence = Sequence {
            events: vec![
                Event {
                    time: 0.0,
                    bytes: vec![0x92, 60, 100],
                },
                Event {
                    time: 30.0,
                    bytes: vec![0x82, 60, 0],
                },
            ],
            duration: 30.0,
        };
        let (player, sent) = collect(sequence, 0.0, 1.0);
        std::thread::sleep(Duration::from_millis(60));
        player.pause();
        std::thread::sleep(Duration::from_millis(40));
        let held = sent.lock().unwrap().len();
        assert_eq!(held, 3, "the note, then sustain off and all notes off");
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(sent.lock().unwrap().len(), held);
        drop(player);
        let sent = sent.lock().unwrap().clone();
        assert_eq!(sent.last().unwrap(), &vec![0xB2, 123, 0]);
    }
}
