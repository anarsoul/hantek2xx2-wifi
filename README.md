# hantek2xx2-wifi

A WiFi bridge for the Hantek 2C42, 2C72, 2D42 and 2D72 handheld scopes with [hantek2xx2-fw](https://github.com/anarsoul/hantek2xx2-fw).
An ESP32-S3 SuperMini takes the place of the computer at the USB port of the scope and offers the scope's SCPI port on TCP port 5025.
It is written in Rust, with [esp-hal](https://github.com/esp-rs/esp-hal) and [embassy](https://embassy.dev).

> [!NOTE]
> Work in progress: it works with a 2C72, on one board and for a short time only.
> [PLAN.md](PLAN.md) has what is done and what is next.

## Assembly

You need an ESP32-S3 SuperMini, a USB cable from it to the scope, and either a 5 V supply or a LiPo cell.

1. Check the antenna, the small red part at the edge opposite the USB port.
   Its end with the white stripe has to be at the feed, which is on the side of the pad `7` and the button BOOT, as in the photo.
   Some boards from AliExpress come with the antenna the wrong way round: unsolder it and turn it.
2. [Install](#install) the firmware, before anything else supplies the board.
3. Solder the wires for one of the two supplies:
   - **A fixed supply** of 5 V: plus to the pad `5V`, minus to `GND`.
     The scope charges from the same supply through the USB port: choose one with current to spare.
     Never connect the board to a computer while this supply is on.
   - **A battery**, a single LiPo cell of 3.7 V: plus to the pad `B+`, minus to `B-`.
     Check the polarity with a multimeter first, since the connectors of cells are not all wired alike.
     Never connect 5 V to `B+`.
4. If you like, print one of the two [cases](#case); both are made for a battery.
5. Connect the scope to the USB port of the board and go on with the [setup](#setup).

![The board in its case: the white stripe of the red antenna is on the side of the pad 7](case/antenna.jpg)

## Install

Open the [web installer](https://anarsoul.github.io/hantek2xx2-wifi/) in Chrome or Edge on a desktop computer and follow its steps.
It is there from the first release that is not a pre-release.
Nothing else may supply the pad `5V` of the board while it is connected to a computer.

Without the web installer, download `hantek2xx2-wifi-vX.Y.Z-full.bin` from the [releases](https://github.com/anarsoul/hantek2xx2-wifi/releases).
Hold BOOT, press RESET and release BOOT, write the image, and press RESET:

    espflash write-bin --chip esp32s3 0x0 hantek2xx2-wifi-vX.Y.Z-full.bin

This erases the saved network; the web installer keeps it, unless you tell it to erase the device.

## Setup

1. Press BOOT, unless the LED blinks blue already: without a saved network the setup starts by itself.
2. Connect a phone or a computer to the open network `Hantek-XXXX`.
   The page opens by itself on most phones; otherwise open <http://192.168.4.1/>.
3. Choose the network, type its password and save.
4. The bridge restarts, and the scope is at `hantek-XXXX.local`, port 5025.

The [LED](#led) tells how far it got.

## LED

| LED | Meaning |
| --- | --- |
| blue, blinking | The setup is on: connect to the network `Hantek-XXXX`. |
| yellow, blinking | Connecting to the WiFi. |
| red, blinking | The network was not found or the password is wrong; it goes on trying. Press BOOT to change the network. |
| cyan, steady | Connected to the WiFi, but there is no scope at the USB port. |
| green, steady | Ready: the scope is connected. |
| green, flickering | A program is connected and bytes go through. |
| purple, a short flash every two seconds | The [battery](#battery) is low and the WiFi is off. |
| dark | Deep sleep, or no supply. Press RESET to start it again. |

A plain red LED on the board is on the same pin and flickers whenever the colour changes; it means nothing.

## The page

`http://hantek-XXXX.local/` shows whether the scope is connected, the network and its signal, and the battery, and keeps itself up to date.
It also has buttons:

- **WiFi setup** starts the setup, as BOOT does.
- **Turn off** puts the bridge into deep sleep.
  It cannot be woken over the network: press RESET or BOOT.
- **Update from a file** takes a new firmware, see below.
- **Token** sets a secret that the buttons, the updates and a change of the token then ask for.
  Without one everybody on the network can use them.
  A token that was forgotten goes only with the partition `nvs`, together with the saved network: `espflash erase-parts --partition-table partitions.csv nvs`.

`http://hantek-XXXX.local/api/status` gives the same status in JSON.

## Web pages

Port 5025 is also a WebSocket, `ws://hantek-XXXX.local:5025`, since a web page cannot open a TCP port.
Its messages have the bytes of the SCPI port, divided anywhere.
The bridge accepts pages from a server on the same computer (`http://localhost`), from the bridge itself and from `https://fyfar.github.io`, where OpenOSC Panel is.
A page from `https://` also needs the browser to allow the connection to the local network.

## Update

Download `hantek2xx2-wifi-vX.Y.Z-ota.bin` from the [releases](https://github.com/anarsoul/hantek2xx2-wifi/releases) and choose it with **Update from a file** on the page.

To build it yourself: `tools/ota.sh` makes the image `target/hantek2xx2-wifi.bin` for the page.
`TOKEN=... tools/ota.sh hantek-XXXX.local` sends it as well; `TOKEN` is not needed without a token.

No program may use the scope meanwhile, and the battery needs 3.6 V.
If the new firmware does not get into the network in three starts, the one before comes back.

A board with a firmware from before the updates has to be flashed over USB once, since the flash is divided differently.

## Battery

The page shows the battery as an icon with four segments, and its voltage.
The icon is yellow with one segment left and red with none, from about 3.45 V down.
Below 3.4 V the WiFi goes off and the LED flashes purple every two seconds; it comes back at 3.6 V.

On the battery the bridge goes into deep sleep after a minute without a scope, and the LED is dark.
Press RESET to start it again; BOOT does the same.

## Case

[case/case.scad](case/case.scad) is a case for the board with a LiPo cell of 44 x 21.1 x 6.2 mm beside it, for OpenSCAD.
Print `case/base.stl` and `case/lid.stl` as they lie, without supports.
For a pack of 70.5 x 22.75 x 18.5 mm, the size of an 18650 in a sleeve with a bulge at its side, print `case/base-large.stl` and `case/lid-large.stl` instead.
That one is `battery = "large"` in the file.

| Open | Closed |
| --- | --- |
| ![The large case without its lid: the board, the pack and the connector](case/large-open.jpg) | ![The large case with its lid](case/large-closed.jpg) |

RESET is under a tongue in the lid, and BOOT behind a hole for a paper clip.
For another cell or connector, change the numbers at the top of the file and export the parts `base_print` and `lid_print` again.

## Documents

- [PLAN.md](PLAN.md): what it will do, the hardware and the stages.
- [ARCHITECTURE.md](ARCHITECTURE.md): how the code is put together.
- [AGENTS.md](AGENTS.md): how to build, flash and test it, and the rules for changes.
- [SCPI commands](https://github.com/anarsoul/hantek2xx2-fw/blob/main/docs/scpi.md) of the scope, in hantek2xx2-fw.

The license is GPL-3.0-or-later, see [LICENSE](LICENSE).
