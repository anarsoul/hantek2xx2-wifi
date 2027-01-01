# Architecture

This describes the code that is there.
What is to come is in [PLAN.md](PLAN.md).

## Two crates in one package

- The library `bridge` (`src/lib.rs`) has what does not touch the hardware.
  It has no dependency on esp-hal or embassy, and its tests run on the computer.
- The program `hantek2xx2-wifi` (`src/main.rs`) has the rest, for the ESP32-S3 only.
  Its dependencies are under `[target.'cfg(target_arch = "xtensa")'.dependencies]`, so that the tests of the library do not build them.

## Modules

The library:

| File | What it does |
| --- | --- |
| `src/battery.rs` | What the voltage at GPIO3 means, and when the battery is low. |
| `src/descriptor.rs` | Reads USB string descriptors; the manufacturer string by which the scope is known. |
| `src/dhcp.rs` | The DHCP server of the setup: a packet in, a reply out. |
| `src/dns.rs` | DNS answers for the setup and for mDNS. |
| `src/http.rs` | The head of an HTTP request, whether it comes from a page of the bridge, and the fields of a form. |
| `src/image.rs` | What an image of the firmware looks like, and the hash at its end. |
| `src/idle.rs` | When there was nothing to do for long enough to sleep. |
| `src/mss.rs` | Shortens the TCP segments, in the frame that opens a connection. |
| `src/network.rs` | The WiFi network, its bytes in the flash, and the list of those found. |
| `src/page.rs` | The pages of the setup, the page of the bridge from `src/page/`, and the status in JSON. |
| `src/status.rs` | The states that the LED tells, and their colours over time. |
| `src/token.rs` | The token: what can be one, and whether a request has it. |
| `src/trial.rs` | Whether a new firmware goes on or the one before comes back. |
| `src/websocket.rs` | WebSocket: tells a browser from a program, the handshake, and the frames. |

The program:

| File | What it does |
| --- | --- |
| `src/main.rs` | The start, and the tasks of each mode. |
| `src/mode.rs` | Bridge, setup, low battery or sleep, the flag in the RTC memory, and the button. |
| `src/flash.rs` | Reads the flash with four lines, and at which clock. |
| `src/led.rs` | The WS2812, through the RMT. |
| `src/store.rs` | The saved network, the token and the trial, in the partition `nvs`. |
| `src/ota.rs` | Updates over the air, and the way back. |
| `src/power.rs` | Measures the battery and has the board restart when it is low, or to sleep. |
| `src/sleep.rs` | The deep sleep. |
| `src/stack.rs` | How much of the stack was never used, for `stack_free` of the status. |
| `src/web.rs` | HTTP for both modes, and the requests of the page of the bridge. |
| `src/usb.rs` | The USB host: finds the scope and carries its bytes. |
| `src/net.rs` | The radio as the network stack sees it, with `mss.rs` in between. |
| `src/wifi.rs` | The station and the network stack. |
| `src/tcp.rs` | The TCP port 5025, between a program and `usb.rs`. |
| `src/mdns.rs` | The name `hantek-XXXX.local`. |
| `src/setup.rs` | The access point with its DHCP, DNS and HTTP servers. |

## Start

`main` takes the mode with `mode::take`, which clears the flag, counts the start of a new firmware with `ota::start`, and loads the network from the flash.
For `Mode::Sleep` it goes to sleep before anything else is started.
With a low battery the mode is `Mode::Low`, and otherwise, without a network, the setup.
`led::run`, `mode::button` and `power::run` run in all modes.

- As a bridge: `usb::run`, the network stack, `wifi::connect`, `wifi::address`, `mdns::run` and two of `tcp::serve`.
- In the setup: `setup::run`, the network stack, the DHCP and DNS servers and three HTTP servers.
  The USB port is not used.
- With a low battery: nothing else, so the radio and the USB port stay off.

The modes change only by a restart, so the radio is set up once.
All tasks run in one executor on the first core; the threads of the radio are run by esp-rtos.
After a panic the board restarts (`custom_halt`).

`flash::start` sets the flash to QIO, since the bootloader of espflash leaves it in DIO.
It comes after `ota::start`, so that a start that fails there is counted and the firmware before comes back.
It runs from SRAM with the caches suspended, sets the bit QE of the chip only until the power goes, and stays in DIO when the chip does not take it or then reads something else.
`flash` of `/api/status` tells the mode, the clock, the ID of the chip, and its second status register before and after.

`link.x` is the linker script, `linkall.x` of esp-hal with one more section, `.rwtext.scope`:
the code that carries the USB bytes runs from SRAM, because the misses of the flash cache made it slow.
It takes the functions of other crates by their names, so look at the size of that section after an update of them.
What it takes is missing from the stack of the main task; `stack_free` of `/api/status` tells how much of that was never used.

