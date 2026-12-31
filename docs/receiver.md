# Receiver reference

Forward U.S. NOAA Weather Radio SAME alerts to Meshtastic and MeshCore channels over USB serial or TCP. The Rust application decodes audio and speaks both radio protocols directly. The core receiver runs offline without the Meshtastic Python CLI or meshcore-cli.

**Experimental supplemental receiver.** Keep an official warning source available. A successful radio write does not confirm delivery to other nodes. Speech recognition can omit cancellations or change places, times and hazards.

## Try it without hardware

Install current stable Rust and Python 3. From this directory run

```sh
python3 sim/player.py --marine --noise 180
```

Expect one Required Weekly Test on simulated channel 2 for Chesapeake Bay (ANZ530). The player generates three SAME bursts and end markers, substitutes mono PCM for rtl_fm and sends it through the real decoder. The simulator validates and displays outbound protobufs locally. It never opens a radio or posts to ntfy. Keep test recordings off the air.

- Add `--speak` for local readout with macOS say or Linux espeak-ng. Only decoded text goes to the speaker.
- Use `--realtime` to pace playback, or `--voice speech.raw` to insert a 48 kHz mono signed 16-bit little-endian recording.
- Use `--wav recording.wav` to replay a whole mono 16-bit PCM WAV at its own sample rate. A file without a decodable header prints a diagnostic.
- Pass `--binary /path/to/Meshtastic-SAME-EAS-Alerter` to skip the Cargo build.

## One or two receivers on Raspberry Pi OS

On a fresh installation, pick a primary input. Run the corresponding command in the extracted ARM64 bundle. Open the printed HTTPS address and pair. Leave **Mesh output** on **Receive only** while checking both stations.

| Primary | Start command | Device example | Tuning |
|---|---|---|---|
| RTL-SDR | `sudo ./setup start rtl` | `0` or a unique USB serial | Fixed station or startup scan |
| SoapySDR | `sudo ./setup start soapy` | `driver=hackrf,serial=YOUR_SERIAL` | Fixed station |
| Scanner audio | `sudo ./setup start alsa` | `plughw:1,0` | Tune the scanner manually. MHz is a label |

Plain `sudo ./setup start` defaults to RTL-SDR. On an existing install it starts the saved configuration. Change inputs under **Settings → Receiver**. Run `sudo ./setup devices` to check installed programs. It skips device probes while the service is running. Use stable device identifiers where possible. USB indexes may change after a reboot.

