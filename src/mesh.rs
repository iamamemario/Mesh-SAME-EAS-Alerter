use crate::{
    Args,
    alert::Alert,
    feedback::Feedback,
    radio::{self, Channel, Network, Op, Status},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use meshtastic::protobufs::{
    AdminMessage, ChannelSettings, Data, FromRadio, MeshPacket, PortNum, ToRadio, admin_message,
    channel::Role, from_radio, mesh_packet, to_radio::PayloadVariant,
};
use prost::Message;
use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

fn frame(payload: PayloadVariant) -> Vec<u8> {
    let bytes = ToRadio {
        payload_variant: Some(payload),
    }
    .encode_to_vec();
    let mut out = vec![0x94, 0xc3];
    out.extend((bytes.len() as u16).to_be_bytes());
    out.extend(bytes);
    out
}

fn tcp(host: &str, timeout: Duration, feedback: &mut Feedback) -> Result<TcpStream> {
    let mut last = None;
    for addr in host.to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(mut s) => {
                s.set_read_timeout(Some(timeout))?;
                s.set_write_timeout(Some(timeout))?;
                s.set_nodelay(true)?;
                configure(&mut s, timeout, feedback)?;
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    bail!("cannot connect to radio: {last:?}")
}
fn serial(args: &Args, timeout: Duration) -> Result<Box<dyn serialport::SerialPort>> {
    radio::serial(args.port.as_deref(), timeout, "--port or --host")
}

fn configure(stream: &mut dyn Stream, timeout: Duration, feedback: &mut Feedback) -> Result<()> {
    feedback.channels.clear();
    // A text broadcaster does not need the potentially large node database.
    let id = 69420;
    stream.write_all(&frame(PayloadVariant::WantConfigId(id)))?;
    stream.flush()?;
    let deadline = Instant::now() + timeout;
    let mut sync = 0u16;
    while Instant::now() < deadline {
        let mut b = [0];
        stream.read_exact(&mut b)?;
        sync = (sync << 8) | u16::from(b[0]);
        if sync != 0x94c3 {
            continue;
        }
        sync = 0;
        let mut len = [0; 2];
        stream.read_exact(&mut len)?;
        let size = u16::from_be_bytes(len) as usize;
        if size > 512 {
            continue;
        }
        let mut bytes = vec![0; size];
        stream.read_exact(&mut bytes)?;
        if let Ok(msg) = FromRadio::decode(&bytes[..]) {
            if msg.payload_variant == Some(from_radio::PayloadVariant::ConfigCompleteId(id)) {
                return Ok(());
            }
            feedback.handle(msg);
        }
    }
    bail!("radio configuration timed out")
}

pub fn chunks(mut text: &str, max: usize) -> Vec<&str> {
    let mut result = vec![];
    while text.len() > max {
        let limit = text.floor_char_boundary(max);
        let end = text[..limit]
            .rfind(' ')
            .filter(|&i| i > max / 2)
            .map_or(limit, |i| i + 1);
        result.push(&text[..end]);
        text = &text[end..];
    }
    if !text.is_empty() {
        result.push(text)
    }
    result
}

const SLOTS: i32 = 8;
const NAME_BYTES: usize = 11;
/// 16 or 32 bytes of base64, or a new random key when blank.
fn secret(name: &str, key: &str) -> Result<(Vec<u8>, bool)> {
    radio::check_name(name, NAME_BYTES)?;
    if key.is_empty() {
        let mut out = vec![0; 32];
        getrandom::fill(&mut out).map_err(|e| anyhow::anyhow!("{e}"))?;
        return Ok((out, true));
    }
    let bytes = STANDARD
        .decode(key)
        .ok()
        .filter(|b| matches!(b.len(), 16 | 32))
        .context("A Meshtastic key is 16 or 32 bytes in base64")?;
    Ok((bytes, false))
}
fn status(feedback: &Feedback) -> Status {
    let channels = feedback
        .channels
        .iter()
        .filter(|(_, c)| c.role != Role::Disabled as i32)
        .map(|(i, c)| Channel {
            index: *i as u32,
            name: match (&c.settings, c.role == Role::Primary as i32) {
                (Some(s), _) if !s.name.is_empty() => s.name.clone(),
                (_, true) => "Primary".into(),
                _ => String::new(),
            },
        })
        .collect();
    Status {
        node: feedback.node.clone(),
        channels,
        created: None,
    }
}
/// Write one unused channel slot through the node's local admin port, then read it back.
fn add(
    stream: &mut dyn Stream,
    timeout: Duration,
    feedback: &mut Feedback,
    name: &str,
    key: &str,
) -> Result<Status> {
    let (psk, generated) = secret(name, key)?;
    configure(stream, timeout, feedback)?;
    let node = feedback
        .local
        .context("The node did not report its number")?;
    ensure!(
        !feedback.channels.is_empty(),
        "The node did not report its channels"
    );
    ensure!(
        !status(feedback).channels.iter().any(|c| c.name == name),
        "The node already has a channel named {name}"
    );
    let index = (1..SLOTS)
        .find(|i| {
            feedback
                .channels
                .get(i)
                .is_none_or(|c| c.role == Role::Disabled as i32)
        })
        .context("Every channel slot on the node is in use")?;
    let settings = ChannelSettings {
        name: name.into(),
        psk: psk.clone(),
        ..Default::default()
    };
    let admin = AdminMessage {
        payload_variant: Some(admin_message::PayloadVariant::SetChannel(
            meshtastic::protobufs::Channel {
                index,
                settings: Some(settings),
                role: Role::Secondary as i32,
            },
        )),
        ..Default::default()
    };
    stream.write_all(&frame(PayloadVariant::Packet(MeshPacket {
        to: node,
        id: getrandom::u32().map_err(|e| anyhow::anyhow!("{e}"))?.max(1),
        want_ack: true,
        payload_variant: Some(mesh_packet::PayloadVariant::Decoded(Data {
            portnum: PortNum::AdminApp as i32,
            payload: admin.encode_to_vec(),
            ..Default::default()
        })),
        ..Default::default()
    })))?;
    stream.flush()?;
    // The node applies the edit on its own schedule.
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(400));
        configure(stream, timeout, feedback)?;
        let mut now = status(feedback);
        if now
            .channels
            .iter()
            .any(|c| c.index == index as u32 && c.name == name)
        {
            now.created = generated.then(|| (index as u32, STANDARD.encode(&psk)));
            return Ok(now);
        }
    }
    bail!("The node did not keep the new channel. Managed nodes refuse local edits.")
}

