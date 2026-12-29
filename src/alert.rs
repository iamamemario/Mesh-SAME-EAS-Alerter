use crate::{Args, config::AlertApp, radio::Network};
use anyhow::Result;
use chrono::{DateTime, Utc};
use meshtastic::protobufs::PortNum;
use sameold::MessageHeader;
use std::collections::HashMap;
use strum::EnumMessage;

#[derive(Clone, Debug)]
pub struct Destination {
    pub network: Network,
    pub channel: u32,
    pub phone_until: Option<DateTime<Utc>>,
    /// Forwarded speech, split for this network's packet size.
    pub parts: Option<std::sync::Arc<[String]>>,
}

#[derive(Clone, Debug)]
pub struct Alert {
    pub input: Option<usize>,
    pub(crate) _work: crate::reload::Work,
    pub channel: u32,
    /// Empty when no channel is chosen for this kind of alert. It stays local.
    pub destinations: Vec<Destination>,
    pub key: String,
    pub expires: Option<DateTime<Utc>>,
    pub rank: u8,
    pub code: String,
    pub provisional: bool,
    /// This is forwarded speech rather than the decoded header.
    pub transcript: bool,
    pub queued: std::time::Instant,
    pub title: String,
    pub body: String,
    pub(crate) phone_until: Option<DateTime<Utc>>,
}

impl Alert {
    pub fn identity(&self) -> String {
        format!("{}:{}", self.channel, self.key)
    }
    pub fn port(&self, index: usize, now: DateTime<Utc>) -> PortNum {
        if index == 0 && self.phone_until.is_some_and(|end| now < end) {
            PortNum::AlertApp
        } else {
            PortNum::TextMessageApp
        }
    }

    /// Replace the header text with speech. False if it fits on no network.
    pub fn set_transcript(&mut self, split: impl Fn(Network) -> Vec<String>) -> bool {
        let parts = Network::ALL.map(|n| {
            let used = self.destinations.iter().any(|d| d.network == n);
            (n, if used { split(n) } else { vec![] }.into())
        });
        self.phone_until = None;
        self.transcript = true;
        self.rank = 0;
        for d in &mut self.destinations {
            let (_, own): &(_, std::sync::Arc<[String]>) =
                parts.iter().find(|(n, _)| *n == d.network).unwrap();
            d.phone_until = None;
            d.parts = Some(own.clone());
        }
        self.destinations
            .retain(|d| d.parts.as_ref().is_some_and(|p| !p.is_empty()));
        let first = self.destinations.first().and_then(|d| d.parts.clone());
        self.body = first.as_ref().map(|p| p.join("\n")).unwrap_or_default();
        first.is_some()
    }
}

const ORIGINATORS: [&str; 4] = ["WXR", "CIV", "PEP", "EAS"];
fn critical_code(code: &str) -> bool {
    matches!(
        code,
        "TOR"
            | "SVR"
            | "FFW"
            | "TSW"
            | "EWW"
            | "EAN"
            | "EVI"
            | "CDW"
            | "EQW"
            | "HMW"
            | "NUW"
            | "RHW"
            | "SPW"
    )
}
/// Channel choice ignores the clock, so a wrong system time cannot move a
/// warning off the critical channels. Phone alerts still check it.
fn critical(h: &MessageHeader) -> bool {
    critical_code(h.event_str())
        && !h.event().is_test()
        && ORIGINATORS.contains(&h.originator_str())
}

// Explicit codes only. SAME's fallback interpretation of unknown event suffixes
// and user-supplied text must never promote a message to a phone alert.
fn phone_until(mode: AlertApp, h: &MessageHeader, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if mode == AlertApp::Off
        || h.event().is_test()
        || h.event().is_unrecognized()
        || !ORIGINATORS.contains(&h.originator_str())
    {
        return None;
    }
    match h.event_str() {
        code if critical_code(code) => (),
        "AVA" | "AVW" | "BLU" | "BZW" | "CAE" | "CEM" | "CFA" | "CFW" | "DSW" | "FFA" | "FLA"
        | "FLW" | "FRW" | "FSW" | "FZW" | "HUA" | "HUW" | "HWA" | "HWW" | "LAE" | "LEW" | "SMW"
        | "SQW" | "SSA" | "SSW" | "SVA" | "TOA" | "TOE" | "TRA" | "TRW" | "TSA" | "VOW" | "WSA"
        | "WSW"
            if mode == AlertApp::All => {}
        _ => return None,
    }
    let (hours, minutes) = h.valid_duration_fields();
    if minutes >= 60 || !minutes.is_multiple_of(15) || (hours >= 1 && !minutes.is_multiple_of(30)) {
        return None;
    }
    let issued = h.issue_datetime(&now).ok()?;
    let end = h
        .purge_datetime(&now)
        .ok()?
        .min(issued + h.valid_duration());
    (issued <= now && now < end).then_some(end)
}

