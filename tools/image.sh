#!/usr/bin/env bash
# Makes the two images of a release from the firmware that was built last with
# `cargo build --release`:
#
#   hantek2xx2-wifi-NAME-ota.bin   the application, for an update over the air
#   hantek2xx2-wifi-NAME-full.bin  bootloader, partition table and application,
#                                  for the offset 0 over USB
#
#   tools/image.sh NAME FOLDER
set -euo pipefail
name="$1" out="$2"
root="$(cd "$(dirname "$0")/.." && pwd)"
elf="$root/target/xtensa-esp32s3-none-elf/release/hantek2xx2-wifi"
options=(--chip esp32s3 --flash-size 4mb --partition-table "$root/partitions.csv")

mkdir -p "$out"
ota="$out/hantek2xx2-wifi-$name-ota.bin" full="$out/hantek2xx2-wifi-$name-full.bin"
espflash save-image "${options[@]}" "$elf" "$ota"
espflash save-image "${options[@]}" --merge --skip-padding "$elf" "$full"

# ota_0 of partitions.csv.
if ! tail -c +$((0x20000 + 1)) "$full" | cmp - "$ota"; then
    echo "$full does not have $ota in its first slot" >&2
    exit 1
fi
