use crate::radio::{Endpoint, Network};
use clap::Parser;
#[derive(Clone, Copy, Debug, clap::ValueEnum, PartialEq, Eq)]
pub enum Networks {
    Meshtastic,
    Meshcore,
    Both,
}
/// Channel indexes such as `0` or `0,3`. `none` clears a default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Channels(pub Vec<u32>);
impl std::ops::Deref for Channels {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        &self.0
    }
}
fn channels(s: &str, max: u32) -> Result<Channels, String> {
    let mut out = vec![];
    if !s.is_empty() && s != "none" {
        for item in s.split(',') {
            let n = channel(item.trim(), max)?;
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    Ok(Channels(out))
}
// Meshtastic nodes have 8 channels. MeshCore builds vary, up to a one-byte index.
fn mt_channels(s: &str) -> Result<Channels, String> {
    channels(s, 7)
}
fn mc_channels(s: &str) -> Result<Channels, String> {
    channels(s, 254)
}
#[derive(Clone, Copy, Debug, clap::ValueEnum, PartialEq, Eq)]
pub enum AlertApp {
    Critical,
    All,
    Off,
}

fn location(s: &str) -> Result<String, String> {
    if s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()) {
        Ok(s.into())
    } else {
        Err("expected six digits".into())
    }
}

#[derive(Parser, Debug, Clone)]
#[command(version, about = "Decode signed little-endian mono PCM from stdin")]
pub struct Args {
    /// Mesh networks that carry alerts
    #[arg(long, value_enum, default_value = "meshtastic")]
    pub network: Networks,
    /// MeshCore companion TCP host:port
    #[arg(long, conflicts_with_all=["meshcore_port","simulate","coast_guard"])]
    pub meshcore_host: Option<String>,
    /// MeshCore companion serial device (default: single USB port)
    #[arg(long, conflicts_with_all=["simulate","coast_guard"])]
    pub meshcore_port: Option<String>,
    /// MeshCore channels for alerts, e.g. 0,3
    #[arg(long, default_value = "0", value_parser=mc_channels)]
    pub meshcore_channel: Channels,
    /// MeshCore channels for critical alerts (default: the alert channels)
    #[arg(long, default_value = "none", value_parser=mc_channels)]
    pub meshcore_critical_channel: Channels,
    /// MeshCore channels for tests. Tests are ignored unless set
    #[arg(long, default_value = "none", value_parser=mc_channels)]
    pub meshcore_test_channel: Channels,
    /// Route a SAME area to a MeshCore channel, e.g. 006085=2 (repeatable)
    #[arg(long, value_delimiter=',', value_parser=mc_route, conflicts_with="coast_guard")]
    pub meshcore_route: Vec<(String, u32)>,
    /// Meshtastic channels for critical alerts (default: the alert channels)
    #[arg(long, default_value = "none", value_parser=mt_channels)]
    pub critical_channel: Channels,
    #[arg(skip)]
    pub profile: std::collections::BTreeMap<String, String>,
    /// Read-only web monitor on 127.0.0.1 (optional port, default 8787)
    #[arg(long,num_args=0..=1,default_missing_value="8787",conflicts_with="active")]
    pub dashboard: Option<u16>,
    /// Route a SAME area to a channel, e.g. 006085=2 (repeatable)
    #[arg(long, value_delimiter=',', value_parser=route, conflicts_with="coast_guard")]
    pub route: Vec<(String, u32)>,
    /// Override phone policy for a channel, e.g. 2=off (repeatable)
    #[arg(long, value_delimiter=',', value_parser=policy)]
    pub channel_policy: Vec<(u32, AlertApp)>,
    /// Packet text using {event}, {code}, {area}, {issuer}, {station}, {until}
    #[arg(long, value_parser=template, conflicts_with="compact")]
    pub template: Option<String>,
    /// Remember active SAME headers across restarts
    #[arg(long, conflicts_with = "coast_guard")]
    pub state_file: Option<std::path::PathBuf>,
    /// Show unexpired header writes and exit without opening a radio
    #[arg(long, requires = "state_file")]
    pub active: bool,
    /// Request broadcast routing feedback over TCP
    #[arg(long, conflicts_with_all=["simulate","port","coast_guard"])]
    pub track_delivery: bool,
    /// Hold optional traffic above this local channel utilization percentage
    #[arg(long,default_value_t=40,value_parser=clap::value_parser!(u8).range(1..=100))]
    pub busy_percent: u8,
    /// Maximum optional traffic deferral in seconds (0 disables it)
    #[arg(long,default_value_t=15,value_parser=clap::value_parser!(u64).range(0..=120))]
    pub defer_seconds: u64,
    /// Exit for a supervisor restart if no audio arrives for this many seconds
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..=600))]
    pub watchdog_seconds: Option<u64>,
    /// Report PCM level, clipping and decoder counters periodically
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..=3600))]
    pub health_seconds: Option<u64>,

    /// Decode outbound protobufs locally. Never open a radio or notify ntfy.
    #[arg(long, conflicts_with_all=["host","port","ntfy"])]
    pub simulate: bool,
    /// Meshtastic TCP host:port
    #[arg(long, conflicts_with = "port")]
    pub host: Option<String>,
    /// Keep a meshtasticd TCP connection ready (optional custom endpoint)
    #[arg(long, num_args=0..=1, default_missing_value="127.0.0.1:4403", conflicts_with_all=["host","port","simulate","coast_guard"])]
    pub meshtasticd: Option<String>,
    /// Send on two matching valid SAME headers, with normal decoding as fallback
    #[arg(long, conflicts_with = "coast_guard")]
    pub fast: bool,
    /// Log accepted header and packet timings to stderr
    #[arg(long)]
    pub timings: bool,
    /// Minimum spacing between live writes in milliseconds
    #[arg(long, default_value_t=2000, value_parser=clap::value_parser!(u64).range(0..=60000))]
    pub packet_gap_ms: u64,
    /// Maximum text bytes per packet, preserving UTF-8 boundaries (MeshCore uses at most 127)
    #[arg(long, default_value_t=200, value_parser=clap::value_parser!(u16).range(40..=200))]
    pub packet_bytes: u16,
    /// Timeout per connect or I/O operation in milliseconds
    #[arg(long, default_value_t=10000, value_parser=clap::value_parser!(u64).range(100..=60000))]
    pub timeout_ms: u64,
    /// Connection attempts before abandoning a pending write
    #[arg(long, default_value_t=3, value_parser=clap::value_parser!(u8).range(1..=8))]
    pub attempts: u8,
    /// Omit the issuer and station from the message
    #[arg(long)]
    pub compact: bool,
    /// Station label prepended to alert titles
    #[arg(long)]
    pub prefix: Option<String>,
    /// Serial device (default: single USB port)
    #[arg(long)]
    pub port: Option<String>,
    /// Meshtastic channels for alerts, e.g. 0,3
    #[arg(long,short,default_value="0",value_parser=mt_channels)]
    pub alert_channel: Channels,
    /// Use ALERT_APP for critical headers, all active alerts, or none
    #[arg(long, value_enum, default_value = "critical")]
    pub alert_app: AlertApp,
    /// Meshtastic channels for tests. Tests are ignored unless set
    #[arg(long,short,default_value="none",value_parser=mt_channels)]
    pub test_channel: Channels,
    #[arg(long,default_value_t=3,value_parser=clap::value_parser!(u32).range(1..=7))]
    pub hops: u32,
    #[arg(long,short,default_value_t=48000,value_parser=clap::value_parser!(u32).range(8000..=96000))]
    pub rate: u32,
    #[arg(long,short,value_delimiter=',',value_parser=location)]
    pub locations: Vec<String>,
    /// Offline executable reading PCM stdin, printing plain text
    #[arg(long)]
    pub transcribe: Option<String>,
    /// Save accepted alert WAVs, including up to 12s before confirmation and 4s after EOM
    #[arg(long, conflicts_with = "coast_guard")]
    pub record_dir: Option<std::path::PathBuf>,
    /// Keep only this many newest same-*.wav recordings (default unlimited)
    #[arg(long,requires="record_dir",value_parser=clap::value_parser!(u32).range(1..))]
    pub keep_recordings: Option<u32>,
    /// Preload WXWhisper once and reuse it across clips (WX1 protocol)
    #[arg(long, requires = "transcribe")]
    pub persistent: bool,
    /// Early local preview after the attention tone, followed by a complete final pass
    #[arg(long,requires="transcribe",conflicts_with_all=["live_seconds","coast_guard"],value_parser=clap::value_parser!(u32).range(3..=25))]
    pub preview_seconds: Option<u32>,
    /// Print partial local transcripts near pauses during an alert
    #[arg(long,requires="transcribe",conflicts_with_all=["forward_transcripts","coast_guard"],value_parser=clap::value_parser!(u32).range(5..=29))]
    pub live_seconds: Option<u32>,
    /// Maximum alert audio capture in seconds (extend for long archived recordings)
    #[arg(long, default_value_t=120, value_parser=clap::value_parser!(u32).range(10..=300))]
    pub voice_seconds: u32,
    /// Forward unverified alert speech on the selected channel (local only by default)
    #[arg(long, requires = "transcribe", conflicts_with = "coast_guard")]
    pub forward_transcripts: bool,
    /// Also send one provisional sentence confirmed across two persistent decodes
    #[arg(long, requires_all=["forward_transcripts","persistent"])]
    pub early_transcript: bool,
    /// Forward the complete transcript or at most two unverified sentence excerpts
    #[arg(
        long,
        value_enum,
        default_value = "full",
        requires = "forward_transcripts"
    )]
    pub transcript_mode: crate::transcript::Mode,
    /// Print non-alert audio transcripts locally in windows of this many seconds
    #[arg(long,requires="transcribe",value_parser=clap::value_parser!(u32).range(5..=180))]
    pub forecast_seconds: Option<u32>,
    /// Canadian Coast Guard continuous marine broadcast, local transcription only
    #[arg(long,requires="forecast_seconds",conflicts_with_all=["host","port","ntfy","locations","alert_channel","test_channel"])]
    pub coast_guard: bool,
    /// Read messages aloud via say or espeak-ng
    #[arg(long)]
    pub speak: bool,
    /// Also POST accepted alerts to this ntfy topic URL using curl
    #[arg(long)]
    pub ntfy: Option<String>,
}

