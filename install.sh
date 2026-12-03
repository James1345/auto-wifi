#!/usr/bin/env bash
# Build auto-wifi for a Pi and install it there: ./install.sh user@host [auto-wifi options]
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: $0 user@host [--ssid NAME] [--password PW] [--timeout SECS] [--callback SCRIPT]" >&2; exit 2; }
host=$1; shift

# one shared ssh connection, so an ssh password is asked for at most once
ctl=$(mktemp -u "${TMPDIR:-/tmp}/auto-wifi-ssh.XXXXXX")
ssh_opts=(-o ControlMaster=auto -o "ControlPath=$ctl" -o ControlPersist=60)
trap 'ssh "${ssh_opts[@]}" -O exit "$host" 2>/dev/null || true' EXIT

case $(ssh "${ssh_opts[@]}" "$host" uname -m) in
    aarch64) target=aarch64-unknown-linux-musl ;;
    armv7l) target=armv7-unknown-linux-musleabihf ;;
    armv6l) target=arm-unknown-linux-musleabihf ;; # Pi Zero / Pi 1
    *) echo "unsupported architecture on $host" >&2; exit 1 ;;
esac

cd "$(dirname "$0")"
rustup target add "$target" >/dev/null
cargo build --release --target "$target"
scp "${ssh_opts[@]}" "target/$target/release/auto-wifi" "$host:/tmp/auto-wifi"
# -t so sudo can ask for a password; options re-quoted for the remote shell
ssh "${ssh_opts[@]}" -t "$host" "/tmp/auto-wifi --install${@+$(printf ' %q' "$@")}; rm -f /tmp/auto-wifi"
