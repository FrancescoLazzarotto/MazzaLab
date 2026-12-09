//! A rig running in real time, feeding the show's DMX outputs.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use mazzalab_core::{CueId, DmxOutput, DmxProtocol};

use crate::command::{Assignment, Slot};
use crate::effect::Effect;
use crate::protocol::{
    ARTNET_PORT, SACN_PORT, SACN_SYNC_UNIVERSE, artnet_dmx, artnet_sync, enttec_pro_dmx, sacn_data,
    sacn_multicast, sacn_sync,
};
use crate::rig::Rig;

/// How often levels are sent while they are moving.
const FRAME: Duration = Duration::from_millis(25);
/// How often they are sent when nothing moves, so receivers keep the look
/// (sACN receivers give up after 2.5 seconds of silence).
const KEEP_ALIVE: Duration = Duration::from_secs(1);
/// Priority of our sACN data; 100 is the default every source uses.
const SACN_PRIORITY: u8 = 100;

/// The slots that are not at zero, with their DMX value.
pub type Levels = Vec<(Slot, u8)>;

enum Command {
    Apply {
        assignments: Vec<Assignment>,
        fade: Duration,
    },
    Hold {
        owner: CueId,
        assignments: Vec<Assignment>,
        effects: Vec<Effect>,
        fade: Duration,
    },
    Release {
        owner: CueId,
        fade: Duration,
    },
    Outputs(Vec<DmxOutput>),
}

/// The serial ports on this machine, by name, for choosing a USB DMX
/// interface. Empty when the system will not list them (Linux builds
/// without `libudev`): the name can still be typed.
pub fn serial_ports() -> Vec<String> {
    let mut names: Vec<String> = serialport::available_ports()
        .map(|ports| ports.into_iter().map(|port| port.port_name).collect())
        .unwrap_or_default();
    names.sort();
    names
}

type ErrorCallback = Box<dyn Fn(&DmxOutput, &str) + Send>;

/// Opens a serial port by name, for a USB DMX interface.
type Opener = Box<dyn Fn(&str) -> std::io::Result<Box<dyn Write + Send>> + Send>;

fn open_serial(name: &str) -> std::io::Result<Box<dyn Write + Send>> {
    // The Pro's USB link ignores the speed; it is a plain FTDI serial port.
    let port = serialport::new(name, 57_600)
        .timeout(Duration::from_millis(100))
        .open()?;
    Ok(Box::new(port))
}

/// Runs a [`Rig`] on a background thread and sends its universes to the
/// configured outputs: at 40 Hz while levels move, once a second otherwise.
#[derive(Debug)]
pub struct Sender {
    commands: mpsc::Sender<Command>,
    levels: Arc<Mutex<Levels>>,
    version: Arc<AtomicU64>,
}

impl Sender {
    /// `on_error` is called (on the sender's thread) when an output cannot
    /// be reached, once until it works again.
    pub fn new(on_error: impl Fn(&DmxOutput, &str) + Send + 'static) -> std::io::Result<Self> {
        Self::with_serial(on_error, Box::new(open_serial))
    }

    /// A sender that opens serial ports with `open`, for a test that has
    /// no interface plugged in.
    fn with_serial(
        on_error: impl Fn(&DmxOutput, &str) + Send + 'static,
        open: Opener,
    ) -> std::io::Result<Self> {
        let (commands, queue) = mpsc::channel();
        let levels: Arc<Mutex<Levels>> = Arc::default();
        let version = Arc::new(AtomicU64::new(0));
        let socket = UdpSocket::bind(("0.0.0.0", 0))?;
        // Art-Net is usually broadcast.
        socket.set_broadcast(true)?;
        let worker = Worker {
            rig: Rig::new(),
            outputs: Vec::new(),
            failed: HashSet::new(),
            sequence: 0,
            socket,
            cid: *uuid::Uuid::new_v4().as_bytes(),
            levels: levels.clone(),
            version: version.clone(),
            on_error: Box::new(on_error),
            serial: HashMap::new(),
            open,
        };
        std::thread::Builder::new()
            .name("mazzalab-lighting".into())
            .spawn(move || worker.run(&queue))?;
        Ok(Self {
            commands,
            levels,
            version,
        })
    }

    /// Sends slots to new levels over `fade`, starting now.
    pub fn apply(&self, assignments: Vec<Assignment>, fade: Duration) {
        let _ = self.commands.send(Command::Apply { assignments, fade });
    }

