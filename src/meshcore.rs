//! MeshCore companion protocol over USB serial or TCP. One command is in flight
//! at a time because replies carry no identifier.
use crate::{
    Args,
    alert::Alert,
    radio::{self, Channel, Endpoint, Network, Op, Status},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::{Duration, Instant},
};

/// Firmware truncates `<node name>: <text>` at 160 bytes and a name has up to 31.
pub const TEXT_BYTES: usize = 160 - 31 - 2;
const NAME_BYTES: usize = 31;
const MAX_FRAME: usize = 300;

const APP_START: u8 = 1;
const SEND_CHANNEL: u8 = 3;
const GET_TIME: u8 = 5;
const DEVICE_QUERY: u8 = 22;
const GET_CHANNEL: u8 = 31;
const SET_CHANNEL: u8 = 32;
const OK: u8 = 0;
const ERR: u8 = 1;
const SELF_INFO: u8 = 5;
const TIME: u8 = 9;
const DEVICE_INFO: u8 = 13;
const CHANNEL_INFO: u8 = 18;
const PUSH: u8 = 0x80;

fn frame(payload: &[u8]) -> Vec<u8> {
    let mut out = vec![b'<'];
    out.extend((payload.len() as u16).to_le_bytes());
    out.extend(payload);
    out
}
fn message(channel: u8, time: u32, text: &str) -> Vec<u8> {
    let mut out = vec![SEND_CHANNEL, 0, channel];
    out.extend(time.to_le_bytes());
    out.extend(text.as_bytes());
    out
}

/// Some boards print console text on the same port, so resynchronize on each frame.
#[derive(Default)]
struct Frames(Vec<u8>);
impl Frames {
    fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            let Some(start) = self.0.iter().position(|b| *b == b'>') else {
                self.0.clear();
                return None;
            };
            self.0.drain(..start);
            if self.0.len() < 3 {
                return None;
            }
            let len = u16::from_le_bytes([self.0[1], self.0[2]]) as usize;
            if len == 0 || len > MAX_FRAME {
                self.0.drain(..1);
                continue;
            }
            if self.0.len() < 3 + len {
                return None;
            }
            let payload = self.0[3..3 + len].to_vec();
            self.0.drain(..3 + len);
            return Some(payload);
        }
    }
}

enum Port {
    Tcp(TcpStream),
    Serial(Box<dyn serialport::SerialPort>),
}
const POLL: Duration = Duration::from_millis(50);
impl Port {
    fn open(args: &Args, timeout: Duration) -> Result<Self> {
        match args.endpoint(Network::Meshcore) {
            Endpoint::Serial(port) => {
                let port = radio::serial(port.as_deref(), POLL, "--meshcore-port")?;
                port.clear(serialport::ClearBuffer::All)?;
                Ok(Self::Serial(port))
            }
            Endpoint::Tcp(host) => {
                let mut last = None;
                for addr in host.to_socket_addrs()? {
                    match TcpStream::connect_timeout(&addr, timeout) {
                        Ok(s) => {
                            s.set_read_timeout(Some(POLL))?;
                            s.set_write_timeout(Some(timeout))?;
                            s.set_nodelay(true)?;
                            return Ok(Self::Tcp(s));
                        }
                        Err(e) => last = Some(e),
                    }
                }
                bail!("cannot connect to {host}: {last:?}")
            }
        }
    }
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => s.write_all(bytes),
            Self::Serial(s) => s.write_all(bytes).and_then(|_| s.flush()),
        }
    }
    /// Wait briefly for input. An idle port is not an error, a closed one is.
    fn read(&mut self, out: &mut Vec<u8>) -> std::io::Result<()> {
        let mut buf = [0; 1024];
        let result = match self {
            Self::Tcp(s) => s.read(&mut buf),
            Self::Serial(s) => s.read(&mut buf),
        };
        match result {
            Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                Ok(())
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
    /// Collect whatever has already arrived, without waiting.
    fn drain(&mut self, out: &mut Vec<u8>) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => s.set_nonblocking(true)?,
            Self::Serial(s) => {
                if s.bytes_to_read()? == 0 {
                    return Ok(());
                }
            }
        }
        let result = self.read(out);
        if let Self::Tcp(s) = self {
            s.set_nonblocking(false)?;
        }
        result
    }
}