impl Args {
    pub fn tcp(&self) -> Option<&str> {
        self.meshtasticd.as_deref().or(self.host.as_deref())
    }
    pub fn enabled(&self, network: Network) -> bool {
        !self.coast_guard
            && match network {
                Network::Meshtastic => self.network != Networks::Meshcore,
                Network::Meshcore => self.network != Networks::Meshtastic,
            }
    }
    pub fn endpoint(&self, network: Network) -> Endpoint {
        let (host, port) = match network {
            Network::Meshtastic => (self.tcp(), &self.port),
            Network::Meshcore => (self.meshcore_host.as_deref(), &self.meshcore_port),
        };
        match host {
            Some(h) => Endpoint::Tcp(h.into()),
            None => Endpoint::Serial(port.clone()),
        }
    }
    /// Two radios cannot share a serial port or both pick the only one.
    pub fn distinct_radios(&self) -> bool {
        self.simulate
            || !Network::ALL.into_iter().all(|n| self.enabled(n))
            || match Network::ALL.map(|n| self.endpoint(n)) {
                [Endpoint::Serial(a), Endpoint::Serial(b)] => a.is_some() && b.is_some() && a != b,
                [a, b] => a != b,
            }
    }
    pub fn alert_channels(&self, network: Network) -> &[u32] {
        match network {
            Network::Meshtastic => &self.alert_channel,
            Network::Meshcore => &self.meshcore_channel,
        }
    }
    pub fn critical_channels(&self, network: Network) -> &[u32] {
        match network {
            Network::Meshtastic => &self.critical_channel,
            Network::Meshcore => &self.meshcore_critical_channel,
        }
    }
    pub fn test_channels(&self, network: Network) -> &[u32] {
        match network {
            Network::Meshtastic => &self.test_channel,
            Network::Meshcore => &self.meshcore_test_channel,
        }
    }
    pub fn routes(&self, network: Network) -> &[(String, u32)] {
        match network {
            Network::Meshtastic => &self.route,
            Network::Meshcore => &self.meshcore_route,
        }
    }
    /// Text bytes per packet on one network.
    pub fn budget(&self, network: Network) -> usize {
        let limit = usize::from(self.packet_bytes);
        match network {
            Network::Meshtastic => limit,
            Network::Meshcore => limit.min(crate::meshcore::TEXT_BYTES),
        }
    }
}

