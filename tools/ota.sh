#!/bin/sh
# Builds the firmware as an image for an update over the air, and sends it.
#
#   tools/ota.sh                     only makes the image and tells where it is
#   tools/ota.sh hantek-XXXX.local   sends it too
#   tools/ota.sh ADDRESS IMAGE       sends that image, without a build
#
# If the bridge has a token, it is taken from TOKEN.
set -eu
cd "$(dirname "$0")/.."

image=${2:-}
if [ -z "$image" ]; then
    image=target/hantek2xx2-wifi.bin
    cargo build --release
    espflash save-image --chip esp32s3 --partition-table partitions.csv \
        target/xtensa-esp32s3-none-elf/release/hantek2xx2-wifi "$image"
fi
echo "$image"
[ $# -ge 1 ] || exit 0

# By a file, so that the token is not in the list of processes.
printf 'header = "Authorization: Bearer %s"\n' "${TOKEN:-}" |
    curl -sS --fail-with-body --max-time 300 -K - -H 'Expect:' \
        -H 'Content-Type: application/octet-stream' \
        --data-binary "@$image" "http://$1/api/update"
echo ' starts now'
