use crate::{
    Args,
    alert::Alert,
    mesh,
    radio::{self, Network, Radio},
    speak,
};
use anyhow::{Result, ensure};
use std::{
    process::Command,
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

struct Pending {
    alert: Alert,
    parts: std::sync::Arc<[String]>,
    index: usize,
    deferred: bool,
}
impl Pending {
    fn priority(&self) -> u8 {
        if self.index == 0 {
            self.alert.rank * 2
        } else {
            self.alert.rank
        }
    }
}
fn next(queue: &[Pending]) -> Option<usize> {
    queue
        .iter()
        .enumerate()
        .max_by_key(|(i, p)| (p.priority(), std::cmp::Reverse(*i)))
        .map(|(i, _)| i)
}

type Notice = (Option<Network>, Alert);

/// Each network has its own worker, so a slow or missing radio holds up only itself.
pub fn deliver(args: &Args, rx: Receiver<Alert>) -> Result<()> {
    thread::scope(|scope| {
        let (tx, notifications) = mpsc::sync_channel(64);
        let side = scope.spawn(|| notify(args, notifications));
        let mut workers = vec![];
        let mut outputs = vec![];
        for network in Network::ALL {
            let (out, queue) = mpsc::sync_channel(64);
            let tx = tx.clone();
            workers.push(scope.spawn(move || transmit(args, network, queue, tx)));
            outputs.push((network, out));
        }
        let mut failed = false;
        for alert in rx {
            if alert.destinations.is_empty() {
                eprintln!("{}", alert.body);
                failed |= tx.try_send((None, alert)).is_err();
                continue;
            }
            for (network, out) in &outputs {
                if alert.destinations.iter().any(|d| d.network == *network)
                    && out.try_send(alert.clone()).is_err()
                {
                    eprintln!("{} queue full, dropping an alert", network.label());
                    failed = true;
                }
            }
        }
        drop(outputs);
        for worker in workers {
            failed |= !worker.join().unwrap();
        }
        drop(tx);
        side.join().unwrap()?;
        ensure!(!failed, "one or more deliveries failed");
        Ok(())
    })
}

/// Returns false if any delivery failed.
fn transmit(
    args: &Args,
    network: Network,
    rx: Receiver<Alert>,
    tx: mpsc::SyncSender<Notice>,
) -> bool {
    let mut radio = Radio::new(network, args);
    let mut history = crate::history::History::load(args, network);
    let mut queue = Vec::<Pending>::new();
    let mut written =
        std::collections::HashMap::<String, (chrono::DateTime<chrono::Utc>, bool)>::new();
    // Suppress a second receiver's copy, even for tests or archived headers
    // with no current expiry. Remember only successful writes, per channel.
    let mut heard = std::collections::HashMap::<(String, bool), (usize, Instant)>::new();
    let mut failed = false;
    let mut closed = false;
    let mut available = Instant::now();
    let mut tick = Instant::now();
    let mut incoming = None;
    let mut current = crate::reload::current();
    loop {
        let batch = incoming
            .take()
            .into_iter()
            .chain(rx.try_iter())
            .take(64)
            .collect::<Vec<_>>();
        if let Some(next) = crate::reload::current()
            && current
                .as_ref()
                .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &next))
        {
            if current.as_ref().is_none_or(|old| {
                old.simulate != next.simulate || old.state_file != next.state_file
            }) {
                history = crate::history::History::load(&next, network);
            }
            radio.configure(&next);
            current = Some(next);
            tick = Instant::now();
        }
        let args = current.as_deref().unwrap_or(args);
        if tick <= Instant::now() {
            radio.maintain(queue.is_empty());
            history.prune();
            heard.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(300));
            written.retain(|_, (end, _)| *end > chrono::Utc::now());
            tick = Instant::now() + Duration::from_secs(1);
        }
        if queue.is_empty() {
            radio::serve(network, &mut radio);
        }
        for key in radio.rejected() {
            heard.retain(|(k, _), _| k != &key);
            history.forget(&key);
            written.remove(&key);
            queue.retain(|p| p.alert.identity() != key);
            failed = true;
        }
        // Bound the work per pass so a burst cannot starve the radio.
        for alert in batch {
            let mut notify_once = true;
            for d in alert.destinations.iter().filter(|d| d.network == network) {
                let channel = d.channel;
                let mut a = alert.clone();
                a.channel = channel;
                a.phone_until = d.phone_until;
                if let Some(input) = a.input
                    && (heard
                        .get(&(a.identity(), a.transcript))
                        .is_some_and(|(source, _)| *source != input)
                        || queue.iter().any(|p| {
                            p.alert.input != a.input
                                && p.alert.key == a.key
                                && p.alert.channel == a.channel
                                && p.alert.transcript == a.transcript
                        }))
                {
                    crate::dashboard::event(
                        "duplicate",
                        || serde_json::json!({"network":network.id(),"input":input,"channel":channel,"text":a.title}),
                    );
                    continue;
                }
                if a.expires.is_some() {
                    if a.transcript {
                        if !written.contains_key(&a.identity())
                            && !queue.iter().any(|p| {
                                !p.alert.transcript
                                    && p.alert.channel == channel
                                    && p.alert.key == a.key
                            })
                        {
                            continue;
                        }
                    } else if history.contains(&a)
                        || queue.iter().any(|p| {
                            !p.alert.transcript
                                && p.alert.channel == channel
                                && p.alert.key == a.key
                        })
                    {
                        eprintln!("duplicate channel={channel} event={}", a.key);
                        continue;
                    }
                }
                if queue.len() >= 128 {
                    let (i, p) = queue
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, p)| p.priority())
                        .unwrap();
                    eprintln!("Mesh queue full, dropping lower priority traffic");
                    failed = true;
                    if p.priority() >= a.rank * 2 {
                        continue;
                    }
                    queue.remove(i);
                }
                if notify_once {
                    eprintln!("{}", a.body);
                    if (args.ntfy.is_some() || args.speak)
                        && tx.try_send((Some(network), a.clone())).is_err()
                    {
                        eprintln!("Notification queue full");
                        failed = true;
                    }
                    notify_once = false;
                }
                let parts = d.parts.clone().unwrap_or_else(|| {
                    mesh::chunks(&a.body, args.budget(network))
                        .into_iter()
                        .map(str::to_owned)
                        .collect()
                });
                crate::dashboard::event(
                    "queue",
                    || serde_json::json!({"network":network.id(),"channel":channel,"bytes":a.body.len(),"text":a.body}),
                );
                queue.push(Pending {
                    alert: a,
                    index: 0,
                    parts,
                    deferred: false,
                });
            }
        }
        let now = Instant::now();
        let mut wait = tick.saturating_duration_since(now);
        if let Some(i) = next(&queue) {
            let p = &mut queue[i];
            if p.alert.expires.is_some_and(|end| chrono::Utc::now() >= end) {
                eprintln!("expired channel={} event={}", p.alert.channel, p.alert.key);
                queue.remove(i);
                continue;
            }
            if available > now {
                wait = wait.min(available - now);
            } else if p.alert.rank == 0
                && radio.busy()
                && p.alert.queued.elapsed() < Duration::from_secs(args.defer_seconds)
            {
                if !p.deferred {
                    eprintln!("mesh_busy deferred channel={}", p.alert.channel);
                    p.deferred = true;
                }
                wait = wait.min(Duration::from_millis(250));
                radio.maintain(false);
            } else {
                if p.index == 0
                    && p.alert.transcript
                    && p.alert.expires.is_some()
                    && !(if p.alert.provisional {
                        // Reserve the final follow-up for this channel even after an early text.
                        written
                            .get_mut(&p.alert.identity())
                            .is_some_and(|(_, sent)| !std::mem::replace(sent, true))
                    } else {
                        written.remove(&p.alert.identity()).is_some()
                    })
                {
                    queue.remove(i);
                    continue;
                }
                let part = &p.parts[p.index];
                if let Err(e) = radio.send(&p.alert, p.index, part) {
                    crate::dashboard::event(
                        "failure",
                        || serde_json::json!({"network":network.id(),"channel":p.alert.channel,"error":format!("{e:#}")}),
                    );
                    eprintln!("Radio write failed on {}: {e:#}", network.label());
                    failed = true;
                    queue.remove(i);
                    continue;
                }
                if !args.simulate {
                    available = Instant::now() + Duration::from_millis(args.packet_gap_ms);
                }
                if args.timings {
                    eprintln!(
                        "packet={} queued_to_write_ms={:.3} bytes={}",
                        p.index + 1,
                        p.alert.queued.elapsed().as_secs_f64() * 1000.,
                        part.len()
                    );
                }
                if p.index == 0
                    && let Some(input) = p.alert.input
                {
                    heard.insert(
                        (p.alert.identity(), p.alert.transcript),
                        (input, Instant::now()),
                    );
                }
                if p.index == 0 && !p.alert.transcript {
                    history.remember(&p.alert);
                    if args.forward_transcripts
                        && let Some(end) = p.alert.expires
                    {
                        written.insert(p.alert.identity(), (end, false));
                    }
                }
                p.index += 1;
                if p.index == p.parts.len() {
                    queue.remove(i);
                }
                continue;
            }
        } else if closed {
            break;
        }
        if closed {
            thread::sleep(wait);
        } else {
            match rx.recv_timeout(wait) {
                Ok(a) => incoming = Some(a),
                Err(RecvTimeoutError::Disconnected) => closed = true,
                Err(RecvTimeoutError::Timeout) => (),
            }
        }
    }
    radio.finish();
    for key in radio.rejected() {
        history.forget(&key);
        failed = true;
    }
    !failed
}