fn channel(s: &str, max: u32) -> Result<u32, String> {
    s.parse::<u32>()
        .ok()
        .filter(|v| *v <= max)
        .ok_or_else(|| format!("expected channel 0–{max}"))
}
fn pair(s: &str, max: u32) -> Result<(String, u32), String> {
    let (code, ch) = s.split_once('=').ok_or("expected SAME_CODE=CHANNEL")?;
    Ok((location(code)?, channel(ch, max)?))
}
fn route(s: &str) -> Result<(String, u32), String> {
    pair(s, 7)
}
fn mc_route(s: &str) -> Result<(String, u32), String> {
    pair(s, 254)
}
fn policy(s: &str) -> Result<(u32, AlertApp), String> {
    let (ch, mode) = s
        .split_once('=')
        .ok_or("expected CHANNEL=critical|all|off")?;
    Ok((
        channel(ch, 7)?,
        <AlertApp as clap::ValueEnum>::from_str(mode, false)?,
    ))
}
fn template(s: &str) -> Result<String, String> {
    let valid = s.split_inclusive('}').all(|part| {
        if let Some((literal, token)) = part.split_once('{') {
            !literal.contains('}')
                && matches!(
                    token,
                    "event}" | "code}" | "area}" | "issuer}" | "station}" | "until}"
                )
        } else {
            !part.contains('}')
        }
    });
    if !valid
        || s.chars().any(char::is_control)
        || s.len() > 256
        || !s.contains("{area}")
        || !(s.contains("{event}") || s.contains("{code}"))
    {
        return Err("use {area} plus {event} or {code}, optional {station}, {issuer}, {until} (256 bytes max)".into());
    }
    Ok(s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_daemon_defaults() {
        let args = Args::parse_from(["app", "--meshtasticd"]);
        assert_eq!(args.tcp(), Some("127.0.0.1:4403"));
        assert_eq!(args.packet_gap_ms, 2000);
        assert!(!args.fast);
    }

    #[test]
    fn one_transport_only() {
        for flag in ["--simulate", "--port=tty", "--host=other:4403"] {
            assert!(Args::try_parse_from(["app", "--meshtasticd", flag]).is_err())
        }
    }

    #[test]
    fn network_choice_and_channel_lists() {
        let on = |flags: &[&str]| {
            let args = Args::try_parse_from([&["app"], flags].concat()).unwrap();
            Network::ALL.map(|n| args.enabled(n))
        };
        assert_eq!(on(&[]), [true, false]);
        assert_eq!(on(&["--network", "meshcore"]), [false, true]);
        assert_eq!(on(&["--network", "both"]), [true, true]);
        let args = Args::parse_from(["app", "-a", "1,3,1", "--meshcore-channel", "none"]);
        assert_eq!(args.alert_channels(Network::Meshtastic), [1, 3]);
        assert!(args.alert_channels(Network::Meshcore).is_empty());
        assert_eq!(args.budget(Network::Meshcore), 127);
        for flags in [
            ["-a", "8"],
            ["-a", "1,,2"],
            ["--meshcore-channel", "255"],
            ["--network", "none"],
        ] {
            assert!(Args::try_parse_from([&["app"], &flags[..]].concat()).is_err());
        }
    }
    #[test]
    fn two_radios_need_two_ports() {
        let distinct = |flags: &[&str]| {
            Args::try_parse_from([&["app", "--network", "both"], flags].concat())
                .unwrap()
                .distinct_radios()
        };
        assert!(!distinct(&[]));
        assert!(!distinct(&["--port", "a"]));
        assert!(!distinct(&["--port", "a", "--meshcore-port", "a"]));
        assert!(distinct(&["--port", "a", "--meshcore-port", "b"]));
        assert!(distinct(&["--meshtasticd"]));
        assert!(distinct(&["--simulate"]));
    }

    #[test]
    fn invalid_limits_rejected() {
        for flag in [
            "--packet-bytes=39",
            "--packet-bytes=201",
            "--attempts=0",
            "--timeout-ms=0",
            "--packet-gap-ms=60001",
        ] {
            assert!(Args::try_parse_from(["app", flag]).is_err())
        }
    }
}
