#!/bin/sh
# Default auto-wifi callback: shows the state on the Pi's green activity LED.
# HOTSPOT: slow blink. CONNECTING: fast blink. CONNECTED: back to normal (SD card activity).
led=/sys/class/leds/ACT
[ -d "$led" ] || led=/sys/class/leds/led0 # older kernels
[ -d "$led" ] || exit 0
# remember the LED's normal trigger (e.g. mmc0) once per boot so CONNECTED can restore it
saved=/run/auto-wifi-led-trigger
[ -f "$saved" ] || sed 's/.*\[\(.*\)\].*/\1/' "$led/trigger" > "$saved"
blink() { echo timer > "$led/trigger" && echo "$1" > "$led/delay_on" && echo "$1" > "$led/delay_off"; }
case "$1" in
    HOTSPOT) blink 1000 ;;
    CONNECTING) blink 100 ;;
    CONNECTED) cat "$saved" > "$led/trigger" ;;
esac