struct Slot {
    name: String,
    secret: [u8; 16],
}
impl Slot {
    // Removing a channel leaves a slot with a zero key, which still accepts sends.
    fn empty(&self) -> bool {
        self.secret == [0; 16]
    }
}

struct Link {
    port: Port,
    frames: Frames,
    timeout: Duration,
    node: String,
    slots: u8,
}
/// No reply in time. The link is unusable, since a late reply could be taken
/// for the answer to the next command.
#[derive(Debug)]
struct Silent;
impl std::fmt::Display for Silent {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "radio did not answer")
    }
}
impl std::error::Error for Silent {}
/// The radio understood the command and refused it.
#[derive(Debug)]
struct Refused(u8);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "radio refused the command (code {})", self.0)
    }
}
impl std::error::Error for Refused {}

impl Link {
    fn open(args: &Args) -> Result<Self> {
        let timeout = Duration::from_millis(args.timeout_ms);
        let mut link = Self {
            port: Port::open(args, timeout)?,
            frames: Frames::default(),
            timeout,
            node: String::new(),
            slots: 8,
        };
        // Opening USB serial can reboot a board, so repeat the greeting until it answers.
        let deadline = Instant::now() + timeout;
        let hello = [&[APP_START, 3][..], b"      SAME"].concat();
        let info = loop {
            link.port.write(&frame(&hello))?;
            let until = deadline.min(Instant::now() + Duration::from_millis(1500));
            if let Some(info) = link.wait(SELF_INFO, until)? {
                break info;
            }
            ensure!(
                Instant::now() < deadline,
                "no answer. Check for MeshCore companion firmware with this connection type"
            );
        };
        link.node = String::from_utf8_lossy(info.get(58..).unwrap_or_default()).into_owned();
        let info = link.request(&[DEVICE_QUERY, 3], DEVICE_INFO)?;
        if let Some(n) = info.get(3) {
            link.slots = *n;
        }
        Ok(link)
    }
    fn wait(&mut self, want: u8, deadline: Instant) -> Result<Option<Vec<u8>>> {
        loop {
            while let Some(f) = self.frames.next() {
                match f[0] {
                    code if code == want => return Ok(Some(f)),
                    ERR => return Err(Refused(f.get(1).copied().unwrap_or(0)).into()),
                    // Unsolicited reports and answers to a repeated greeting.
                    _ => (),
                }
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            self.port.read(&mut self.frames.0)?;
        }
    }
    fn request(&mut self, payload: &[u8], want: u8) -> Result<Vec<u8>> {
        debug_assert!(want < PUSH);
        self.port.write(&frame(payload))?;
        self.wait(want, Instant::now() + self.timeout)?
            .ok_or_else(|| Silent.into())
    }
    fn drain(&mut self) -> Result<()> {
        self.port.drain(&mut self.frames.0)?;
        while self.frames.next().is_some() {}
        Ok(())
    }
    fn slot(&mut self, index: u8) -> Result<Slot> {
        let f = self.request(&[GET_CHANNEL, index], CHANNEL_INFO)?;
        ensure!(f.len() >= 50 && f[1] == index, "unexpected channel reply");
        let name = f[2..34].split(|b| *b == 0).next().unwrap_or_default();
        Ok(Slot {
            name: String::from_utf8_lossy(name).into_owned(),
            secret: f[34..50].try_into()?,
        })
    }
    fn all(&mut self) -> Result<Vec<Slot>> {
        (0..self.slots).map(|i| self.slot(i)).collect()
    }
    fn status(&mut self) -> Result<Status> {
        let channels = self
            .all()?
            .into_iter()
            .enumerate()
            .filter(|(_, s)| !s.empty())
            .map(|(i, s)| Channel {
                index: i as u32,
                name: s.name,
            })
            .collect();
        Ok(Status {
            node: self.node.clone(),
            channels,
            created: None,
        })
    }
    fn add(&mut self, name: &str, key: &str) -> Result<Status> {
        let (secret, generated) = secret(name, key)?;
        let slots = self.all()?;
        ensure!(
            !slots.iter().any(|s| !s.empty() && s.name == name),
            "The node already has a channel named {name}"
        );
        ensure!(
            !slots.iter().any(|s| s.secret == secret),
            "The node already has a channel with this key"
        );
        let index = slots
            .iter()
            .position(Slot::empty)
            .context("Every channel slot on the node is in use")? as u8;
        let mut payload = vec![SET_CHANNEL, index];
        payload.extend(name.as_bytes());
        payload.resize(2 + 32, 0);
        payload.extend(secret);
        self.request(&payload, OK)?;
        let saved = self.slot(index)?;
        ensure!(
            saved.name == name && saved.secret == secret,
            "The node did not keep the new channel"
        );
        let mut status = self.status()?;
        status.created = generated.then(|| (index.into(), hex(&secret)));
        Ok(status)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
/// Hashtag channels derive their key from the name. Others use 16 bytes of hex,
/// or a new random key when blank.
fn secret(name: &str, key: &str) -> Result<([u8; 16], bool)> {
    radio::check_name(name, NAME_BYTES)?;
    if name.starts_with('#') {
        ensure!(key.is_empty(), "A hashtag channel needs no key");
        ensure!(name.len() > 1, "Enter a name after #");
        let digest = ring::digest::digest(&ring::digest::SHA256, name.as_bytes());
        return Ok((digest.as_ref()[..16].try_into()?, false));
    }
    let mut out = [0; 16];
    if key.is_empty() {
        getrandom::fill(&mut out).map_err(|e| anyhow::anyhow!("{e}"))?;
        return Ok((out, true));
    }
    ensure!(
        key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "A MeshCore key has 32 hexadecimal characters"
    );
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&key[i * 2..i * 2 + 2], 16)?;
    }
    ensure!(out != [0; 16], "Choose a key that is not all zeros");
    Ok((out, false))
}

pub struct Radio {
    args: Arc<Args>,
    link: Option<Link>,
    retry: Instant,
    heartbeat: Instant,
    listed: Option<Instant>,
}
impl Radio {
    pub fn new(args: &Args) -> Self {
        Self {
            args: Arc::new(args.clone()),
            link: None,
            retry: Instant::now(),
            heartbeat: Instant::now(),
            listed: None,
        }
    }
    fn live(&self) -> bool {
        self.args.enabled(Network::Meshcore) && !self.args.simulate
    }
    fn drop_link(&mut self, state: &str) {
        crate::dashboard::link(Network::Meshcore, state);
        self.link = None;
        self.listed = None;
    }
    pub fn configure(&mut self, next: &Args) {
        let was = self.live().then(|| self.args.endpoint(Network::Meshcore));
        self.args = Arc::new(next.clone());
        let now = self.live().then(|| self.args.endpoint(Network::Meshcore));
        if was != now {
            self.drop_link(if next.simulate {
                "Simulation"
            } else {
                "Connecting"
            });
            self.retry = Instant::now();
        }
    }
    fn connect(&mut self) -> Result<&mut Link> {
        if self.link.is_none() {
            let link = Link::open(&self.args)?;
            crate::dashboard::link(Network::Meshcore, "Connected");
            eprintln!("MeshCore radio ready: {}", link.node);
            self.heartbeat = Instant::now();
            self.link = Some(link);
        }
        self.link.as_mut().context("no MeshCore connection")
    }
    fn check(&mut self) {
        let Some(link) = &mut self.link else { return };
        let mut result = link.drain();
        if result.is_ok() && self.heartbeat.elapsed() >= Duration::from_secs(30) {
            result = link.request(&[GET_TIME], TIME).map(|_| ());
            self.heartbeat = Instant::now();
        }
        if let Err(e) = result {
            eprintln!("MeshCore session closed: {e:#}");
            self.drop_link("Disconnected");
        }
    }
    pub fn maintain(&mut self, idle: bool) {
        if !self.live() {
            return;
        }
        self.check();
        if self.link.is_none()
            && Instant::now() >= self.retry
            && let Err(e) = self.connect()
        {
            crate::dashboard::link(Network::Meshcore, "Unavailable");
            eprintln!("MeshCore radio unavailable: {e:#}");
            self.retry = Instant::now() + Duration::from_secs(5);
        }
        // Follow edits made on the node or from another app.
        if idle
            && self.link.is_some()
            && self
                .listed
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(600))
        {
            self.listed = Some(Instant::now());
            if let Err(e) = self.operate(&Op::List) {
                eprintln!("Cannot list MeshCore channels: {e:#}");
            }
        }
    }
    pub fn operate(&mut self, op: &Op) -> Result<Status> {
        let link = self.connect()?;
        let result = match op {
            Op::List => link.status(),
            Op::Add { name, key } => link.add(name, key),
        };
        match &result {
            Ok(status) => {
                self.listed = Some(Instant::now());
                crate::dashboard::radio(Network::Meshcore, status);
            }
            Err(e) if e.is::<Silent>() || e.is::<std::io::Error>() => {
                self.drop_link("Disconnected")
            }
            Err(_) => (),
        }
        result
    }
    pub fn send(&mut self, alert: &Alert, index: usize, text: &str) -> Result<()> {
        let args = self.args.clone();
        let channel = u8::try_from(alert.channel)?;
        ensure!(text.len() <= TEXT_BYTES, "text exceeds the MeshCore limit");
        let report = |payload: &[u8]| {
            crate::dashboard::event(
                "packet",
                || serde_json::json!({"network":"meshcore","channel":channel,"id":0,"index":index+1,"text":text,"bytes":text.len(),"port":"CHANNEL_TEXT","frame":frame(payload).iter().map(|v|format!("{v:02X}")).collect::<Vec<_>>().join(" "),"simulated":args.simulate}),
            );
        };
        let build = || message(channel, chrono::Utc::now().timestamp() as u32, text);
        if args.simulate {
            report(&build());
            println!("[SIM meshcore channel={channel}] {text}");
            return Ok(());
        }
        self.check();
        for attempt in 1..=args.attempts {
            let slot = self.connect().and_then(|l| l.slot(channel));
            let slot = match slot {
                Ok(slot) => slot,
                Err(e) if e.is::<Refused>() => {
                    bail!("The node has no MeshCore channel {channel}")
                }
                Err(e) => {
                    self.drop_link("Disconnected");
                    if attempt == args.attempts {
                        return Err(e);
                    }
                    eprintln!("MeshCore connection failed: {e:#}, retrying");
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };
            ensure!(
                !slot.empty(),
                "MeshCore channel {channel} is empty on the node"
            );
            ensure!(
                alert.expires.is_none_or(|end| chrono::Utc::now() < end),
                "alert expired during connect"
            );
            let payload = build();
            let result = self.connect()?.request(&payload, OK);
            return match result {
                Ok(_) => {
                    report(&payload);
                    Ok(())
                }
                Err(e) if e.is::<Refused>() => Err(e),
                Err(e) => {
                    // Never replay a write whose delivery status is uncertain.
                    self.drop_link("Disconnected");
                    Err(e)
                }
            };
        }
        unreachable!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_survive_console_noise_and_splits() {
        let mut f = Frames::default();
        f.0.extend(b"boot > ok\n");
        assert!(f.next().is_none());
        f.0.extend(b">\x02\x00\x01");
        assert!(f.next().is_none());
        f.0.extend(b"\x02>\x01\x00\x09>");
        assert_eq!(f.next().unwrap(), [1, 2]);
        assert_eq!(f.next().unwrap(), [9]);
        assert!(f.next().is_none());
    }
    #[test]
    fn channel_message_layout() {
        assert_eq!(
            frame(&message(5, 0x01020304, "Hi")),
            b"<\x09\x00\x03\x00\x05\x04\x03\x02\x01Hi"
        );
    }
    #[test]
    fn channel_keys() {
        // sha256("#test") as published for hashtag channels.
        let (key, generated) = secret("#test", "").unwrap();
        assert_eq!(hex(&key), "9cd8fcf22a47333b591d96a2b848b73f");
        assert!(!generated);
        let (key, _) = secret("Private", "00112233445566778899aabbccddeeff").unwrap();
        assert_eq!(hex(&key), "00112233445566778899aabbccddeeff");
        let (a, generated) = secret("Private", "").unwrap();
        assert!(generated && a != secret("Private", "").unwrap().0);
        for (name, key) in [
            ("", ""),
            ("#", ""),
            ("#test", "00112233445566778899aabbccddeeff"),
            ("Private", "0011"),
            ("Private", "é0112233445566778899aabbccddeef"),
            ("Private", "00000000000000000000000000000000"),
            ("a name that is far too long to store", ""),
        ] {
            assert!(secret(name, key).is_err(), "{name} {key}");
        }
    }
}