pub struct Locations(HashMap<String, String>);

impl Locations {
    pub fn load() -> Result<Self> {
        let mut map = HashMap::new();
        let sources = [
            include_bytes!("../data/us.csv").as_slice(),
            include_bytes!("../data/marine.csv").as_slice(),
        ];
        for source in sources {
            for record in csv::ReaderBuilder::new()
                .has_headers(false)
                .from_reader(source)
                .records()
            {
                let row = record?;
                map.insert(row[0].into(), format!("{} {}", &row[1], row[2].trim()));
            }
        }
        Ok(Self(map))
    }

    fn describe(&self, code: &str) -> String {
        const PART: [&str; 10] = [
            "",
            "Northwest ",
            "North ",
            "Northeast ",
            "West ",
            "Central ",
            "East ",
            "Southwest ",
            "South ",
            "Southeast ",
        ];
        let base = format!("0{}", &code[1..]);
        match self.0.get(&base) {
            Some(name) => format!("{}{name}", PART[(code.as_bytes()[0] - b'0') as usize]),
            None => code.into(),
        }
    }

    pub fn route(&self, args: &Args, hdr: &MessageHeader) -> Option<Alert> {
        let event = hdr.event();
        let codes: Vec<_> = hdr.location_str_iter().collect();
        let national = hdr.is_national();
        let allowed =
            |c: &str| args.locations.is_empty() || args.locations.iter().any(|f| overlaps(f, c));
        if !national && !codes.iter().any(|c| allowed(c)) {
            return None;
        }
        let now = Utc::now();
        let mut destinations = Vec::<Destination>::new();
        for network in Network::ALL.into_iter().filter(|n| args.enabled(*n)) {
            let mut channels = Vec::new();
            if event.is_test() {
                channels.extend(args.test_channels(network));
            } else {
                // Critical channels replace the usual ones for critical alerts.
                let chosen = args.critical_channels(network);
                let special = critical(hdr) && !chosen.is_empty();
                let usual = if special {
                    chosen
                } else {
                    args.alert_channels(network)
                };
                if national || special {
                    channels.extend(usual);
                }
                for (area, ch) in args.routes(network) {
                    if national
                        || codes
                            .iter()
                            .any(|c| allowed(c) && overlaps(area, c) && allowed(area))
                    {
                        channels.push(*ch);
                    }
                }
                if channels.is_empty() {
                    channels.extend(usual);
                }
            }
            for channel in channels {
                if destinations
                    .iter()
                    .any(|d| d.network == network && d.channel == channel)
                {
                    continue;
                }
                let mode = args
                    .channel_policy
                    .iter()
                    .find(|(ch, _)| *ch == channel)
                    .map_or(args.alert_app, |(_, mode)| *mode);
                destinations.push(Destination {
                    network,
                    channel,
                    phone_until: (network == Network::Meshtastic)
                        .then(|| phone_until(mode, hdr, now))
                        .flatten(),
                    parts: None,
                });
            }
        }
        if event.is_test() && destinations.is_empty() {
            return None;
        }
        let area = if national {
            "Nationwide".to_owned()
        } else {
            codes
                .iter()
                .map(|c| self.describe(c))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let issued = hdr.issue_datetime(&now).ok();
        let expires = issued
            .filter(|t| *t <= now)
            .map(|t| t + hdr.valid_duration())
            .filter(|end| *end > now);
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        let key = format!(
            "{}:{}:{}:{}:{}",
            hdr.originator_str(),
            hdr.event_str(),
            issued.map_or(0, |t| t.timestamp()),
            hdr.valid_duration().num_seconds(),
            sorted.join(",")
        );
        let rank = if phone_until(AlertApp::Critical, hdr, now).is_some() {
            3
        } else if phone_until(AlertApp::All, hdr, now).is_some() {
            2
        } else if event.is_test() {
            0
        } else {
            1
        };
        let title = match &args.prefix {
            Some(prefix) => format!("{prefix} {event}"),
            None => event.to_string(),
        };
        let issuer = hdr.originator().get_detailed_message().unwrap_or("Unknown");
        let body = if let Some(template) = &args.template {
            let until =
                expires.map_or_else(|| "unknown".into(), |t| t.format("%H:%M UTC").to_string());
            let mut out = String::new();
            for piece in template.split_inclusive('}') {
                if let Some((prefix, token)) = piece.rsplit_once('{') {
                    out.push_str(prefix);
                    out.push_str(match token {
                        "code}" => hdr.event_str(),
                        "area}" => &area,
                        "station}" => hdr.callsign().trim(),
                        "event}" => &title,
                        "issuer}" => issuer,
                        "until}" => &until,
                        _ => unreachable!(),
                    });
                } else {
                    out.push_str(piece);
                }
            }
            out
        } else if args.compact {
            format!("{title} ({}) — {area}", hdr.event_str())
        } else {
            format!(
                "{title} ({}) — {area}. {issuer} {}",
                hdr.event_str(),
                hdr.callsign().trim()
            )
        };
        Some(Alert {
            _work: crate::reload::Work::new(),
            input: None,
            queued: std::time::Instant::now(),
            phone_until: destinations.first().and_then(|d| d.phone_until),
            channel: destinations.first().map_or(0, |d| d.channel),
            destinations,
            key,
            expires,
            rank,
            provisional: false,
            transcript: false,
            code: hdr.event_str().to_owned(),
            title,
            body,
        })
    }
}

fn overlaps(a: &str, b: &str) -> bool {
    a[1..3] == b[1..3]
        && (a.ends_with("000")
            || b.ends_with("000")
            || (a[3..] == b[3..] && (a.starts_with('0') || b.starts_with('0') || a == b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    #[test]
    fn databases() {
        let us = Locations::load().unwrap();
        assert_eq!(us.describe("101001"), "Northwest Autauga AL");
        assert!(us.describe("073530").contains("ANZ530"));
        assert_eq!(us.describe("099999"), "099999");
        assert!(overlaps("073000", "073530"));
        assert!(overlaps("006085", "206085"));
        assert!(!overlaps("106085", "206085"));
    }
    #[test]
    fn routing() {
        let db = Locations::load().unwrap();
        let mut args = Args::parse_from(["app", "--locations", "006085", "-a", "3"]);
        let header = |event, code| {
            MessageHeader::new(format!("ZCZC-WXR-{event}-{code}+0030-0011200-KTEST   -")).unwrap()
        };
        assert!(db.route(&args, &header("RWT", "006085")).is_none());
        args.test_channel.0 = vec![1];
        assert_eq!(
            db.route(&args, &header("RWT", "006085")).unwrap().channel,
            1
        );
        assert!(db.route(&args, &header("TOR", "006087")).is_none());
        assert_eq!(
            db.route(&args, &header("TOR", "006085")).unwrap().channel,
            3
        );
        assert!(db.route(&args, &header("EAN", "000000")).is_some());
    }
    #[test]
    fn networks_and_critical_channels() {
        let db = Locations::load().unwrap();
        let to = |flags: &str, event: &str, area: &str| {
            let args = Args::parse_from(["app"].into_iter().chain(flags.split_whitespace()));
            let h = MessageHeader::new(format!("ZCZC-WXR-{event}-{area}+0030-0011200-KTEST   -"))
                .unwrap();
            db.route(&args, &h).map(|a| {
                a.destinations
                    .iter()
                    .map(|d| format!("{}{}", &d.network.id()[4..5], d.channel))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        };
        let both = "--network both -a 0,2 --meshcore-channel 1,9 -t 4 \
                    --critical-channel 5 --meshcore-critical-channel 1,30";
        assert_eq!(to(both, "FLS", "006085").unwrap(), "t0 t2 c1 c9");
        // The header date above is not current. Channel choice must not depend on it.
        assert_eq!(to(both, "TOR", "006085").unwrap(), "t5 c1 c30");
        assert_eq!(to(both, "RWT", "006085").unwrap(), "t4");
        let routed = format!("{both} --meshcore-route 006085=7,006087=8");
        assert_eq!(to(&routed, "TOR", "006085").unwrap(), "t5 c1 c30 c7");
        assert_eq!(to(&routed, "FLS", "006085").unwrap(), "t0 t2 c7");
        assert_eq!(to(&routed, "EAN", "000000").unwrap(), "t5 c1 c30 c7 c8");
        let only = "--network meshcore --meshcore-channel none --meshcore-critical-channel 3";
        assert_eq!(to(only, "TOR", "006085").unwrap(), "c3");
        assert_eq!(to(only, "FLS", "006085").unwrap(), "");
        assert!(to(only, "RWT", "006085").is_none());
        // Without critical channels, critical alerts follow the usual ones.
        assert_eq!(to("--network meshcore", "TOR", "006085").unwrap(), "c0");
    }
    #[test]
    fn speech_is_split_per_network() {
        let db = Locations::load().unwrap();
        let args = Args::parse_from(["app", "--network", "both"]);
        let h = MessageHeader::new("ZCZC-WXR-TOR-006085+0030-0011200-KTEST   -").unwrap();
        let mut a = db.route(&args, &h).unwrap();
        assert!(
            a.set_transcript(|n| vec!["part".into(); if n == Network::Meshcore { 2 } else { 1 }])
        );
        let parts = |a: &Alert| {
            a.destinations
                .iter()
                .map(|d| d.parts.as_ref().unwrap().len())
                .collect::<Vec<_>>()
        };
        assert_eq!(parts(&a), [1, 2]);
        assert!(a.set_transcript(|n| vec!["x".into(); usize::from(n == Network::Meshcore)]));
        assert_eq!(parts(&a), [1]);
        assert!(!a.set_transcript(|_| vec![]));
    }
}

#[cfg(test)]
mod port_tests {
    use super::*;
    use clap::Parser;
    fn now() -> DateTime<Utc> {
        "2026-01-01T12:01:00Z".parse().unwrap()
    }
    fn header(code: &str) -> MessageHeader {
        MessageHeader::new(format!("ZCZC-WXR-{code}-006085+0030-0011200-LABTEST -")).unwrap()
    }
    #[test]
    fn allowlist_and_default() {
        assert_eq!(Args::parse_from(["app"]).alert_app, AlertApp::Critical);
        for code in "TOR SVR FFW TSW EWW EAN EVI CDW EQW HMW NUW RHW SPW".split_whitespace() {
            let h = header(code);
            assert!(
                phone_until(AlertApp::Critical, &h, now()).is_some(),
                "{code}"
            );
            assert!(phone_until(AlertApp::All, &h, now()).is_some());
            assert!(phone_until(AlertApp::Off, &h, now()).is_none());
        }
        for code in "TOA SVA WSW CAE FFA TSA SMW CEM HUW".split_whitespace() {
            let h = header(code);
            assert!(phone_until(AlertApp::Critical, &h, now()).is_none());
            assert!(phone_until(AlertApp::All, &h, now()).is_some(), "{code}");
        }
    }
    #[test]
    fn tests_statements_and_unknowns_never_alert() {
        for code in
            "RWT RMT NPT NST NAT DMO EAT NMN SPS SVS FFS FLS HLS ADR NIC XXX ZZW".split_whitespace()
        {
            for mode in [AlertApp::All, AlertApp::Critical, AlertApp::Off] {
                assert!(phone_until(mode, &header(code), now()).is_none(), "{code}");
            }
        }
    }
    #[test]
    fn reject_stale_future_and_malformed_times() {
        for time in ["0011300", "0011100", "0012401", "0001200"] {
            let h =
                MessageHeader::new(format!("ZCZC-WXR-TOR-006085+0030-{time}-LABTEST -")).unwrap();
            assert!(phone_until(AlertApp::All, &h, now()).is_none(), "{time}");
        }
        for duration in ["0000", "0001", "0060", "0115"] {
            let h = MessageHeader::new(format!("ZCZC-WXR-TOR-006085+{duration}-0011200-LABTEST -"))
                .unwrap();
            assert!(
                phone_until(AlertApp::All, &h, now()).is_none(),
                "{duration}"
            );
        }
    }
    #[test]
    fn only_first_header_fragment_can_alert() {
        let mut a = Alert {
            _work: crate::reload::Work::new(),
            input: None,
            channel: 0,
            destinations: vec![],
            key: String::new(),
            expires: None,
            rank: 3,
            provisional: false,
            transcript: false,
            code: "TOR".into(),
            queued: std::time::Instant::now(),
            title: "test".into(),
            body: "test".into(),
            phone_until: phone_until(AlertApp::Critical, &header("TOR"), now()),
        };
        assert_eq!(a.port(0, now()), PortNum::AlertApp);
        assert_eq!(a.port(1, now()), PortNum::TextMessageApp);
        assert_eq!(
            a.port(0, now() + chrono::Duration::minutes(30)),
            PortNum::TextMessageApp
        );
        a.set_transcript(|_| vec!["Tornado warning".into()]);
        assert_eq!(a.port(0, now()), PortNum::TextMessageApp);
    }
}
