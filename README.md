# Meshtastic and MeshCore SAME EAS Alerter

Listens to NOAA Weather Radio and sends weather and emergency alerts for your area to your **Meshtastic** or **MeshCore** mesh, or both. It works without internet once installed, and you set it up from a web page.

> [!WARNING]
> **Experimental software, intended for testing and hobby use. Do not rely on it for safety.**
>
> - It can miss, delay, repeat or garble alerts, or send wrong ones, without telling you.
> - Never use it as your only or main source of warnings, or to protect life or property. Keep a certified weather radio, Wireless Emergency Alerts on your phone, or another official source.
> - It is not an official alerting service, and is not approved by or connected with NOAA, the National Weather Service, FEMA or the FCC.
> - MeshCore support has only been tested with an emulated node, not a real radio.
>
> There is **no warranty**, and you use it at your own risk. See [Disclaimer](#disclaimer).

<p>
  <img src="images/mesh-setup.png" width="44%" alt="Setup page with both networks and channels read from each node">
  &nbsp;
  <img src="images/critical-channels.png" width="50%" alt="Critical alerts with their own channels on each network">
</p>

## What you need

- **A computer** running Debian 12 or 13, Raspberry Pi OS or DietPi. Any Raspberry Pi or 64-bit PC, with 3 GB of free disk.
- **A radio receiver:** an RTL-SDR USB stick with an antenna, or a weather radio or scanner plugged into a sound card.
- **A mesh node** connected by USB or your network. A MeshCore node needs *companion* firmware for USB or WiFi. Bluetooth-only, repeater and room server firmware will not work.

## Install

Run these one at a time.

```sh
sudo apt update && sudo apt install -y git
```

```sh
git clone https://github.com/iamamemario/Mesh-SAME-EAS-Alerter.git && cd Mesh-SAME-EAS-Alerter
```

```sh
./install.sh
```

Using a sound card instead of an RTL-SDR? Run `./install.sh alsa` as the last step.

This takes a few minutes on a PC and can take an hour or more on a small Pi. When it finishes, it prints a web address and a pairing code. The alerter then starts by itself at every boot.

## Set up

1. **Open the printed address** on a phone or computer on the same network. Your browser will warn about the certificate, which is expected. Check that its fingerprint matches the one in the terminal, then enter the pairing code.
2. **Choose your station and areas.** Pick your local [NOAA station](https://www.weather.gov/nwr/station_listing), or leave it on automatic. Enter the six-digit [codes for your counties](data/us.csv), such as `006085,006087`. Blank means everywhere.
3. **Leave Mesh output on Receive only** and press **Start receiver**. Press play on the Monitor page and check that you hear the station clearly.
4. **Connect your mesh.** Under **Settings → Delivery**, choose Meshtastic, MeshCore or both. Open that network's page, choose USB or TCP, then press **Load channels from node**.
5. **Choose channels.** Select as many as you like.
   - **Alert channels** get the alerts for your areas.
   - **Test channels** get the weekly tests. Pick a private one to check that everything works.
   - **Critical alerts**, a separate settings page, sends tornado, severe thunderstorm, flash flood and similar warnings to channels of their own *instead of* the usual ones. Leave it empty to use the usual channels.
6. **Go live.** Under **Settings → Delivery**, set **Mesh output** to **Send alerts** and save. Wait for the next weekly test to arrive on your test channel.

**Need a new channel?** Open **Add a channel to the node** on the network's page. Leave the key blank to create a private channel, and copy the key when it appears because it is shown only once. On MeshCore, a name starting with `#` makes a public channel.

## Everyday use

| To | Do this |
|---|---|
| Listen live and see alerts | Open the web address |
| Find the address and pairing code again | `sudo etc/pi/setup start` |
| See what it is doing | `journalctl -fu same-alerter` |
| Stop it | `sudo systemctl stop same-alerter` |
| Start it | `sudo systemctl start same-alerter` |
| Update, keeping your settings | `git pull && ./install.sh` |
| Go back to the previous version | `sudo etc/pi/setup rollback` |
| Add speech-to-text (64-bit, 2 GB memory, 8 GB disk) | `./install.sh --speech small` |

Run the commands that start with `./`, `etc/` or `git` from the `Mesh-SAME-EAS-Alerter` folder.

## If something is wrong

| Problem | Try this |
|---|---|
| The build stops with `Killed` | The system ran out of memory. Add swap and run `./install.sh` again. |
| `No supported devices found` | Unplug the RTL-SDR and plug it back in, and close other programs that use it. An RTL-SDR Blog V4 needs Debian 13 or a system based on it. |
| Static or a weak station | Move the antenna near a window and choose your station instead of automatic. |
| MeshCore radio unavailable | Check for USB or WiFi companion firmware. Over WiFi, close the MeshCore app, because the node allows one connection at a time. |
| More than one USB device | Enter each radio's port, such as `/dev/serial/by-id/...`. List them with `ls /dev/serial/by-id/`. |
| No alerts arrive | Check that **Mesh output** is on **Send alerts**, that your area codes are right, and that `timedatectl` shows the correct time. |
| The web page no longer opens | The computer's address may have changed. Run `sudo etc/pi/setup web NEW_ADDRESS`, and reserve the address on your router. |

Keep the web page and your mesh node off the public internet.

## More detail

- [Installation notes](etc/pi/README.md): supported systems, DietPi, two receivers, updates
- [Receiver reference](docs/receiver.md): MeshCore, phone notifications, area routes, command line, testing without a radio
- [Speech recognition](speech/README.md) · [Changelog](CHANGELOG.md)

## Disclaimer

This software is provided "as is", without warranty of any kind, express or implied, including fitness for a particular purpose. To the extent permitted by applicable law, the authors, contributors and copyright holders are not liable for any damages arising from its use or from being unable to use it. That includes missed, late, false or incorrect alerts, injury, loss of life, property damage and loss of data.

You are responsible for how you use it, including following the radio rules where you live, getting permission before sending alerts to a shared channel, and making sure nobody mistakes a test or replayed recording for a real warning. In an emergency, follow official instructions.

Sections 15 and 16 of the [license](LICENSE) contain the full warranty disclaimer and limitation of liability. This section explains them and adds no restrictions to the rights the license gives you.

## License

Released under the [GNU General Public License, version 3](LICENSE).

**Modified version.** This is a fork of [RCGV1/Meshtastic-SAME-EAS-Alerter](https://github.com/RCGV1/Meshtastic-SAME-EAS-Alerter) by Benjamin Faershtein and contributors. It was modified by iamamemario starting in December 2026 to add MeshCore, critical alert channels, channel setup from the web page and a new installer. See the [changelog](CHANGELOG.md) and commit history for details. The original project's downloads do not include these changes, and its author is not responsible for them.

Independent project. Meshtastic® is a registered trademark of Meshtastic LLC. MeshCore is a separate project. NOAA and the National Weather Service do not endorse this software.
