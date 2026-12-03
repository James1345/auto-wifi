# auto-wifi

auto-wifi lets you connect a Raspberry Pi to Wi-Fi without a screen, keyboard or cable.

If the Pi has no network connection (Wi-Fi or ethernet) for 30 seconds, auto-wifi starts its own Wi-Fi hotspot
called `Pi-Setup-XXXX` (`XXXX` is the end of the Pi's Wi-Fi MAC address). Join that hotspot from your phone or
laptop and a sign-in page opens where you pick your Wi-Fi network and enter its password. Once the Pi is online,
the hotspot turns off.

It keeps watching after boot too: if the Pi loses its connection later, the hotspot comes back. While the hotspot
is up and nobody is using it, the Pi retries its saved networks every 5 minutes.

## Before you start

You need:

- A Raspberry Pi running **Raspberry Pi OS Bookworm or newer** (it uses NetworkManager, which older versions lack).
- The **Wi-Fi country** set. Run `sudo raspi-config` and choose *Localisation Options* > *WLAN Country*.
  Without this, the Pi's Wi-Fi stays off.
- A way to run commands on the Pi for the install (ssh or a keyboard and screen).

## Installation

Pick **one** method. Option 1 suits most people.

### Option 1: apt (recommended)

Run these three commands on the Pi:

    sudo curl -fsSLo /usr/share/keyrings/auto-wifi.gpg https://james1345.github.io/auto-wifi/auto-wifi.gpg
    echo "deb [signed-by=/usr/share/keyrings/auto-wifi.gpg] https://james1345.github.io/auto-wifi ./" | sudo tee /etc/apt/sources.list.d/auto-wifi.list
    sudo apt update && sudo apt install auto-wifi

They add the auto-wifi package source, then install the package. auto-wifi starts straight away and on every boot.

- **Set a hotspot password.** Out of the box the hotspot is open (no password). See [Configuration](#configuration).
- **Updates** arrive with your normal `sudo apt update && sudo apt upgrade`.
- **Uninstall** with `sudo apt remove auto-wifi`.

If you used Option 2 or 3 before, first delete `/etc/systemd/system/auto-wifi.service` and
`/usr/local/bin/auto-wifi`, or they will override the package.

### Option 2: single file download (no apt)

Run these on the Pi. Replace `8to63chars` with a hotspot password of 8 to 63 characters:

    curl -fsSLo auto-wifi https://james1345.github.io/auto-wifi/auto-wifi-$(dpkg --print-architecture)
    chmod +x auto-wifi
    ./auto-wifi --install --password 8to63chars

The first line downloads the right file for your Pi (64-bit or 32-bit). The files are also attached to each
[GitHub Release](https://github.com/james1345/auto-wifi/releases).

`--install` copies the program to `/usr/local/bin`, sets it up to start on every boot, and starts it now. It asks
for your sudo password if needed. You can add any [option](#options) after `--install`.

To change options or update, download the new file and run `./auto-wifi --install ...` again.

### Option 3: build from source

For developers who have [Rust](https://rustup.rs) installed on their own computer. From a copy of this repository,
run this **on your computer** (not the Pi), replacing `pi@raspberrypi.local` with your Pi's ssh address:

    ./install.sh pi@raspberrypi.local --password 8to63chars

This checks whether the Pi is 64-bit or 32-bit, builds auto-wifi for it, copies it over and runs `--install` there.
It asks for your ssh and sudo passwords if needed. You can add any [option](#options) at the end.

## Using it

1. Power on the Pi somewhere without a known network, and wait about 30 seconds.
2. On your phone or laptop, join the Wi-Fi network `Pi-Setup-XXXX`.
3. A sign-in page should open by itself. If it doesn't, go to `http://pi-setup.local` in a browser.
   (If you changed the hotspot name with `--ssid`, use that name in lower case instead, e.g. `http://my-robot.local`.)
4. Pick your Wi-Fi network and enter its password. The hotspot disappears and the Pi joins your network.

Once the Pi is on your network, reach it as usual at `<hostname>.local`, e.g. `ssh pi@raspberrypi.local`.

**Status light:** the Pi's green activity LED shows what auto-wifi is doing:

| LED           | Meaning                          |
|---------------|----------------------------------|
| Slow blink    | Hotspot is on, waiting for setup |
| Fast blink    | Connecting to Wi-Fi              |
| Normal        | Connected                        |

**Logs:** `journalctl -u auto-wifi`

## Configuration

### Options

| Option              | What it does                                                                       | Default         |
|---------------------|------------------------------------------------------------------------------------|-----------------|
| `--timeout SECS`    | How long the Pi must be offline before the hotspot starts                          | `30`            |
| `--ssid NAME`       | Hotspot name                                                                       | `Pi-Setup-XXXX` |
| `--password PW`     | Hotspot password (8 to 63 characters, WPA2)                                        | none (open)     |
| `--callback SCRIPT` | Script to run on each state change (see [Callback scripts](#callback-scripts))     | LED script      |

### Changing options

- **Installed with apt (Option 1):** edit `/etc/default/auto-wifi` with
  `sudo nano /etc/default/auto-wifi`, change the `AUTO_WIFI_OPTS` line, then run `sudo systemctl restart auto-wifi`.
  For example:

      AUTO_WIFI_OPTS="--ssid 'My Robot' --password 8to63chars --callback /usr/lib/auto-wifi/led.sh"

  Put quotes around values that contain spaces. Keep the `--callback` part if you want the LED status light.

- **Installed with Option 2 or 3:** run `--install` again with the new options, e.g.
  `./auto-wifi --install --ssid 'My Robot' --password 8to63chars`.

### Callback scripts

auto-wifi runs the callback script as `SCRIPT STATE` every time its state changes. `STATE` is one of `HOTSPOT`,
`CONNECTING` or `CONNECTED` (the same states as Comitup). For example:

    #!/bin/sh
    # $1 is HOTSPOT, CONNECTING or CONNECTED
    logger "wifi state: $1"

By default the callback is [led.sh](led.sh), which drives the status light. Setting your own callback replaces it.
To keep the LED working, call `led.sh` from your script with `"$1"`:

- apt install: `/usr/lib/auto-wifi/led.sh "$1"`
- Option 2 or 3: `/usr/local/lib/auto-wifi/led.sh "$1"`

## Development

### Building by hand

    cargo build --release --target aarch64-unknown-linux-musl    # 64-bit Pi OS

For 32-bit Pi OS, use `armv7-unknown-linux-musleabihf` (Pi 2/3/4) or `arm-unknown-linux-musleabihf`
(Pi Zero/1). Run `rustup target add <target>` first. The result is a single static file; copy it to the Pi and
run `./auto-wifi --install` as in Option 2.

### Building the Debian package

    cargo install cargo-deb
    cargo deb --target aarch64-unknown-linux-musl          # arm64; for 32-bit (armhf) use arm-unknown-linux-musleabihf
    scp target/debian/auto-wifi_*_arm64.deb pi@raspberrypi.local:
    ssh pi@raspberrypi.local 'sudo apt install ./auto-wifi_*.deb'

Build 32-bit packages with the `arm-` target, not `armv7-`: Pi OS armhf is ARMv6, so `armv7-` builds won't run on
a Pi Zero/1.

### Releasing

Bump `version` in Cargo.toml, commit, then tag and push with the same version, e.g.
`git tag v0.1.0 && git push origin v0.1.0`. The release workflow builds both .debs, attaches them to a GitHub
Release and publishes the signed apt repo to GitHub Pages.

One-time setup:

1. Make a signing key with no passphrase and copy the private half:
   `gpg --batch --passphrase '' --quick-gen-key "auto-wifi apt repo <james1345@googlemail.com>" ed25519 sign never`, then
   `gpg --armor --export-secret-keys "auto-wifi apt repo" | pbcopy`
2. Repo Settings > Secrets and variables > Actions: add secret `APT_GPG_PRIVATE_KEY` with that.
3. Settings > Pages: Source "GitHub Actions".
4. Settings > Environments > github-pages > Deployment branches and tags: add tag rule `v*` (by default only `main` may
   deploy, so tag runs fail).

Keep a backup of the key: losing it means every user has to fetch a new `auto-wifi.gpg`.