    /// Holds a look as a layer of its own for `owner`, merged with the other
    /// held looks, until [`release`](Self::release).
    pub fn hold(
        &self,
        owner: CueId,
        assignments: Vec<Assignment>,
        effects: Vec<Effect>,
        fade: Duration,
    ) {
        let _ = self.commands.send(Command::Hold {
            owner,
            assignments,
            effects,
            fade,
        });
    }

    /// Lets go of what `owner` held: its intensities fade out over `fade`.
    pub fn release(&self, owner: CueId, fade: Duration) {
        let _ = self.commands.send(Command::Release { owner, fade });
    }

    /// Replaces the outputs the universes are sent to.
    pub fn set_outputs(&self, outputs: Vec<DmxOutput>) {
        let _ = self.commands.send(Command::Outputs(outputs));
    }

    /// A number that changes whenever the levels do, to poll cheaply.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    /// The slots that are lit right now.
    pub fn levels(&self) -> Levels {
        self.levels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

struct Worker {
    rig: Rig,
    outputs: Vec<DmxOutput>,
    /// Outputs whose last send failed, by position, to report each once.
    failed: HashSet<usize>,
    sequence: u8,
    socket: UdpSocket,
    cid: [u8; 16],
    levels: Arc<Mutex<Levels>>,
    version: Arc<AtomicU64>,
    on_error: ErrorCallback,
    /// The serial ports open now, by name.
    serial: HashMap<String, Box<dyn Write + Send>>,
    open: Opener,
}

/// Where an output's packets go: the address it names (with an optional
/// port), else broadcast for Art-Net and the universe's group for sACN.
fn destination(output: &DmxOutput) -> Result<SocketAddr, String> {
    let port = match output.protocol {
        DmxProtocol::ArtNet => ARTNET_PORT,
        DmxProtocol::Sacn => SACN_PORT,
        DmxProtocol::EnttecPro => return Err("a USB interface has no network address".into()),
    };
    let host = output.host.trim();
    if host.is_empty() {
        return Ok(match output.protocol {
            DmxProtocol::ArtNet => SocketAddr::from(([255, 255, 255, 255], port)),
            DmxProtocol::Sacn => SocketAddr::from((sacn_multicast(output.net_universe), port)),
            DmxProtocol::EnttecPro => unreachable!("returned above"),
        });
    }
    let resolved = if host.contains(':') {
        host.to_socket_addrs()
    } else {
        (host, port).to_socket_addrs()
    };
    resolved
        .map_err(|error| error.to_string())?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| format!("cannot resolve {host}"))
}

impl Worker {
    fn run(mut self, queue: &mpsc::Receiver<Command>) {
        let start = Instant::now();
        let mut last_sent = Instant::now();
        loop {
            let wait = if self.rig.is_fading() {
                FRAME
            } else {
                KEEP_ALIVE.saturating_sub(last_sent.elapsed())
            };
            let mut changed = false;
            match queue.recv_timeout(wait) {
                Ok(command) => {
                    changed |= self.handle(command, start.elapsed());
                    // Take everything that is waiting, so a burst of cues
                    // goes out as one frame.
                    while let Ok(command) = queue.try_recv() {
                        changed |= self.handle(command, start.elapsed());
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            let moved = self.rig.advance(start.elapsed());
            if changed || moved {
                *self.levels.lock().unwrap_or_else(PoisonError::into_inner) = self.rig.lit();
                self.version.fetch_add(1, Ordering::Relaxed);
            }
            if changed || moved || last_sent.elapsed() >= KEEP_ALIVE {
                self.send();
                last_sent = Instant::now();
            }
        }
    }

    /// Returns whether the output has to be refreshed right away.
    fn handle(&mut self, command: Command, now: Duration) -> bool {
        match command {
            Command::Apply { assignments, fade } => self.rig.apply(&assignments, fade, now),
            Command::Hold {
                owner,
                assignments,
                effects,
                fade,
            } => self.rig.hold(owner, &assignments, &effects, fade, now),
            Command::Release { owner, fade } => self.rig.release(owner, fade, now),
            Command::Outputs(outputs) => {
                self.outputs = outputs;
                self.failed.clear();
                // Ports no output names any more are let go.
                let named: HashSet<&str> = self
                    .outputs
                    .iter()
                    .filter(|output| output.protocol == DmxProtocol::EnttecPro)
                    .map(|output| output.host.trim())
                    .collect();
                self.serial.retain(|name, _| named.contains(name.as_str()));
            }
        }
        true
    }

    /// Writes to the serial port `output` names, opening it the first time
    /// and again after a failure, so that an interface plugged in later is found.
    fn send_serial(&mut self, output: &DmxOutput, packet: &[u8]) -> Result<(), String> {
        let name = output.host.trim();
        if name.is_empty() {
            return Err("name the serial port of the interface".into());
        }
        if !self.serial.contains_key(name) {
            let port = (self.open)(name).map_err(|error| format!("{name}: {error}"))?;
            self.serial.insert(name.to_owned(), port);
        }
        let port = self.serial.get_mut(name).expect("opened above");
        let written = port.write_all(packet).and_then(|()| port.flush());
        if let Err(error) = written {
            self.serial.remove(name);
            return Err(format!("{name}: {error}"));
        }
        Ok(())
    }

    fn send(&mut self) {
        self.sequence = self.sequence.wrapping_add(1);
        // Where synchronization packets go, once each, after every frame is out.
        let mut artnet_sync_to: Vec<SocketAddr> = Vec::new();
        let mut sacn_sync_to: Vec<SocketAddr> = Vec::new();
        // A copy, so that a serial port can be opened and kept while looping.
        let outputs = self.outputs.clone();
        for (index, output) in outputs.iter().enumerate() {
            let frame = self.rig.frame(output.universe);
            if output.protocol == DmxProtocol::EnttecPro {
                match self.send_serial(output, &enttec_pro_dmx(&frame)) {
                    Ok(()) => {
                        self.failed.remove(&index);
                    }
                    Err(error) => {
                        if self.failed.insert(index) {
                            tracing::warn!(universe = output.universe, %error, "DMX output failed");
                            (self.on_error)(output, &error);
                        }
                    }
                }
                continue;
            }
            let packet = match output.protocol {
                DmxProtocol::ArtNet => artnet_dmx(output.net_universe, self.sequence, &frame),
                DmxProtocol::EnttecPro => unreachable!("sent above"),
                DmxProtocol::Sacn => sacn_data(
                    self.cid,
                    "MazzaLab",
                    output.net_universe,
                    self.sequence,
                    SACN_PRIORITY,
                    if output.sync { SACN_SYNC_UNIVERSE } else { 0 },
                    &frame,
                ),
            };
            let sent = destination(output).and_then(|address| {
                self.socket
                    .send_to(&packet, address)
                    .map_err(|error| error.to_string())
            });
            if output.sync
                && let Ok(address) = destination(output)
            {
                match output.protocol {
                    DmxProtocol::ArtNet if !artnet_sync_to.contains(&address) => {
                        artnet_sync_to.push(address)
                    }
                    // sACN synchronization is multicast: to the group, unless the output is unicast.
                    DmxProtocol::Sacn => {
                        let to = if output.host.trim().is_empty() {
                            SocketAddr::from((sacn_multicast(SACN_SYNC_UNIVERSE), SACN_PORT))
                        } else {
                            address
                        };
                        if !sacn_sync_to.contains(&to) {
                            sacn_sync_to.push(to);
                        }
                    }
                    DmxProtocol::ArtNet | DmxProtocol::EnttecPro => {}
                }
            }
            match sent {
                Ok(_) => {
                    self.failed.remove(&index);
                }
                Err(error) => {
                    if self.failed.insert(index) {
                        tracing::warn!(universe = output.universe, %error, "DMX output failed");
                        (self.on_error)(output, &error);
                    }
                }
            }
        }
        for address in artnet_sync_to {
            let _ = self.socket.send_to(&artnet_sync(), address);
        }
        for address in sacn_sync_to {
            let _ = self.socket.send_to(
                &sacn_sync(self.cid, self.sequence, SACN_SYNC_UNIVERSE),
                address,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_command;

    fn output(protocol: DmxProtocol, universe: u16, net_universe: u16, port: u16) -> DmxOutput {
        DmxOutput {
            universe,
            protocol,
            host: format!("127.0.0.1:{port}"),
            net_universe,
            sync: false,
        }
    }

    fn receiver() -> (UdpSocket, u16) {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let port = socket.local_addr().unwrap().port();
        (socket, port)
    }

    /// Reads packets until one satisfies `done`.
    fn wait_for(socket: &UdpSocket, done: impl Fn(&[u8]) -> bool) -> Vec<u8> {
        let mut buffer = [0_u8; 1024];
        for _ in 0..400 {
            let (length, _) = socket.recv_from(&mut buffer).expect("no DMX packet");
            if done(&buffer[..length]) {
                return buffer[..length].to_vec();
            }
        }
        panic!("the expected DMX packet never came");
    }

    #[test]
    fn destinations() {
        let artnet = |host: &str| DmxOutput {
            universe: 1,
            protocol: DmxProtocol::ArtNet,
            host: host.into(),
            net_universe: 0,
            sync: false,
        };
        assert_eq!(
            destination(&artnet("")).unwrap().to_string(),
            "255.255.255.255:6454"
        );
        assert_eq!(
            destination(&artnet("10.0.0.5")).unwrap().to_string(),
            "10.0.0.5:6454"
        );
        assert_eq!(
            destination(&artnet(" 10.0.0.5:7000 ")).unwrap().to_string(),
            "10.0.0.5:7000"
        );
        let sacn = DmxOutput {
            universe: 1,
            protocol: DmxProtocol::Sacn,
            host: String::new(),
            net_universe: 3,
            sync: false,
        };
        assert_eq!(destination(&sacn).unwrap().to_string(), "239.255.0.3:5568");
    }

    #[test]
    fn looks_reach_artnet_and_sacn_outputs_and_fade() {
        let (artnet, artnet_port) = receiver();
        let (sacn, sacn_port) = receiver();
        let sender = Sender::new(|_, _| {}).unwrap();
        sender.set_outputs(vec![
            output(DmxProtocol::ArtNet, 1, 0, artnet_port),
            output(DmxProtocol::Sacn, 2, 7, sacn_port),
        ]);
        sender.apply(
            vec![
                parse_command("1 thru 2 @ full").unwrap(),
                parse_command("2/5 @ 50").unwrap(),
            ],
            Duration::ZERO,
        );

        let packet = wait_for(&artnet, |packet| packet[18] == 255);
        assert_eq!(&packet[..8], b"Art-Net\0");
        assert_eq!(packet[14..16], [0, 0]);
        assert_eq!(packet[18..21], [255, 255, 0]);

        let packet = wait_for(&sacn, |packet| packet[126 + 4] == 128);
        assert_eq!(packet[113..115], [0, 7]);
        assert_eq!(packet[126], 0, "universe 2 has nothing on its first slot");

        // A fade passes through the middle on its way down.
        sender.apply(
            vec![parse_command("1 @ out").unwrap()],
            Duration::from_millis(400),
        );
        wait_for(&artnet, |packet| (60..200).contains(&packet[18]));
        let packet = wait_for(&artnet, |packet| packet[18] == 0);
        assert_eq!(packet[19], 255, "the other slot stays where it was");
        // Sequence numbers move on.
        let next = wait_for(&artnet, |_| true);
        assert_ne!(next[12], packet[12]);

        assert!(sender.version() > 0);
        let lit = sender.levels();
        assert_eq!(lit.len(), 2);
        assert_eq!((lit[0].0.address, lit[0].1), (2, 255));
        assert_eq!((lit[1].0.universe, lit[1].0.address, lit[1].1), (2, 5, 128));
    }

    /// A serial port that keeps what is written to it.
    #[derive(Clone, Default)]
    struct Wire(Arc<Mutex<Vec<u8>>>);

    impl Write for Wire {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_usb_interface_is_sent_framed_messages_on_the_port_it_is_named_by() {
        let wire = Wire::default();
        let opened = Arc::new(Mutex::new(Vec::<String>::new()));
        let (seen, handle) = (opened.clone(), wire.clone());
        let sender = Sender::with_serial(
            |_, _| {},
            Box::new(move |name| {
                seen.lock().unwrap().push(name.to_owned());
                Ok(Box::new(handle.clone()))
            }),
        )
        .unwrap();
        sender.set_outputs(vec![DmxOutput {
            universe: 1,
            protocol: DmxProtocol::EnttecPro,
            host: "COM7".into(),
            net_universe: 0,
            sync: false,
        }]);
        sender.apply(vec![parse_command("1 @ full").unwrap()], Duration::ZERO);
        let message = loop {
            let bytes = wire.0.lock().unwrap().clone();
            if let Some(start) = bytes.windows(6).position(|w| w[0] == 0x7E && w[5] == 255) {
                break bytes[start..start + 518].to_vec();
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(message[..4], [0x7E, 6, 0x01, 0x02]);
        assert_eq!(message[5], 255);
        assert_eq!(message[517], 0xE7);
        // The port is opened once, however many frames go out.
        assert_eq!(*opened.lock().unwrap(), vec!["COM7".to_owned()]);
    }

    #[test]
    fn an_interface_that_cannot_be_opened_is_reported_once() {
        let reports = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = reports.clone();
        let sender = Sender::with_serial(
            move |_, error| seen.lock().unwrap().push(error.to_owned()),
            Box::new(|name| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("no {name}"),
                ))
            }),
        )
        .unwrap();
        sender.set_outputs(vec![DmxOutput {
            universe: 1,
            protocol: DmxProtocol::EnttecPro,
            host: "COM9".into(),
            net_universe: 0,
            sync: false,
        }]);
        sender.apply(vec![parse_command("1 @ full").unwrap()], Duration::ZERO);
        sender.apply(vec![parse_command("1 @ 50").unwrap()], Duration::ZERO);
        std::thread::sleep(Duration::from_millis(300));
        let reports = reports.lock().unwrap();
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert!(reports[0].contains("COM9"));
    }

    #[test]
    fn outputs_with_sync_follow_their_frames_with_a_sync_packet() {
        let (artnet, artnet_port) = receiver();
        let (sacn, sacn_port) = receiver();
        let sender = Sender::new(|_, _| {}).unwrap();
        let mut art = output(DmxProtocol::ArtNet, 1, 0, artnet_port);
        art.sync = true;
        let mut acn = output(DmxProtocol::Sacn, 2, 7, sacn_port);
        acn.sync = true;
        sender.set_outputs(vec![art, acn]);
        sender.apply(vec![parse_command("1 @ full").unwrap()], Duration::ZERO);

        // ArtDmx first, then ArtSync, which carries the Art-Net sync opcode.
        let mut order = Vec::new();
        let mut buffer = [0_u8; 1024];
        while order.len() < 2 {
            let (length, _) = artnet.recv_from(&mut buffer).expect("no Art-Net packet");
            order.push(buffer[8..10].to_vec());
            assert!(length == 530 || length == 14);
        }
        assert_eq!(order, vec![vec![0x00, 0x50], vec![0x00, 0x52]]);

        // sACN data names the sync universe, and a sync packet follows.
        let data = wait_for(&sacn, |packet| packet.len() == 638);
        assert_eq!(data[109..111], SACN_SYNC_UNIVERSE.to_be_bytes());
        let sync = wait_for(&sacn, |packet| packet.len() == 49);
        assert_eq!(sync[40..44], [0, 0, 0, 1]);
        assert_eq!(sync[45..47], SACN_SYNC_UNIVERSE.to_be_bytes());
    }

    #[test]
    fn outputs_without_sync_send_no_sync_packets() {
        let (artnet, artnet_port) = receiver();
        let sender = Sender::new(|_, _| {}).unwrap();
        sender.set_outputs(vec![output(DmxProtocol::ArtNet, 1, 0, artnet_port)]);
        sender.apply(vec![parse_command("1 @ full").unwrap()], Duration::ZERO);
        let mut buffer = [0_u8; 1024];
        artnet
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        // The frames: an unlit one and the lit one may both come, depending on
        // whether the worker saw the outputs before the look. None is a sync packet.
        let mut frames = 0;
        while let Ok((length, _)) = artnet.recv_from(&mut buffer) {
            assert_eq!(length, 530, "something that is not a frame came");
            frames += 1;
        }
        assert!(frames >= 1);
    }

    #[test]
    fn an_unreachable_output_is_reported_once() {
        let (errors_tx, errors) = mpsc::channel();
        let sender = Sender::new(move |output, error| {
            let _ = errors_tx.send((output.universe, error.to_owned()));
        })
        .unwrap();
        sender.set_outputs(vec![DmxOutput {
            universe: 4,
            protocol: DmxProtocol::ArtNet,
            host: "no such host.invalid".into(),
            net_universe: 0,
            sync: false,
        }]);
        sender.apply(vec![parse_command("4/1 @ full").unwrap()], Duration::ZERO);
        let (universe, _) = errors.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(universe, 4);
        // The keep-alive that follows does not repeat the complaint.
        assert!(errors.recv_timeout(Duration::from_millis(1500)).is_err());
    }
}
