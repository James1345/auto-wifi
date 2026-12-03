# auto-wifi

Watches the network. If no ethernet or Wi-Fi connection exists for 30s (at boot or later), starts a hotspot
`Pi-Setup-XXXX` (XXXX = end of the Pi's Wi-Fi MAC) with a captive sign-in page for picking a Wi-Fi network.
The hotspot goes away as soon as any network is up (including ethernet). While the portal sits unused, it retries
saved networks every 5 minutes. Needs Raspberry Pi OS Bookworm+ (NetworkManager) and the Wi-Fi country set
(`sudo raspi-config` > Localisation > WLAN Country).

Options:
- `--timeout SECS`: offline time before the hotspot starts (default 30)
- `--ssid NAME`: hotspot name (default `Pi-Setup-XXXX`)
- `--password PW`: make the hotspot WPA2 (8-63 chars); open if omitted
- `--callback SCRIPT`: run as `SCRIPT HOTSPOT|CONNECTING|CONNECTED` on each state change (same states as Comitup).
  `--install` defaults this to `/usr/local/lib/auto-wifi/led.sh` ([led.sh](led.sh)), which shows the state on the
  green activity LED: slow blink = hotspot, fast blink = connecting, normal = connected.
  A custom callback replaces it; call `/usr/local/lib/auto-wifi/led.sh "$1"` from yours to keep the LED.

mDNS: while the hotspot is up, the Pi also answers to `pi-setup.local` (or the `--ssid` name lowercased, e.g.
`my-robot.local`), so the setup page is at `http://pi-setup.local`. On a normal network use the usual
`<hostname>.local` from avahi.

Example callback:

    #!/bin/sh
    # $1 is HOTSPOT, CONNECTING or CONNECTED
    logger "wifi state: $1"

## Install with apt
    sudo curl -fsSLo /usr/share/keyrings/auto-wifi.gpg https://james1345.github.io/auto-wifi/auto-wifi.gpg
    echo "deb [signed-by=/usr/share/keyrings/auto-wifi.gpg] https://james1345.github.io/auto-wifi ./" | sudo tee /etc/apt/sources.list.d/auto-wifi.list
    sudo apt update && sudo apt install auto-wifi

Then set options as below. Upgrades come with `sudo apt upgrade`.

## Releasing
Bump `version` in Cargo.toml, commit, then `git tag v0.1.0 && git push origin v0.1.0` (same version). The release
workflow builds both .debs, attaches them to a GitHub Release and publishes the signed apt repo to GitHub Pages.

One-time setup:
1. Make a signing key with no passphrase and copy the private half:
   `gpg --batch --passphrase '' --quick-gen-key "auto-wifi apt repo <james1345@googlemail.com>" ed25519 sign never`, then
   `gpg --armor --export-secret-keys "auto-wifi apt repo" | pbcopy`
2. Repo Settings > Secrets and variables > Actions: add secret `APT_GPG_PRIVATE_KEY` with that.
3. Settings > Pages: Source "GitHub Actions".
4. Settings > Environments > github-pages > Deployment branches and tags: add tag rule `v*` (by default only `main` may
   deploy, so tag runs fail).

Keep a backup of the key: losing it means every user has to fetch a new `auto-wifi.gpg`.

## Debian package
    cargo install cargo-deb
    cargo deb --target aarch64-unknown-linux-musl          # arm64; 32-bit Pi OS (armhf): arm-unknown-linux-musleabihf
    scp target/debian/auto-wifi_*_arm64.deb pi@raspberrypi.local:
    ssh pi@raspberrypi.local 'sudo apt install ./auto-wifi_*.deb'

Pi OS armhf is ARMv6, so build 32-bit packages with the `arm-` target, not `armv7-`, or they won't run on a Pi Zero/1.
Options live in `/etc/default/auto-wifi` (`AUTO_WIFI_OPTS`); edit it and `sudo systemctl restart auto-wifi`.
The service is enabled on install with an open hotspot until you set `--password` there.
If you used `--install` before, remove `/etc/systemd/system/auto-wifi.service` and `/usr/local/bin/auto-wifi` first,
or they override the package.

## Install without apt (single binary)
On the Pi:

    curl -fsSLo auto-wifi https://james1345.github.io/auto-wifi/auto-wifi-$(dpkg --print-architecture)
    chmod +x auto-wifi && ./auto-wifi --install --password 8to63chars   # plus any other options

Also attached to each GitHub Release. See Install below for what `--install` does.

## Quick install from source
    ./install.sh pi@raspberrypi.local --password 8to63chars   # plus any other options

Detects the Pi's architecture, builds, copies it over and runs `--install`, asking for ssh/sudo passwords as needed.

## Build (static single file)
    cargo build --release --target aarch64-unknown-linux-musl    # 64-bit Pi OS
    # 32-bit: armv7-unknown-linux-musleabihf (Pi 2/3/4), arm-unknown-linux-musleabihf (Pi Zero/1); rustup target add it first

## Install
    scp target/aarch64-unknown-linux-musl/release/auto-wifi pi@raspberrypi.local:
    ssh -t pi@raspberrypi.local ./auto-wifi --install --password 8to63chars   # plus any other options

`--install` copies the binary to `/usr/local/bin`, writes `/etc/systemd/system/auto-wifi.service` with the given
options, then enables and starts it. It asks for sudo itself if needed. Run it again to change options or upgrade.

Logs: `journalctl -u auto-wifi`