/// Both networks report an alert. Only the first one to do so notifies.
#[derive(Default)]
struct Once(std::collections::HashMap<(String, bool, bool), (Option<Network>, Instant)>);
impl Once {
    fn first(&mut self, network: Option<Network>, a: &Alert) -> bool {
        self.0
            .retain(|_, (_, at)| at.elapsed() < Duration::from_secs(24 * 3600));
        let key = (a.key.clone(), a.transcript, a.provisional);
        let (owner, _) = *self.0.entry(key).or_insert((network, Instant::now()));
        owner == network
    }
}

fn notify(args: &Args, rx: Receiver<Notice>) -> Result<()> {
    let mut failed = false;
    let mut once = Once::default();
    for (network, alert) in rx {
        if !once.first(network, &alert) {
            continue;
        }
        if let Some(url) = &args.ntfy {
            let result = Command::new("curl")
                .args([
                    "-q",
                    "--proto",
                    "=https,http",
                    "-fsS",
                    "--max-time",
                    "8",
                    "-H",
                    &format!("Title: {}", alert.title),
                    "--data-raw",
                    &alert.body,
                    "--",
                    url,
                ])
                .output();
            if !matches!(result,Ok(ref r) if r.status.success()) {
                eprintln!("ntfy delivery failed");
                failed = true
            }
        }
        if args.speak {
            speak(&alert.body)
        }
    }
    ensure!(!failed, "one or more deliveries failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alert::Locations;
    use clap::Parser;
    use sameold::MessageHeader;
    #[test]
    fn urgent_headers_interrupt_fragments_and_preserve_fifo() {
        let args = Args::parse_from(["app", "--alert-app", "off", "-t", "1"]);
        let db = Locations::load().unwrap();
        let job = |code, index| {
            let time = chrono::Utc::now().format("%j%H%M").to_string();
            let hdr = MessageHeader::new(format!("ZCZC-WXR-{code}-006085+0030-{time}-KTEST   -"))
                .unwrap();
            let alert = db.route(&args, &hdr).unwrap();
            Pending {
                alert,
                parts: vec![].into(),
                index,
                deferred: false,
            }
        };
        let mut q = vec![job("RWT", 1), job("TOA", 0), job("FFW", 0), job("TOR", 0)];
        assert_eq!(next(&q), Some(2));
        q[2].index = 1;
        assert_eq!(next(&q), Some(3));
        q[3].index = 1;
        assert_eq!(next(&q), Some(1));
    }
}
