# AGENTS.md

Guidance for coding agents (Claude Code and others) in this repository.
`CLAUDE.md` is a symlink to it.

- [PLAN.md](PLAN.md): the behaviour that was agreed on, the hardware and the stages.
- [ARCHITECTURE.md](ARCHITECTURE.md): how the code is put together; read the part on the module you change.

## What this is

A WiFi bridge for the USB serial port of a Hantek 2xx2 scope with hantek2xx2-fw, on an ESP32-S3 SuperMini.
Rust without `std`, esp-hal with embassy; no ESP-IDF.
The firmware of the scope is usually checked out beside this repository, in `../hantek2xx2-fw`:
`docs/scpi.md` there describes the serial port, `src/usb.rs` and `src/port.rs` the other end of the cable, and `src/sim/usb.rs` the TCP port that this bridge imitates.

## Commands

The Xtensa toolchain comes from `espup install`.
Load its environment first: `. ~/export-esp.sh`.
The target is set in `.cargo/config.toml`.

- Build: `cargo build --release`.
- Lint: `cargo clippy -- -D warnings`.
- Format: `cargo fmt`.
- Tests on the computer, of the library: `cargo +stable test --lib --target x86_64-unknown-linux-gnu`.
- To run these at the same time, give each its own `CARGO_TARGET_DIR` below `target/`; otherwise they wait for each other.
- Flash: `cargo run --release`.
  Ask the user; never flash without them knowing.
  The firmware uses the USB port as a host, so the board does not show up on a computer while it runs:
  hold BOOT, press RESET and release BOOT to get into the bootloader.
  After flashing that way, press RESET: a reset by software stays in the bootloader (`boot:0x20 (DOWNLOAD...)`).
- Image for an update over the air: `tools/ota.sh`; with an address it also sends it.
  Ask the user before that too.
- Images of a release, after a build: `tools/image.sh NAME FOLDER`.
  The web installer, from the full image: `tools/stage-page.sh`; both tell at their start how to use them.
- Test of port 5025 with a scope, plain and as a WebSocket: `tools/test-ws.py hantek-XXXX.local`.
  No other program may use the scope; ask the user before.
- Log: UART0 at 115200 baud, TX on GPIO43, with a serial adapter of 3.3 V.
  The level is `ESP_LOG` in `.cargo/config.toml`, at build time.

## Rules

- Do not connect the board to a computer while its pad `5V` is supplied from elsewhere; say so when you ask the user to flash.
- The bytes between the program and the scope go through unchanged: the bridge does not read SCPI.
- Tell the scope by its manufacturer string, not by its USB IDs.
- Never reset the board while GPIO0 is low.
- Do not cancel a read from the scope while the port is open: the packets it already took are lost.
- `embassy-usb` and `embassy-usb-driver` have to fit the versions that esp-hal depends on; update them together.
- What does not need the hardware goes into the library, with tests.
- Say in `PLAN.md` what was tried on a board and what was only built.
- Keep `ARCHITECTURE.md` in step with the code, and tick off the stages in `PLAN.md`.

## Releases

- `.github/workflows/ci.yml` tests, lints and builds each push to `main`, and keeps the images as an artifact.
- A tag `vX.Y.Z` runs the same and then publishes a GitHub release and the web installer, on the branch `gh-pages`.
  A tag with a hyphen, `vX.Y.Z-rcN`, makes a pre-release and leaves the web installer alone.
- The version in `Cargo.toml` and `Cargo.lock` has to be that of the tag, with the `-rcN`; commit it first.
- Tag and push only when the user asks: a release is public at once.
- The versions of the Xtensa toolchain, espflash and cargo-about are at the top of `ci.yml`.
- A new dependency under a license that is not in `about.toml` fails the build: read the license, then add it.

## Commits

- Commit or push only when the user asks.
- Add no trailer or tag to a commit message without asking first, and never a link to a session.

## Line breaks in Markdown

As in hantek2xx2-fw: each sentence on a line of its own, tables one row to a line, and no line of a paragraph longer than 400 characters.
`../hantek2xx2-fw/tools/semlines.py --check 400 README.md PLAN.md ARCHITECTURE.md AGENTS.md` prints nothing when they are right.
