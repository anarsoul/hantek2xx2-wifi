#!/usr/bin/env bash
# Makes the list of licenses of the crates that the firmware is built from.
# Needs cargo-about: `cargo install --locked --features cli cargo-about`.
#
#   tools/licenses.sh FILE
set -euo pipefail
out="$(realpath -m "$1")"
cd "$(dirname "$0")/.."
cargo about generate --locked --fail -o "$out" about.hbs
echo "$out: $(wc -c < "$out") bytes" >&2