Setup installs the primary RTL or ALSA tools if missing. For a second type install its tools separately with `sudo apt install rtl-sdr` or `sudo apt install alsa-utils`. For SoapySDR, install [rx_fm from rx_tools](https://github.com/rxseger/rx_tools), `soapysdr-tools` and your device module, for example `soapysdr-module-hackrf`. Put rx_fm in /usr/local/bin or /usr/bin. Check the driver and serial with [SoapySDRUtil --find](https://manpages.debian.org/trixie/soapysdr-tools/SoapySDRUtil.1.en.html) before starting. This backend is experimental. Verify USB permissions for the same-alerter service account and confirm that your driver produces usable narrowband FM audio at 48 kHz.

For example, set primary RTL device 0 to 162.550 MHz and second RTL device 1 to 162.425 MHz. Or choose SoapySDR or a scanner for either input. Each requires its own physical receiver. Do not select one device through two aliases. Both decode continuously. There is no time sharing or single-tuner dual-channel mode. The monitor follows the primary and switches to the second when the primary stops or goes quiet. Both still feed the same delivery queue. Matching alerts across inputs are suppressed per destination for five minutes, with separate handling of transcript packets. Active-alert history can suppress repeats longer.

Check **Receiving**, **Quiet** or **No audio** separately for each input. These indicate sample flow and amplitude. Listen to verify the correct station and check a scheduled SAME test on each before depending on the installation. Disconnect each device in turn with delivery disabled and verify the other continues. Missing samples trigger a per-input watchdog (30 seconds by default). Failed starts retry with backoff up to 30 seconds. Continuous noise can mask a lost station. Both inputs share power, the host and mesh radio. Keep an independent official alert source available.

For a CLI-only installation, set these values in /etc/default/same-alerter, replacing existing entries. Web installations use the saved dashboard profile.

```ini
DELIVERY=0
SDR_BACKEND=rtl
SDR_DEVICE=0
FREQUENCY_HZ=162550000
BACKUP_BACKEND=rtl
BACKUP_DEVICE=1
BACKUP_HZ=162425000
```

## Receive live U.S. alerts

Install rtl-sdr, attach the SDR and a configured radio, and build with `cargo build --release --locked`. Substitute your local NOAA frequency in Hz and radio port. **Without --simulate accepted alerts go to the live radio.**

```sh
rtl_fm -f 162550000 -s 48000 -r 48000 | target/release/Meshtastic-SAME-EAS-Alerter --port /dev/ttyACM0 --alert-channel 0 --locations 006085,006087
```

Use `--host 192.168.1.20:4403` instead of a serial path for TCP. With neither option, the application tries a single detected USB serial device. On a Pi, grant your user serial device access. Specify the port if detection fails. Input is little-endian signed 16-bit mono PCM. Set `--rate` to match the stream (8–96 kHz, default 48 kHz).

| Option | Behavior |
|---|---|
| `--network meshtastic` | Use `meshtastic` (default), `meshcore` or `both` |
| `--alert-channel 0` | Broadcast on Meshtastic channels 0–7. Separate several with commas, or use `none` |
| `--critical-channel 1,3` | Send critical alerts here instead. Omit to use the alert channels |
| `--test-channel 2` | Send tests separately. Omit to suppress tests |
| `--hops 3` | Set mesh hop limit from 1 to 7 |
| `--locations 073000,006085` | Accept matching areas. Omit for all. National events bypass this filter |
| `--ntfy https://server/topic` | Also post accepted messages using curl. The title is the decoded event. Use a trusted private topic |
| `--simulate` | Local packet inspection only. Conflicts with host, port and ntfy |

## MeshCore

Use a node with **companion** firmware for USB or WiFi. The receiver uses the same companion protocol as the MeshCore apps and `meshcore-cli`. Repeater, room server and Bluetooth-only firmware cannot be used. Upstream release downloads do not include MeshCore, so [install from this fork](../README.md#install). To run it by hand instead:

```sh
cargo build --release --locked
rtl_fm -f 162550000 -s 48000 -r 48000 | target/release/Meshtastic-SAME-EAS-Alerter --network meshcore --meshcore-port /dev/ttyACM0 --meshcore-channel 0,2 --meshcore-critical-channel 5
```

| Option | Service setting | Behavior |
|---|---|---|
| `--meshcore-port /dev/ttyACM0` | `MESHCORE_LINK=usb`, `MESHCORE_PORT` | USB at 115200 baud. Omit when only one USB serial device is attached |
| `--meshcore-host 192.168.1.30:5000` | `MESHCORE_LINK=tcp`, `MESHCORE_ADDRESS` | WiFi companion. The usual port is 5000 |
| `--meshcore-channel 0,2` | `MESHCORE_CHANNEL` | Alert channels. Default 0. Use `none`, or a blank setting, for critical alerts and routes only |
| `--meshcore-critical-channel 5` | `MESHCORE_CRITICAL_CHANNEL` | Critical alerts go here instead of the alert channels |
| `--meshcore-test-channel 4` | `MESHCORE_TEST_CHANNEL` | Tests. Omit to ignore them |
| `--meshcore-route 006085=2` | `MESHCORE_ROUTES` | Area routes, as for Meshtastic |

With `--network both`, add the Meshtastic options too. Two USB radios need `--port` and `--meshcore-port`. Prefer stable names under /dev/serial/by-id. Each radio has its own worker, so a slow or missing radio does not delay the other. Active-alert history is also separate. MeshCore uses the state file name plus `.meshcore`.

- MeshCore puts the node name in front of each message inside a 160-byte limit. Text is split at 127 bytes, which fits the longest name.
- There is no MeshCore equivalent of ALERT_APP, a hop limit or routing feedback. **Written** means the node accepted the message for sending, not that anyone heard it.
- The node accepts messages for an empty channel without an error. The receiver therefore checks the slot first and reports a failure if it is empty.
- A message is not sent again if the node stops answering after it was written. It may already be on the air.
- WiFi companion firmware serves one client at a time. Opening the phone app over WiFi disconnects the receiver, and the receiver disconnects the app when it reconnects.

### Critical channels

Critical means the same event codes as the `critical` [phone policy](#phone-alerts). When critical channels are set they replace the usual channels for those alerts. Channels from a matching area route still receive them. Critical channels do not depend on the receiver clock or the phone policy.

### Channels in the dashboard

**Load channels from node** reads the names from the node in the form, before or after saving. A running receiver answers over its existing connection, so listing does not interrupt it. Names are kept in channels.json. Existing channel keys are never sent to the browser, logged or stored by the receiver.

**Add a channel** uses the first unused slot and never replaces a channel. MeshCore keys are 32 hexadecimal characters. Meshtastic keys are Base64 for 16 or 32 bytes. A blank key generates a new one, shown once. Remove or rename channels in the official apps, then load the list again. A Meshtastic node in managed mode refuses changes.

## Phone alerts

The first mesh packet of an eligible SAME header uses Meshtastic ALERT_APP (port 11), which may trigger an urgent phone notification. All other packets use TEXT_MESSAGE_APP. Set it with `--alert-app critical|all|off` or the service setting `ALERT_APP`. A channel-specific policy overrides the default.

- `critical` is the default. It covers TOR, SVR, FFW, TSW, EWW, EAN, EVI, CDW, EQW, HMW, NUW, RHW and SPW.
- `all` adds other supported active warnings, emergencies and watches, including TOA, SVA, FFA, HUW, WSW and CAE.
- `off` uses ordinary text exclusively.

Tests, administrative messages, statements, unknown codes, expired or future headers, speech and continuation packets cannot trigger the phone alert port. Tests are ignored unless a test channel is configured. Forecasts stay local. Set the UTC clock correctly. A SAME header has no year or authentication, so use --simulate for every replay. A recording of a valid warning can look current.

### Running with meshtasticd

With a configured local daemon and SDR, use the following pipeline. This is a live broadcast command. Choose the frequency and channel for your station.

```sh
rtl_fm -f 162550000 -s 48000 -r 48000 | target/release/Meshtastic-SAME-EAS-Alerter --meshtasticd --alert-channel 0 --fast --timings
```

The default daemon endpoint is 127.0.0.1:4403. Use `--meshtasticd 127.0.0.1:4404` for another port. Choose only one of meshtasticd, host, port or simulation. The daemon owns the radio. Keep its plaintext TCP API on loopback or a trusted network.

Both TCP options connect at startup, skip the node database (configuration ID 69420), reuse the connection, drain unsolicited data and send a heartbeat every 30 seconds while idle. An idle disconnect triggers reconnection. Connection failures retry after five seconds while idle. A pending write uses up to three connection attempts by default. Uncertain writes are never automatically replayed. Serial opens on demand per packet. See the [Meshtastic protocol guide](https://github.com/meshtastic/meshtastic-sdk/blob/main/docs/protocol.md).

### Raspberry Pi setup

Use `./install.sh` as described in [Install](../README.md#install). See also the [platform notes and update guide](../etc/pi/README.md). The packaged installer uses `sudo ./setup install FREQUENCY_HZ CHANNEL` and leaves live delivery stopped. Edit `/etc/default/same-alerter`. Install and configure meshtasticd separately. From a new bundle, `sudo ./setup update` preserves configuration and recordings. Use `sudo ./setup rollback` to switch back.

Build a bundle by hand using `speech/setup both cpu` followed by `scripts/package-pi.sh target/release ~/SAME-Pi`. Supply an unused output path on disk. Add `off`, `small` or `medium` to choose the speech models. The same script accepts a cross-compiled release directory. Weights are kept outside Git.

Use `--record-dir /path/to/recordings --keep-recordings 50` for private WAV files with header pre-roll. Recording runs independently from transcription and is disabled by default. Omit the retention option for unlimited storage. Use `--transcribe speech/transcribe --persistent --preview-seconds 5` for a warm local preview followed by a complete final pass. With a local speech executable, `--live-seconds 25` emits partial transcripts near pauses without waiting for end-of-message. This option conflicts with forwarding transcripts.

### Latency and formatting

| Option | Effect |
|---|---|
| `--fast` | Forward after two consecutive matching parsed SAME headers within 10 seconds. The normal decoder handles disagreements. The final matching header is suppressed to avoid duplicate delivery. Speech capture still follows the normal decoder. |
| `--timings` | Print audio position from stream start and elapsed queue-to-write time per packet. The write measurement includes any pacing and connection delays. |
| `--packet-gap-ms 2000` | Minimum spacing between live writes, 0–60000 ms. Former default was 20000. Increase for slow links or busy meshes. |
| `--packet-bytes 200` | Split text at UTF-8 boundaries, 40–200 bytes per packet. |
| `--attempts 3` | 1–8 foreground connection attempts. |
| `--timeout-ms 10000` | Connect and I/O timeout, 100–60000 ms per operation. |
| `--prefix WX --compact` | Add a label and omit issuer and callsign to save airtime. |

Fast mode is opt-in. A pair of identically corrupted headers could pass before a third burst arrives. Location and test filters always apply. Notification delivery and speech recognition use separate workers. Monitor stderr for queue limits and failed sends.

Try `python3 sim/player.py --fast --timings --realtime` without hardware. For a reproducible benchmark run `python3 sim/latency.py target/release/Meshtastic-SAME-EAS-Alerter --fast` and repeat without --fast. Each run uses a new process, 10 ms audio blocks, one second of initial silence and a TCP loopback device with 100 ms configuration delay. The timer measures from the first header tone to the complete text packet at the TCP endpoint. It excludes the initial silence and radio airtime.

### Areas

See [U.S. counties](../data/us.csv) and [marine zones](../data/marine.csv). A leading zero covers all subdivisions. A trailing 000 covers the whole state or marine area. Unknown codes remain numeric. Marine names come from the [NWS April 2026 coastal and Great Lakes zone file](https://www.weather.gov/gis/MarineZones) with [NWS pseudo-state codes](https://www.weather.gov/marine/nws_dissemination). Refresh with `uv run --with pyshp scripts/locations.py` after reviewing the source date and mapping.

## Speech and routine forecasts

Run `speech/setup small metal` on Apple Silicon or `speech/setup small cpu` for CPU. This builds the receiver and the pinned [WXWhisper beta](https://github.com/RCGV1/WXWhisper) worker and verifies the weights. See [speech setup](../speech/README.md) for model installation and benchmarking. The optional adapter receives signed little-endian 16-bit mono PCM on stdin, the rate in SAME_RATE and writes plain text to stdout. Use a trusted offline executable. No speech weights ship in the source tree.

```sh
python3 sim/player.py --voice speech.raw --transcribe speech/transcribe
```

On the receiver, `--transcribe speech/transcribe` captures accepted alert audio until end-of-message, EOF or 120 seconds. For long recordings use `--voice-seconds 180` (range 10–300). Above 135 seconds the receiver can continue through the decoder’s idle timeout, so a missing end marker can include unrelated audio. With `--timings`, stderr shows the captured duration and recognition time. The header goes out independently. Transcripts are labeled unverified and displayed locally. Explicit `--forward-transcripts` also sends them to the alert's selected channel and configured ntfy topic. This is experimental. Test in simulation first.

Use `--forecast-seconds 30` with transcription for local monitoring of audio between alerts. These timed windows can include station IDs, noise or parts of announcements. They never trigger mesh alerts. Choose windows longer than inference time. Three clips can wait in memory before new clips are dropped with a warning.

### Transcript forwarding

Use `--forward-transcripts --transcript-mode full` or `--forward-transcripts --transcript-mode concise` with a transcriber. Try an archived raw 48 kHz mono signed 16-bit little-endian recording locally first.

```sh
target/release/Meshtastic-SAME-EAS-Alerter --simulate --persistent \
  --transcribe speech/transcribe --forward-transcripts \
  --transcript-mode concise --timings < bulletin.raw
```

The header goes first. By default, follow-ups wait for the final decode. All speech uses ordinary text on the same destinations. Each final part carries the event code, its position and total, and an unverified label. These count toward the configured 40–200 byte budget. Packet spacing defaults to two seconds. Partial previews and routine forecasts stay local.

- **Full** preserves the words, normalizes whitespace and favors sentence breaks. Long sentences split at clauses or words. Very long words may split at a UTF-8 character boundary. Numbering and sentence breaks can increase packet count.
- **Concise** selects up to two complete sentences that fit individually, in their original order. It favors protective instructions, timing, then hazards or locations. A recognized cancellation or expiration takes precedence and is sent alone. If it cannot fit, or no eligible sentence fits, only the header is sent. Smaller byte budgets reduce coverage.

**Send first stable sentence early** is off by default. Add `--persistent --early-transcript` to the forwarding command or use `EARLY_TRANSCRIPT=1` in the service. After detecting voice onset, the receiver checks growing windows from 6 to 30 seconds at two-second intervals. It skips checks under load. Two successive decodes must agree on a relevant sentence with speech after it. The receiver may omit the introductory NWS office phrase to fit the packet. Recognized cancellation language suppresses early forwarding. If no eligible sentence fits, normal final processing continues.

The early packet is labeled `[provisional]`. Two matching passes can still share the same error. Full mode always sends the entire numbered final transcript, so wording may repeat or change. In Concise mode the early packet uses one of the two slots. The remaining slot favors a recognized cancellation or protective action and skips the same excerpt. This is a limit on queued messages, not a delivery guarantee. Later speech may contradict an early message. The receiver cannot retract it.

Selection uses text patterns. Excerpts may miss context or misheard corrections. The local dashboard retains the full final transcript. Forwarded text also goes to a configured ntfy topic.

### Canadian Coast Guard

Canadian support is limited to listening to [Coast Guard continuous marine broadcasts](https://www.canada.ca/en/canadian-coast-guard/corporate/publications/radio-aids-marine-navigation/environment-climate-change-marine-ice-warning-forecast-programs.html). Feed demodulated audio for your local station. This mode bypasses SAME decoding and disables mesh and ntfy output. The experimental model targets English speech.

```sh
target/release/Meshtastic-SAME-EAS-Alerter --coast-guard --forecast-seconds 30 --transcribe speech/transcribe < marine.raw
```

## Raspberry Pi OS simulation

Install QEMU with qemu-system-aarch64, mtools, device-tree-compiler (fdtput), Python 3 and Rust via rustup. Download and verify the [Raspberry Pi OS Lite 64-bit image](https://www.raspberrypi.com/software/operating-systems/), then decompress the .xz file. Allow disk space for a temporary copy.

```sh
rustup target add aarch64-unknown-linux-musl
python3 sim/pi.py /path/to/raspios-trixie-arm64-lite.img
```

Tested with the 2026-12-16 Lite image. The script builds a static ARM64 binary, copies the disk, configures the guest UART, boots the Pi 3B kernel and read-only root filesystem into a minimal shell and checks the simulated marine packet. It bypasses systemd and first-run setup. It uses no guest network or USB passthrough. Other image layouts may require changes to the boot filenames or serial console.

## Upstream changes

This fork checks the original project every Monday and opens a pull request when it has new commits. Nothing is merged automatically. Start a check by hand under **Actions → Upstream changes → Run workflow**. Merge with **Create a merge commit** after the checks pass. This needs **Settings → Actions → General → Allow GitHub Actions to create and approve pull requests**.

## Validation

MeshCore delivery and channel setup are tested against stand-in nodes over TCP and a virtual serial port, not a physical radio. The upstream beta passed 96 automated tests and 436 additional routing cases. Two of ten archived broadcasts yielded no recognizable start header. Physical SDRs, sustained Pi performance and end-to-end delivery over radio still need field validation.

After `cargo build --release --locked`, run `python3 tests/alert_matrix.py` to verify phone policies with generated audio.

These captures show channel messages in a debug build of the [Meshtastic Apple client](https://github.com/meshtastic/Meshtastic-Apple) with a simulated radio. No over-the-air transmission or phone notification was tested.

<p>
  <img src="../images/ios-alerts.png" width="42%" alt="Meshtastic on iOS showing a tornado watch and three warnings">
  &nbsp;
  <img src="../images/ios-tests.png" width="42%" alt="Meshtastic on iOS showing two weekly tests, one split across two messages">
</p>

## Development

Run `just check` or see [.github/workflows/check.yml](../.github/workflows/check.yml) for individual commands. Tests require Python 3 and curl. A loopback test emulates the radio config exchange, decodes a broadcast and checks the ntfy POST. Use `cargo audit` for RustSec dependency advisories.

The receiver lives in src/audio.rs, routing in src/alert.rs, the shared radio interface in src/radio.rs, Meshtastic framing in src/mesh.rs, MeshCore framing in src/meshcore.rs, fast matching in src/fast.rs, settings in src/config.rs and delivery workers in src/delivery.rs. src/main.rs coordinates the pipeline.

![Example alert](../images/Flood.jpg)

This project is independent of Meshtastic LLC. Meshtastic® is its registered trademark. See [LICENSE](../LICENSE). For project support contact RCGV_ on Discord or Benjaminfaer@gmail.com.

## Geographic routing and delivery

For example, send Santa Clara to channel 2 and Santa Cruz to channel 3. Let only channel 2 use urgent phone notifications for critical events.

```sh
ROUTES=006085=2,006087=3
CHANNEL_POLICY=2=critical,3=off
MESSAGE_TEMPLATE="{code} {area} until {until}"
```

The equivalent CLI options are `--route`, `--channel-policy` and `--template`. Omit the template to keep the standard format. It must contain {area} and either {event} or {code}. Optional placeholders are {issuer}, {station} and {until} (UTC purge time or unknown). Turn COMPACT off when using a template. PACKET_BYTES sets the UTF-8 payload budget from 40 to 200.

- LOCATIONS filters before routing. Routes support state, county and subdivision overlap. An alert goes once to each matching channel, with its full list of affected areas. An unmatched alert goes to ALERT_CHANNEL. Nationwide alerts use that channel and all configured destinations. Tests bypass geographic routes and require an explicit CLI test channel.
- Each destination inherits ALERT_APP unless overridden. The first packet can trigger a phone alert on each eligible channel. Subscribing to several channels can produce several notifications. Local speech and ntfy are dispatched once.
- Current critical headers get the next available packet slot, even when phone notifications are off. A write or connection attempt already in progress cannot be interrupted. Packet spacing still applies. Expired queued items are dropped. Historical input is usable for offline replay.
- Set TRACK_DELIVERY=1 or `--track-delivery` for TCP. The journal correlates packet IDs with local writes, radio queue reports, routing acknowledgments, rejection and timeout. A broadcast ACK can mean a rebroadcast was heard. There is no separate proof of RF transmission or receipt by any particular phone. Uncertain writes are never automatically retried.
- When local telemetry reports channel utilization at or above BUSY_PERCENT (40 by default), or the radio reports a full queue, tests and forwarded transcripts wait up to DEFER_SECONDS (15 by default). Set 0 to disable deferral. Real headers bypass this delay. Utilization expires after 90 seconds and full-queue reports after five seconds.
- Use one STATE_FILE per receiver. The service stores active first-packet writes across restarts. The key includes channel, originator, event, issuance, duration and sorted areas, ignoring the relaying station. Distinct warnings with identical fields can merge. Explicit tracked queue rejection clears the entry. An interrupted multipart message may be incomplete. The CLI uses memory unless given `--state-file`. Simulation uses a separate .sim file.

List unexpired writes by channel with seconds remaining. This reads stored header validity only. It cannot detect a spoken cancellation.

```sh
sudo /opt/same-alerter/current/Meshtastic-SAME-EAS-Alerter --active --state-file /var/lib/same-alerter/active
```

## Receiver health

For guided installation run `sudo ./setup wizard` on a fresh Pi. Select a frequency, channel, optional area list and speech model. A fixed station is preferred when you know its coverage. FREQUENCY_HZ=auto runs a single [rtl_power sweep](https://manpages.debian.org/bookworm/rtl-sdr/rtl_power.1.en.html) on startup. It ranks all seven channels by mean in-band power relative to adjacent bins and requires more than 3 dB contrast. It does not verify station identity, coverage or intelligibility. No station is selected on a failed scan. Set a fixed frequency if interference or weak reception makes the selection unreliable.

The managed service reopens only the stalled input after WATCHDOG_SECONDS (30 seconds by default). For a direct stdin pipeline, `--watchdog-seconds` exits on missing PCM so a supervisor can restart the pipeline. Silent PCM still counts as input. HEALTH_SECONDS or `--health-seconds` logs audio RMS in dBFS, clipping percentage, detected bursts and decoded headers per audio interval. The service defaults to 60 seconds. Use `journalctl -fu same-alerter` to check these figures. They measure demodulated audio, not antenna signal strength.

## Web dashboard

A system installed with `./install.sh` already has the dashboard. For a release download on 64-bit Pi OS, unpack the full bundle. On a managed installation, unpack the update and run `sudo ./setup update` first. In the extracted SAME-Pi directory, run this command.

```sh
sudo ./setup start
```

On a new installation this selects the first private IPv4 address, falling back to localhost when offline. It enables startup at boot. Repeat the command to start an installed service and show the existing web address and pairing code without restarting it. A previously configured CLI installation stays in CLI mode. Use `sudo ./setup web 192.168.1.42` with your Pi’s address to switch modes or change the listener. That administrative command restarts the service and rotates the certificate and code.

Open the printed HTTPS URL on your phone on the same network. The certificate is self-signed. Compare its SHA-256 fingerprint with the terminal before entering the pairing code. Keep the code private. Each browser pairs separately for up to 12 hours. Reserve the address on your router. Rerun the web command to change address, renew the one-year certificate or rotate the code. Do not forward this port to the internet.

On first setup, choose the station, areas, speech and recording preferences. Leave mesh output disabled to check reception. Enabling delivery requires confirmation. The default phone alert policy is critical only. The external audio demo locks the input and disables radio delivery.

Press Play for live audio. Edit speech opens the speech settings directly. A running draft updates every two seconds by default and can change as more audio arrives. Routine speech uses six-second windows. Increase the window for more context or disable drafts to reduce CPU use. Drafts stay out of history and mesh delivery. Speech never determines an alert.

Use Settings to jump to a category or search by label or variable name. Edits survive tab changes within the page. Select Save. The receiver keeps listening while waiting for any current alert, speech, queued packet writes and recording to finish. The latest saved settings replace any pending edit. Ordinary changes apply in place. Model and precision changes reload the speech worker. Changing a device or retuning reopens only that input when idle. Changing a scanner label leaves audio running. Wait for “Saved and active” before relying on a new channel or delivery policy. This scheduling applies to dashboard saves. Manual service restarts and software upgrades still interrupt work. Settings persist in /var/lib/same-alerter/settings.json across updates. The listener, credentials in /etc/same-alerter-web, executable paths and storage paths stay under local administration. The service environment supplies initial defaults. Check service output with `sudo journalctl -u same-alerter -f`.

### Operation without a browser

After initial setup, the receiver starts from the saved profile independently of the HTTPS process. A failed listener or missing certificate only disables web access. The supervisor retries the listener. Pair again after a web process restart. If the monitor falls behind, its bounded queue can discard display updates. Check the service log for receiver activity. A fresh installation waits for its first saved profile. An invalid file on a cold start requires local repair. Keep a backup of settings.json.

Audio streams to the browser only during playback. The live view normally requests waveform peaks and new events. A hidden tab pauses polling when playback is off. The page has no external script, font or CDN dependencies.

For a separate read-only monitor, use `--dashboard 8787` on the CLI and open http://127.0.0.1:8787 on that computer. This mode has no setup controls.
