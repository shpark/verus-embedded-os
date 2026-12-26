#!/usr/bin/env bash
# Test the USB console of the Pico 2 on this PC, against a model of the USB controller.
# Then test the script that loads images, with made-up devices. Neither needs a board or cargo.
set -euo pipefail
cd "$(dirname "$0")/.."
out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
rustc --edition 2021 -O -C debug-assertions --test -o "$out/usb" tests/usb/main.rs
"$out/usb" -q "$@"
python3 tests/usb/loader.py