pub struct Radio {
    args: std::sync::Arc<Args>,
    listed: Option<Instant>,
    tcp: Option<TcpStream>,
    heartbeat: Instant,
    retry: Instant,
    feedback: Feedback,
}

fn drain(socket: &TcpStream, feedback: &mut Feedback) -> std::io::Result<()> {
    // Consume unsolicited telemetry and detect EOF before attempting a write.
    socket.set_nonblocking(true)?;
    let result = (|| {
        let mut reader = socket;
        for _ in 0..64 {
            let mut buf = [0; 4096];
            match reader.read(&mut buf) {
                Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => feedback.feed(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    })();
    socket.set_nonblocking(false)?;
    result
}

impl Radio {
    pub fn configure(&mut self, next: &Args) {
        if self.args.tcp() != next.tcp()
            || self.args.port != next.port
            || self.args.simulate != next.simulate
            || self.args.enabled(Network::Meshtastic) != next.enabled(Network::Meshtastic)
            || self.args.track_delivery != next.track_delivery
        {
            self.finish();
            self.tcp = None;
            self.listed = None;
            self.retry = Instant::now();
            self.link(if next.simulate {
                "Simulation"
            } else if next.tcp().is_some() {
                "Connecting"
            } else {
                "Serial"
            });
        }
        self.args = std::sync::Arc::new(next.clone());
    }
    pub fn new(args: &Args) -> Self {
        Self {
            args: std::sync::Arc::new(args.clone()),
            listed: None,
            tcp: None,
            heartbeat: Instant::now(),
            retry: Instant::now(),
            feedback: Feedback::default(),
        }
    }
    fn live(&self) -> bool {
        self.args.enabled(Network::Meshtastic) && !self.args.simulate
    }
    fn link(&self, state: &str) {
        crate::dashboard::link(Network::Meshtastic, state);
    }
    fn connect(&mut self) -> Result<()> {
        if let Some(host) = self.args.tcp()
            && self.tcp.is_none()
        {
            self.feedback.reset();
            self.tcp = Some(tcp(
                host,
                Duration::from_millis(self.args.timeout_ms),
                &mut self.feedback,
            )?);
            self.heartbeat = Instant::now();
            self.link("Connected");
            crate::dashboard::radio(Network::Meshtastic, &status(&self.feedback));
            self.listed = Some(Instant::now());
            eprintln!("Radio ready on {host}");
        }
        Ok(())
    }
    fn check(&mut self) {
        if let Some(s) = &mut self.tcp {
            let status = drain(s, &mut self.feedback).and_then(|_| {
                if self.heartbeat.elapsed() >= Duration::from_secs(30) {
                    s.write_all(&frame(PayloadVariant::Heartbeat(Default::default())))?;
                    self.heartbeat = Instant::now();
                }
                Ok(())
            });
            if let Err(e) = status {
                eprintln!("TCP session closed: {e}");
                self.link("Disconnected");
                self.tcp = None;
            }
        }
    }
    pub fn operate(&mut self, op: &Op) -> Result<Status> {
        let timeout = Duration::from_millis(self.args.timeout_ms);
        if let Op::Add { name, key } = op {
            secret(name, key)?;
        }
        let result = if self.args.tcp().is_some() {
            self.check();
            self.connect()?;
            let stream = self.tcp.as_mut().context("no TCP connection")?;
            let result = edit(stream, timeout, &mut self.feedback, op);
            if result.as_ref().is_err_and(|e| e.is::<std::io::Error>()) {
                self.tcp = None;
                self.link("Disconnected");
            }
            result
        } else {
            let mut port = serial(&self.args, timeout)?;
            edit(&mut port, timeout, &mut self.feedback, op)
        };
        if let Ok(status) = &result {
            crate::dashboard::radio(Network::Meshtastic, status);
        }
        self.listed = Some(Instant::now());
        result
    }
    pub fn rejected(&mut self) -> Vec<String> {
        std::mem::take(&mut self.feedback.rejected)
    }
    pub fn busy(&mut self) -> bool {
        self.check();
        self.feedback.busy(self.args.busy_percent)
    }
    pub fn finish(&mut self) {
        self.check();
        let deadline = Instant::now() + Duration::from_millis(500);
        while self.tcp.is_some() && self.feedback.waiting() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            self.check();
        }
        self.feedback.expire(true);
    }
    pub fn maintain(&mut self, idle: bool) {
        if !self.live() {
            return;
        }
        self.feedback.expire(false);
        self.check();
        if self.args.tcp().is_some()
            && Instant::now() >= self.retry
            && let Err(e) = self.connect()
        {
            self.link("Unavailable");
            eprintln!("Radio unavailable: {e}");
            self.retry = Instant::now() + Duration::from_secs(5);
        }
        // Follow channel edits made on the node. Serial opens on demand, so only
        // the dashboard asks for its list.
        if idle
            && self.tcp.is_some()
            && self
                .listed
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(600))
            && let Err(e) = self.operate(&Op::List)
        {
            eprintln!("Cannot list Meshtastic channels: {e:#}");
        }
    }

    fn ready(&mut self) -> Result<Box<dyn Write + '_>> {
        if self.args.tcp().is_some() {
            self.check();
            self.connect()?;
            return Ok(Box::new(self.tcp.as_mut().context("no TCP connection")?));
        }
        let timeout = Duration::from_millis(self.args.timeout_ms);
        let mut s = serial(&self.args, timeout)?;
        configure(&mut s, timeout, &mut self.feedback)?;
        Ok(Box::new(s))
    }

    pub fn send(&mut self, alert: &Alert, index: usize, text: &str) -> Result<()> {
        let args = self.args.clone();
        let id = if args.track_delivery {
            getrandom::u32().map_err(|e| anyhow::anyhow!("{e}"))?.max(1)
        } else {
            0
        };
        let frame_now = || {
            let port = alert.port(index, chrono::Utc::now());
            let bytes = frame(PayloadVariant::Packet(MeshPacket {
                to: u32::MAX,
                id,
                want_ack: id != 0,
                priority: if alert.rank == 3 && index == 0 {
                    mesh_packet::Priority::Alert as i32
                } else {
                    0
                },
                channel: alert.channel,
                hop_limit: args.hops,
                payload_variant: Some(mesh_packet::PayloadVariant::Decoded(Data {
                    portnum: port as i32,
                    payload: text.as_bytes().to_vec(),
                    ..Default::default()
                })),
                ..Default::default()
            }));
            if args.timings {
                eprintln!("mesh_port={}", port.as_str_name());
            }
            (bytes, port)
        };
        let report = |bytes: &[u8], port: PortNum| {
            crate::dashboard::event(
                "packet",
                || serde_json::json!({"network":"meshtastic","channel":alert.channel,"id":id,"index":index+1,"hops":args.hops,"text":text,"bytes":text.len(),"port":port.as_str_name(),"frame":bytes.iter().map(|v|format!("{v:02X}")).collect::<Vec<_>>().join(" "),"simulated":args.simulate}),
            );
        };
        if args.simulate {
            let (bytes, port) = frame_now();
            ensure!(
                bytes[..2] == [0x94, 0xc3]
                    && u16::from_be_bytes([bytes[2], bytes[3]]) as usize == bytes.len() - 4
            );
            let Some(PayloadVariant::Packet(p)) = ToRadio::decode(&bytes[4..])?.payload_variant
            else {
                bail!("missing packet")
            };
            let Some(mesh_packet::PayloadVariant::Decoded(d)) = p.payload_variant else {
                bail!("missing data")
            };
            ensure!(p.to == u32::MAX && d.portnum == port as i32);
            report(&bytes, port);
            println!(
                "[SIM channel={} hops={}] {}",
                p.channel,
                p.hop_limit,
                String::from_utf8(d.payload)?
            );
            return Ok(());
        }

        for attempt in 1..=args.attempts {
            let result = match self.ready() {
                Ok(mut s) => {
                    ensure!(
                        alert.expires.is_none_or(|end| chrono::Utc::now() < end),
                        "alert expired during connect"
                    );
                    let (bytes, port) = frame_now();
                    s.write_all(&bytes)
                        .and_then(|_| s.flush())
                        .map(|_| report(&bytes, port))
                }
                Err(e) if attempt < args.attempts => {
                    eprintln!("Radio connection failed: {e}, retrying");
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                Err(e) => return Err(e),
            };
            // Never replay a write whose delivery status is uncertain.
            if result.is_err() {
                self.link("Disconnected");
                self.tcp = None
            }
            result?;
            self.feedback.sent(
                id,
                (index == 0 && !alert.transcript).then(|| alert.identity()),
            );
            return Ok(());
        }
        unreachable!()
    }
}
fn edit(
    stream: &mut dyn Stream,
    timeout: Duration,
    feedback: &mut Feedback,
    op: &Op,
) -> Result<Status> {
    match op {
        Op::List => configure(stream, timeout, feedback).map(|_| status(feedback)),
        Op::Add { name, key } => add(stream, timeout, feedback, name, key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn heartbeat_on_idle_tcp() {
        use clap::Parser;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let args = Args::parse_from(["app"]);
        let mut radio = Radio::new(&args);
        radio.tcp = Some(TcpStream::connect(listener.local_addr().unwrap()).unwrap());
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        radio.heartbeat = Instant::now() - Duration::from_secs(31);
        radio.maintain(true);
        let expected = frame(PayloadVariant::Heartbeat(Default::default()));
        let mut got = vec![0; expected.len()];
        peer.read_exact(&mut got).unwrap();
        assert_eq!(expected, got);
    }
    #[test]
    fn channel_keys() {
        let (key, generated) = secret("Weather", "").unwrap();
        assert!(generated && key.len() == 32);
        assert_eq!(
            secret("Weather", "AAECAwQFBgcICQoLDA0ODw==").unwrap().0,
            (0..16).collect::<Vec<u8>>()
        );
        for (name, key) in [("", ""), ("name too long", ""), ("Weather", "AQ==")] {
            assert!(secret(name, key).is_err());
        }
    }
    #[test]
    fn unicode() {
        let text = "🌊é 長".repeat(120);
        let parts = chunks(&text, 200);
        assert!(parts.iter().all(|s| s.len() <= 200 && !s.is_empty()));
        assert_eq!(text, parts.concat());
    }
}
