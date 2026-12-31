# Changelog

## Unreleased · December 2026

Changes made in the [Mesh-SAME-EAS-Alerter](https://github.com/iamamemario/Mesh-SAME-EAS-Alerter) fork. Entries for v0.9.0-beta.2 and earlier are from the original project.

### Installation

- `./install.sh` builds, installs and updates on Debian, Raspberry Pi OS, Raspbian and DietPi. It supports 64-bit PCs, and 32-bit and 64-bit ARM.
- The installer and the first setup page show a short safety warning.
- Speech recognition is now an optional part of a bundle. The dashboard refuses a speech model that is not installed.
- On a system with several networks, the dashboard uses the address on the default route.

### MeshCore

- Send alerts over Meshtastic, MeshCore or both. Connect a MeshCore companion node by USB or TCP. Existing installations stay on Meshtastic until changed.
- Choose several channels for alerts and for tests on each network. **Critical alerts** can use separate channels.
- Load channel names from either node in the dashboard, or add a channel to the node there.
- Meshtastic can now use USB from the dashboard and service, not only TCP.
- Each radio sends independently. A disconnected radio no longer holds up other output.
- Fix first setup, where **Start receiver** failed in the browser before saving.

Tested against stand-in nodes. Physical MeshCore radios still need validation.

## v0.9.0-beta.2

### Earlier speech over Meshtastic

- Enable **Send first stable sentence early** under **Settings → Speech** alongside transcript forwarding. Two successive decodes must agree on a complete, relevant sentence before the receiver queues one provisional text. Both options start off.
- Choose **Full** for numbered, sentence-aware packets or **Concise** for up to two excerpts, including any early message. Full mode preserves the complete final transcript, so an early sentence may repeat or change.
- The SAME header goes first. All speech uses ordinary text and stays independent of phone alert decisions. The dashboard retains the full transcript.
- Align alert audio with the decoder sample clock so different input block sizes produce consistent captures. Release the settings hold at alert end even when speech is disabled.

Speech can mishear places, times and cancellations. Test with archived recordings before enabling forwarding. Physical Pi performance and over-the-air delivery still need validation.

[Compare with beta 1](https://github.com/RCGV1/Meshtastic-SAME-EAS-Alerter/compare/v0.9.0-beta.1...v0.9.0-beta.2)

## v0.9.0-beta.1

Hardware testing prerelease for 64-bit Raspberry Pi OS. The stable v0.8.0 release remains available.

### Receive and deliver

- The Rust receiver decodes SAME audio and builds native Meshtastic protobuf packets. Connect through meshtasticd, TCP or USB serial.
- Monitor two stations using separate RTL-SDR, experimental SoapySDR or ALSA scanner inputs. Both decode continuously with independent watchdogs and shared duplicate suppression.
- Route by SAME area, choose channel-specific phone policies and prioritize urgent headers over follow-up fragments. Fast mode can act on a matching pair of headers.
- The dashboard starts in receive-only mode. Critical-only phone alerts are the default when delivery is enabled. Tests, transcripts and continuation packets never use the urgent port.

### Operate

- Pair a phone over HTTPS for first setup, live audio, header and packet activity, settings and recordings. The receiver runs independently of the web process.
- Save settings without restarting the service. Retuning waits for active work and reopens only the affected input. Missing end markers have a bounded hold.
- Run the pinned WXWhisper Rust worker locally with Small or Medium. Provisional captions yield to outstanding work. Recording and retention are optional.
- Install, update or roll back the managed Pi service. The update package reuses matching model weights.

### Upgrade and limitations

Use the full installer for new systems and standalone v0.8.0 installations. Review the [receiver options](docs/receiver.md) before reusing older scripts. Existing managed Pi installations can follow the [update guide](etc/pi/README.md#update-and-rollback).

The Pi package includes [WXWhisper v0.1.0-beta.1](https://github.com/RCGV1/WXWhisper/tree/bbb26cbc856b9200d3dd981cb962c3a7db0ae7c2). Experimental Mac speech builds are excluded. Speech can mishear measurements and cancellations. Sustained overload can drop captions.

The release build passed 96 automated tests plus 436 routing cases. The ARM64 guest checked setup, update integrity, rollback and two simultaneous recorded alerts using stand-in drivers. Physical receiver compatibility, sustained performance on a Pi and radio delivery remain unverified. Use another official warning source.

[Compare with v0.8.0](https://github.com/RCGV1/Meshtastic-SAME-EAS-Alerter/compare/v0.8.0...v0.9.0-beta.1)
