#!/usr/bin/env bash
# Puts the web installer together: the page from docs/ and a release for it to
# install. The release goes under its tag, and under latest/ for when the page
# cannot get the list of releases from GitHub.
#
#   tools/stage-page.sh TAG FULL-IMAGE LICENSES FOLDER
#
# To try it: python3 -m http.server -d FOLDER, then open
# http://localhost:8000/ (Web Serial needs HTTPS or localhost).
set -euo pipefail
tag="$1" image="$2" licenses="$3" out="$4"

# From partitions.csv. The saved network is in nvs, which an update must not
# touch, so the installer gets the parts of the image around it. otadata is
# written empty: then the first slot starts, where the application goes, also
# after an update over the air into the second one.
nvs=$((0x9000)) otadata=$((0x10000)) otadata_size=$((0x2000)) app=$((0x20000))
if [ "$(head -c "$app" "$image" | tail -c +$((nvs + 1)) | tr -d '\377' | wc -c)" -ne 0 ]; then
    echo "$image has data between the partition table and the application" >&2
    exit 1
fi

mkdir -p "$out"
cp "$(dirname "$0")/../docs/index.html" "$out/"
cp "$licenses" "$out/licenses.txt"
for dir in "$tag" latest; do
    mkdir -p "$out/$dir"
    head -c "$nvs" "$image" > "$out/$dir/boot.bin"
    head -c $((otadata + otadata_size)) "$image" | tail -c "$otadata_size" > "$out/$dir/otadata.bin"
    # Also the file for an update over the air, which the page links to.
    tail -c +$((app + 1)) "$image" > "$out/$dir/hantek2xx2-wifi-ota.bin"
    # Without Improv the installer erases the whole flash unless it asks.
    cat > "$out/$dir/manifest.json" <<EOF
{
  "name": "hantek2xx2-wifi",
  "version": "${tag#v}",
  "new_install_prompt_erase": true,
  "builds": [
    {
      "chipFamily": "ESP32-S3",
      "parts": [
        { "path": "boot.bin", "offset": 0 },
        { "path": "otadata.bin", "offset": $otadata },
        { "path": "hantek2xx2-wifi-ota.bin", "offset": $app }
      ]
    }
  ]
}
EOF
done