## USB

`usb::run` is a loop with one round for each device that is connected:

1. It makes the driver, waits for a device and resets the bus.
2. `serve` enumerates the device, reads its strings and looks for the CDC ACM interfaces.
   It leaves a device alone that is not a scope with hantek2xx2-fw, until it is gone.
3. For a scope, three futures run side by side: `keep_dtr`, `receive` and `send`.
4. When the device is gone or a transfer fails, everything is dropped, and a second later the loop starts again.

Making all of it anew also resets the controller.
That is how a device that is still connected is seen again after an error, without a path of its own for that.

The events of the port have to be waited for while the transfers run (`select` in `run`): only then does the driver tell the transfers that the device is gone.

### Why not `CdcAcmHost`

The class driver of embassy-usb reads and writes through one `&mut self`, so a write would have to cancel the read that waits.
A cancelled read can lose the packets that it already took.
So only `find_cdc_acm` is used, and the control, IN and OUT endpoints have a pipe each.

### The interface to the rest

| Item | Meaning |
| --- | --- |
| `SCOPE` | Whether a scope is there. |
| `open()` | Opens the port with DTR; false without a scope. Returns when bytes can go. |
| `close()` | Takes DTR away. |
| `TO_SCOPE` | Bytes for the scope. |
| `FROM_SCOPE` | Bytes from the scope, while the port is open. |

- `open` always makes DTR go from low to high, also when the `close` before it was not carried out yet, because the scope knows a new program by that change.
  `keep_dtr` empties both pipes before it.
- What the scope sends while the port is closed is taken and dropped.
- While `FROM_SCOPE` is full nothing is read, so the scope waits. hantek2xx2-fw drops a reply after 2 s of that.
- A read asks for up to 1024 bytes and ends with the first packet shorter than 64 bytes. hantek2xx2-fw ends every reply with such a packet, so none stays behind in the driver.

## Mode and button

The flag is a number in the RTC fast memory, which keeps its value over a software reset and is cleared at power-on.
A press changes to the other mode, so BOOT also leaves the setup.

## Settings

The network, the token and the trial of a new firmware are the items of a `sequential-storage` map over the whole partition `nvs`;
an interrupted save leaves the old one.
The format has a version in its first byte, see `Network::to_bytes`.
The partition is not in the format of ESP-IDF.
What another firmware left there is taken for no network, and is erased only when a save fails because of it.
`save` reads the network back before the page says that it was saved.

## WiFi and TCP

- `wifi::connect` owns the controller of the radio and connects again after 3 s, for ever.
  Before each try it searches for the access points of the network and takes the strongest, by its BSSID and channel:
  the driver by itself takes the first that it hears.
  After two failures in a row the third try is left to the driver, which looks at all channels too.
  It starts DHCP 500 ms after the connection and stops it when that is lost:
  the driver says that it is connected before it can send, and a request that is lost is repeated only after 10 s.
  While connected it stays where it is, also when another access point becomes stronger.
  It turns the power saving of the radio off while a program has the scope: with it a command would wait for the next beacon.
