#!/usr/bin/env bash
# Build and install the receiver on Debian, Raspberry Pi OS, Raspbian or DietPi.
# Run it again after git pull to update. Settings and recordings are kept.
set -euo pipefail
cd -- "$(dirname -- "$0")"

usage() {
    cat <<'TEXT'
Usage: ./install.sh [rtl|alsa|soapy] [--speech off|small|medium|both] [--build-only]

  rtl            RTL-SDR receiver (default)
  alsa           Scanner or radio on a sound card input
  soapy          SoapySDR receiver. Install rx_fm and its driver first
  --speech       Local speech recognition. Off unless chosen, or kept on update.
                 Needs a 64-bit system, 2 GB of memory and 6 GB of disk
  --build-only   Make the bundle in target/bundle without installing it
TEXT
}
die() { echo "$*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }

backend=
speech=
install=1
while (( $# )); do
    case $1 in
        rtl|alsa|soapy) backend=$1 ;;
        --speech) speech=${2:-}; shift ;;
        --speech=*) speech=${1#*=} ;;
        --build-only) install=0 ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
    shift || break
done

[[ $(uname -s) == Linux ]] && command -v apt-get >/dev/null ||
    die "This installer needs Debian, Raspberry Pi OS, Raspbian or DietPi."
. /etc/os-release
# Ask dpkg, not the kernel. A 32-bit Raspberry Pi OS often runs a 64-bit kernel.
arch=$(dpkg --print-architecture)
case $arch in
    amd64) triple=x86_64-unknown-linux-gnu ;;
    arm64) triple=aarch64-unknown-linux-gnu ;;
    armhf)
        triple=armv7-unknown-linux-gnueabihf
        # Raspbian also covers the ARMv6 Pi 1 and Pi Zero, unlike Debian.
        if [[ ${ID:-} == raspbian ]]; then triple=arm-unknown-linux-gnueabihf; fi ;;
    *) die "No support for $arch systems. Use amd64, arm64 or armhf." ;;
esac

current=/opt/same-alerter/current
# An update keeps the input chosen in the dashboard.
if [[ -z $backend && ! -e $current ]]; then backend=rtl; fi
if [[ -z $speech ]]; then
    speech=off
    if [[ -d $current/models/small && -d $current/models/medium ]]; then speech=both
    elif [[ -d $current/models/small ]]; then speech=small
    elif [[ -d $current/models/medium ]]; then speech=medium; fi
fi
case $speech in
    off) ;;
    small|medium|both) [[ $arch != armhf ]] || die "Speech needs a 64-bit system. Use --speech off." ;;
    *) die "Choose --speech off, small, medium or both" ;;
esac
if (( install )) && [[ ! -d /run/systemd/system ]]; then die "systemd is not running. Use --build-only here."; fi

# Administrative steps use sudo. The build runs as whoever owns the checkout.
if (( EUID == 0 )); then
    root() { "$@"; }
    owner=$(stat -c %U .)
    if [[ $owner == root || $owner == UNKNOWN ]]; then user() { "$@"; }
    else
        home=$(getent passwd "$owner" | cut -d: -f6)
        user() { runuser -u "$owner" -- env HOME="$home" "$@"; }
    fi
else
    command -v sudo >/dev/null || die "Run this as root, or install sudo."
    root() { sudo "$@"; }
    user() { "$@"; }
fi

warning() {
    cat <<'TEXT'

WARNING: Experimental software for testing and hobby use. Do not rely on it for safety.
It can miss, delay or garble alerts, or send wrong ones, without telling you.
Always keep an official source of warnings, such as a certified weather radio.
There is no warranty, and you use it at your own risk. See README.md and LICENSE.
TEXT
}
warning

step "Checking space"
user mkdir -p target/tmp
need=3
if [[ $speech != off ]]; then need=8; fi
free=$(( $(df -Pk target | awk 'NR==2{print $4}') / 1048576 ))
# Later runs reuse most of what the first one downloaded and built.
if [[ ! -x target/release/Meshtastic-SAME-EAS-Alerter ]] && (( free < need )); then
    die "Building needs about $need GB free here. $free GB is available."
fi
memory=$(( $(awk '/^(MemAvailable|SwapFree):/{n+=$2} END{print n}' /proc/meminfo) / 1024 ))
echo "$PRETTY_NAME, $arch, $memory MB of memory and swap, $free GB of disk"
if (( memory < 700 )); then
    echo "Memory is low. If the build stops with 'Killed', add swap and run this again." >&2
fi

step "Installing system packages"
packages=(ca-certificates curl gcc libc6-dev openssl iproute2)
case $backend in
    alsa) packages+=(alsa-utils) ;;
    soapy) packages+=(soapysdr-tools) ;;
    rtl) packages+=(rtl-sdr) ;;
esac
if [[ $speech != off ]]; then packages+=(g++ git python3); fi
missing=()
for package in "${packages[@]}"; do
    dpkg-query -W -f='${Status}' "$package" 2>/dev/null | grep -q '^install ok installed' || missing+=("$package")
done
if (( ${#missing[@]} )); then
    root apt-get update
    root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "${missing[@]}"
fi

# Debian's own Rust is too old. This copy stays inside target, away from any other.
step "Preparing Rust"
tools=$PWD/target/toolchain
# DietPi and others keep /tmp in memory, so large temporary files go here instead.
build=(env "TMPDIR=$PWD/target/tmp" "RUSTUP_HOME=$tools/rustup" "CARGO_HOME=$tools/cargo"
       "PATH=$tools/cargo/bin:$PATH" "CARGO_BUILD_JOBS=$(( memory / 700 > $(nproc) ? $(nproc) : memory / 700 > 1 ? memory / 700 : 1 ))")
if [[ ! -x $tools/cargo/bin/cargo ]]; then
    url=https://static.rust-lang.org/rustup/dist/$triple/rustup-init
    user curl -fsSL --proto '=https' --retry 3 -o target/tmp/rustup-init "$url"
    sum=$(curl -fsSL --proto '=https' --retry 3 "$url.sha256" | cut -d' ' -f1)
    echo "$sum  target/tmp/rustup-init" | sha256sum --quiet -c -
    chmod +x target/tmp/rustup-init
    user "${build[@]}" target/tmp/rustup-init -y --quiet --profile minimal --no-modify-path --default-host "$triple"
    rm -f target/tmp/rustup-init
fi

step "Building. The first time can take an hour or more on a small board"
if [[ $speech == off ]]; then user "${build[@]}" cargo build --release --locked
else user "${build[@]}" speech/setup "$speech" cpu; fi

step "Packaging"
rm -rf target/bundle
user scripts/package-pi.sh target/release target/bundle "$speech"
if (( ! install )); then echo "Bundle ready in $PWD/target/bundle"; exit 0; fi

cd target/bundle
if [[ -e $current ]]; then
    step "Updating"
    root env SAME_SETUP_WEB=1 ./setup update
else
    step "Installing"
fi
root ./setup start "${backend:-rtl}"
warning
rm -rf ../bundle
if [[ $speech != off ]]; then echo "Choose the speech model under Settings, Speech."; fi