- `wifi::limit_power` sets the transmitter to 7 dBm in both modes, see [PLAN.md](PLAN.md#the-power-of-the-transmitter).
- `net::Radio` lowers the segment size that the other side names when it connects, so that packets have 552 bytes at the most.
  The MTU itself stays: DHCP needs longer packets.
- `led::wifi` is told by `connect` when a try failed, and by `address` when there is an address or none.
- Two tasks listen on port 5025.
  The one that gets the lock `TURN` has the scope; the other keeps its program waiting, and what that one sent stays in its socket.
  A third program is refused.
- Without a scope a connection is closed at once, and an open one ends when the scope goes.
- A program that closed its side gets replies until there were none for 500 ms.
- A program that vanished is noticed after about 20 s by the keepalive.

### WebSocket

A connection to port 5025 that begins with a request of HTTP is a WebSocket, or is refused.
Otherwise any web page could send commands as the body of a `POST`.

- `is_request` looks at the first bytes without taking them, for 200 ms at the most.
  Only a program that says nothing waits that long.
  A request that comes later ends the connection, and nothing of it gets to the scope.
- `handshake` refuses before the wait for `TURN`; the answer 101 comes only when the port of the scope is open.
  Without a scope it is 503.
- `Origin` has to be the computer of the browser, the bridge or OpenOSC Panel; a request without it is not from a browser.
  The token is not asked for, as on the plain port.
- `Decoder` works on the bytes as they come and keeps none but those of a ping or a close, so a frame may have any length.
- What goes to the browser is written by `send` alone, also the answers to a ping and a close (`Answer`): so no frame ends up inside another.
- When the scope goes the connection ends without a close frame, since `send` may be in the middle of another one.

## The page of the bridge

`src/page/bridge.html` and `style.css` are put into the firmware as they are; `page::BRIDGE` joins them.
The page asks for `/api/status` and knows nothing else about the bridge.
`bssid` and `channel` there are those of the access point (`wifi::point`), for a network that has several; the page does not show them.
The pages of the setup share the style but work without scripts, since what phones open by themselves may not run any.

| Request | What it does |
| --- | --- |
| `GET /` | The page. |
| `GET /api/status` | The status in JSON. |
| `POST /api/sleep` | Deep sleep. |
| `POST /api/setup` | The setup. |
| `POST /api/token` | Sets the token, the field `token` of a form; empty for none. |
| `POST /api/update` | Takes an image of the firmware as its body, and gives its version. |

- `Bridge::admit` stands before every `POST`: `Host` and `Origin` have to be the bridge, and `Authorization: Bearer` the token if there is one.
  A request without these two headers is not from a browser, and is let through.
- The board restarts only after the reply went out and the connection is closed.
- After a refusal the rest of the body is read and dropped: otherwise the connection is reset, and the browser does not show the reason.

## Updates

`partitions.csv` has two slots, and `otadata` tells the bootloader which one starts.
Flashing over USB writes the first slot and erases `otadata`.

`ota::install` holds `tcp::TURN`, so that no program gets the scope, and the lock of the store.
It writes a sector at a time and reads it back.
The first sector is checked before anything is erased: the chip, the name of the project and that there is a hash.
Only with the right hash at the end it saves the trial and then selects the slot, in this order:
if the power goes in between, the old firmware starts, sees that the slot on trial is not its own, and ends the trial.

The trial does not use the states of images in `otadata`: what a bootloader does with them depends on how it was built.

## Releases

`tools/image.sh` makes two images of one build: the application alone, for an update over the air, and all of the flash up to the end of the application, for the offset 0.
`tools/stage-page.sh` cuts the second one for the web installer, `docs/index.html` with ESP Web Tools.
It leaves out `nvs`, so that the saved network stays, and has `otadata` empty, so that the first slot starts.
The offsets in both scripts are those of `partitions.csv`.
The firmware has no Improv, and without that ESP Web Tools erases the whole flash unless `new_install_prompt_erase` makes it ask.

## Battery

`power::run` reads GPIO3 once a second, with the curve calibration of the ADC (`AdcCalCurve`).
The value is smoothed over about eight readings: single ones differ by 0.06 V.
`Power::level` makes the segments of the battery icon of it, with 30 mV of hysteresis; the page only draws them.
`battery::Monitor` tells when it was below or above the limits for long enough.
The board then restarts in the other mode; the connections of programs are not closed before.
A low battery is remembered over that restart, so that it needs the higher limit to come back.
All restarts go through `mode::request`, which waits until BOOT is up.

## Sleep

`power::run` also asks for `Mode::Sleep`, when the board runs from the battery and `unused` held for a minute, or 5 in the setup (`idle::Idle`).
The board restarts for it like for any other mode, so the radio and the USB host are off and BOOT is up when `sleep::sleep` runs.

- It turns the WS2812 off and holds GPIO48 low, or the red LED on the same pin is lit.
  The pin is set up once, before the RMT gets it: each setup by esp-hal lets go of it for a moment.
  The WS2812 can take that for a first bit, and then the "off" that follows at once is a bright green.
  "Off" is sent twice, since nothing corrects it in the sleep.
  In deep sleep the hold needs `DG_PAD_AUTOHOLD_EN` too, which esp-hal does not set.
  The hold outlasts the sleep, so every start releases it with `sleep::release_led`.
- esp-hal panics without a source that ends the sleep, so BOOT is one.
  RESET needs nothing.
- The RTC regulator stays on, unlike in `RtcSleepConfig::deep`: ESP-IDF does not support RTC pins as inputs without it.
- The end of the sleep is a start like after power-on: the RTC memory is not kept.

## Setup

- The radio is an access point and a station, the latter only to search for networks.
  `setup::run` owns the controller; the page `/scan` asks it for a search with the signal `SCAN`.
- Every DNS name is the address of the bridge, and every HTTP path but `/`, `/scan` and `/save` leads to `/`.
  That is how phones notice that there is a page to show.
- Names of networks come from anybody nearby: `page.rs` writes them only through `Text`, which escapes them.
- The password is never shown or logged.
