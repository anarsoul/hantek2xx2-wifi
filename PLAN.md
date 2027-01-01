# Plan

## Goal

A program on the network talks to the scope as it does to the virtual scope of hantek2xx2-fw:
SCPI over TCP, port 5025. hantek2xx2-gui and `tools/scpi.py -p socket://ADDRESS:5025` are to work as they are.

## Hardware

- The board is an ESP32-S3 SuperMini.
  Its USB port goes to the scope, and the ESP32-S3 is the USB host.
- **The scope runs on its own battery** and is not charged by the board, so VBUS of the USB port needs no 5 V.
  With a fixed supply at the pad `5V` it is charged, see below.
- The board gets its power from a LiPo cell at the pads `B+` and `B-`, from a fixed supply of 5 V at the pads `5V` and `GND`, or 3.3 V at the pad `3V3`.
  Never 5 V to `B+`.
- By [a description of the board](https://deepbluembedded.com/esp32-s3-super-mini-pinout-datasheet-schematic/) that is not from its maker, the pad `5V` is connected to VBUS without a diode.
  With 5 V there the scope charges as well, so the supply needs current for both.
  Not tried: a supply at the pad `5V` with a scope connected.
  Do not connect the board to a computer while the pad has 5 V from elsewhere.
- What the scope does without VBUS: it still appears on the bus and answers.
  With hantek2xx2-fw after v0.1.0 the remote mode (`SYST:REM ON`) works as with a computer:
  the keys are locked, and the mode ends when the cable is pulled (seen on a 2C72, 2026-12-31).
- hantek2xx2-fw up to v0.1.0 takes a host without VBUS for a cable that is out.
  It ends the remote mode once, within 50 ms after the port is opened, so the bridge waits 100 ms.
  The keys are not locked: the first one ends the remote mode.
  By the code, that mode does not end when the program leaves or the cable is pulled, until a key is pressed.
- The LED is a WS2812 on GPIO48, with a plain red LED on the same pin.
- The button BOOT is GPIO0.
- The log goes to UART0, TX on GPIO43, since the scope has the USB port.

## Behaviour

### Bridge

- DHCP, a new connection when the WiFi is lost, and the name `hantek-XXXX.local` over mDNS.
- TCP port 5025, one program at a time; the next one waits.
  A program that vanished is found by keepalive.
- DTR is on while a program is connected, and goes off and on for the next one: by that the scope drops what was for the one before.
- The bytes go through unchanged.
- The same port is a WebSocket for web pages, as in the virtual scope, for the pages of `http://localhost`, of the bridge and of OpenOSC Panel.
- The scope may be connected and disconnected at any time.
- Only a device with the manufacturer string `hantek2xx2-fw` is taken: its USB IDs, `1209:0001`, are test numbers that will change.

### Setup

- It starts when no network is saved, or after a press of BOOT.
  The press sets a flag in the RTC memory and restarts the board once the button is up, since GPIO0 low at a reset can start the bootloader.
  The flag counts for one start.
- An open access point `Hantek-XXXX` with a DHCP server, a DNS server that answers every name with the address of the board, and a page with the networks found, a field for another name and one for the password.
- After saving, the board restarts as a bridge.
  With a network saved before, it goes back by itself after 5 minutes without a client.
- A wrong password or a network that is gone does not start the setup: the bridge goes on trying and the LED tells.

### Sleep

- On the battery the board goes into deep sleep after a minute without a scope, so that the cell need not be unplugged.
  With a low battery it does so after a minute in any case, and in the setup after 5 minutes without a client if no network is saved.
- RESET starts it again, from the beginning.
  BOOT does too: esp-hal does not sleep without anything that ends the sleep.
  Connecting a scope or a charger does not.
- With USB power it stays on, and so it does on a board without the divider at GPIO3, where the battery cannot be told.

### Page and updates

- `/` shows the status and asks for it again every 2 s, without loading the page anew.
  An open page does not keep the board from its sleep: a forgotten tab would empty the battery.
- Its buttons turn the board off, start the setup, update the firmware and set a token.
- With a token all of these need it, also to change or remove the token; without one everybody may.
  The setup by BOOT does not ask for it, and cannot change it.
- A `POST` from a page of another site is refused.
- An update goes into the slot that does not run, and is selected only when its hash is right.
  It is refused below 3.6 V and while a program uses the scope; meanwhile programs wait and the board does not sleep.
- A new firmware is on trial until it gets an address in the network, or answers a request in the setup.
  At the fourth start without that the one before comes back.
  The count is in the flash, so that it outlasts RESET and a loss of power.

### LED

| LED | Meaning |
| --- | --- |
| blue, blinking | setup |
| purple, a short flash every 2 s | the battery is low, the WiFi is off |
| dark | deep sleep |
| yellow, blinking | connecting to the WiFi |
| red, blinking | the WiFi does not connect |
| cyan | the WiFi is there, no scope |
| green | ready |
| green, flickering | a program is connected and bytes go through |

## Stages

- [x] Stage 1: the project, the log, the LED and the button.
  On a board: the log, and BOOT, which restarts it into the setup.
  The LED was seen blue and green.
- [x] Stage 2: the USB host with CDC ACM.
  Before the WiFi, because it is the largest risk.
  On a board, from a LiPo cell and without 5 V on VBUS: the scope is found and its manufacturer string read (the LED is green).
- [x] Stage 3: the settings in the flash, with `sequential-storage`, in the partition `nvs`.
  On a board: a network saved on the page was there after the restart.
- [x] Stage 4: the WiFi as a station, the TCP port and mDNS.
  On a board: it connects to the network, answers to its name, and closes a connection at once while there is no scope.
  With a 2C72: `*IDN?` takes 5 ms to 10 ms, and `WAV:FRAM?` gives whole frames.
  The scope made 7 captures a second at 1 ms/div and 9 at 10 us/div, in the automatic sweep and without a signal, and none was missed: 43 and 54 in a row.
  A frame of 3 KB takes about 35 ms to arrive, so about 25 frames a second are the most to expect.
  The most that was seen is 18.6 a second, over 25 s, with whatever the scope was set to then.
  The radio alone sent 270 KiB/s and more.
  Of 83 connections one after the other, 82 worked and one was refused: both listeners were still busy with the ones before.
  Now and then the link stalls for a second or longer.
  Since DHCP waits 500 ms for the link the bridge connects faster, as seen on a board and not measured.
- [x] Stage 5: the setup, with the access point, DHCP, DNS and the page.
  On a board: a phone connected, opened the page and saved a network.
- [ ] Stage 6: the rate of `WAV:FRAM?` against USB, and the user's part of the README.
  The tests on the computer for the form, DNS, DHCP and the settings are there.

- [ ] Stage 7: the battery and the status page.
  The WiFi goes off after 10 s below 3.4 V and comes back after 10 s at 3.6 V or more; the LED flashes purple meanwhile.
  `http://hantek-XXXX.local/` tells the scope, the network, its signal and the battery.
  On a board, on a USB charger: the page, with the network, the signal and the power from USB.
  From a cell with a 2C72: the page showed the scope and 3.63 V to 3.69 V, without smoothing then; the limits were not tried.
  Once the LED stayed dark on the cell; why is not known, and it ran from the same cell minutes later, after a while on the charger.
  The board may stop before it can tell that the battery is low.
- [x] Stage 8: the deep sleep.
  On a board, from the cell: it went to sleep with all LEDs dark, and RESET started it again.
  Before that the red LED stayed lit in the sleep, because the hold of GPIO48 did not work there.
  Tried without the sleep: it is dark with the pin low, lit with the pin high and dim with the pin let go.
  Now the hold is enabled for the deep sleep too.
  Sometimes the WS2812 stayed bright green in the sleep, seen after "Turn off" on the page without a scope.
  By the code, a short pulse on GPIO48 before the "off" moved its bits by one; the pin now stays low before it.
  On two boards, turned off several times each: the LED goes dark every time.
- [x] Stage 9: a case, in `case/`.
  The board, the cell and the connector fit into it.
  Not tried: how warm it gets inside, and the WiFi with the case closed.
  In the variant for a pack of 70.5 x 22.75 x 18.5 mm everything fits too.
  The cell is nearer to the antenna there than in the small case; what that does to the WiFi was not tried.

- [ ] Stage 9: the page with buttons, the token and updates over the air.
  In Chromium, against a made-up bridge: the status, the token right, wrong and missing, an update, and a bridge that goes and comes back.
  On a board, on USB power and without a scope: the saved network outlasted the change to `partitions.csv`, and the page and the status work.
  An image of 686 KB arrived in 8 s to 9 s, and the board was back in the network about 7 s later.
  Two updates in a row went into slot 1 and back into slot 0.
  An image with one wrong bit was refused at its end, random bytes at once, and the firmware stayed.
  The status was answered in less than 0.1 s while the flash was written.
  Requests with the `Origin` or the `Host` of another site were refused.
  The buttons for the sleep and the setup work.
  With v0.1.0-rc1, on the battery and with a 2C72: a token is set, changed and removed, and outlasts an update.
  Without it, or with a wrong one, a change of the token, an update, the sleep and the setup are refused.
  An update with the token went into slot 0.
  Of ten images sent, eight of them with one wrong bit on purpose, nine arrived whole, in 9 s to 12 s.
  One, with the token, ended after 40 s with a reset connection, and the firmware stayed.
  Why is not known; the same requests five times more did not bring it back.
  Right after several refusals a connection may be refused for a moment, while all three listeners are busy.
  A firmware made for this, which looks for a network that is not there, went over the air into slot 1 and stayed out of the network.
  At the third press of RESET, its fourth start, the one before came back from slot 0, with the saved network.
  Not tried on a board: the token on the page in a browser.

- [x] Stage 10: a WebSocket on port 5025.
  Built, with tests on the computer for the handshake and the frames.
  On a board with a 2C72: `tools/test-ws.py` passes, with the origins, a `POST` at once and late, pings, a picture, and a page that waits for a program.
  It got 199 frames of `WAV:FRAM?` in 10 s.
  Chromium 158 connected from a page of `http://localhost`, got the reply to `*IDN?` and closed the connection cleanly.
  Not tried: a page from `https://`.
  OpenOSC Panel does not take the address of the bridge yet: from a secure page it accepts only addresses of the same computer.

- [x] Stage 11: CI, releases and a web installer.
  On the computer: the scripts, and the page in Chromium without a board.
  On a board, on USB power and without a scope: `-ota.bin` of the release v0.1.0-rc1 went over the air into slot 1, and the board was back in the network with it.
  Then with a 2C72, on the battery: `tools/test-ws.py` passes, with 184 frames of `WAV:FRAM?` in 10 s.
  The board was flashed from the browser, with the page on `localhost` and the files of v0.1.0-rc1.
  Without erasing, it came back into the network by itself; after erasing, it was set up anew.
  With v0.1.0 from the published page, without erasing: slot 1 ran before, and the board came back into the network from slot 0.
  With v0.1.1 from the published page, without erasing: the board came back into the network by itself.
  An image built on the computer from the commit of v0.1.1 went over the air into slot 0 of a board with a 2C72, on the battery, and it was back in the network with it.
  Not tried: `-full.bin` on a board.

## To find out on a board

- Whether the scope is found again when a program was connected while it went.
  Without a program it is, with a 2C72: once after the cable was pulled and put back, and once after the scope was turned off and on.
  `*IDN?` was answered at once, and the bridge did not restart.
- How much of the processor the USB driver takes while the scope has nothing to send: it asks again at once after each NAK.
  If the WiFi suffers, USB goes to the second core.
- The power that the board takes from the cell with the WiFi on.
- The sleep: that it does not come on a charger, that BOOT ends it, and that BOOT does not lead to the bootloader.
- The current in the sleep.
  The WS2812 and the divider stay connected to the supply, and may take more than the chip.
- Whether any voltage reaches VBUS when the board runs from `B+` or `3V3`.

## The power of the transmitter

On the board that was tried, with its antenna soldered on the wrong way round, the access point was heard at 2 dBm, at -53 to -68 dBm nearby, and fell silent at 8.5 dBm and at 20 dBm, which is the default.
Going back to 2 dBm brought it back, so it was the power and not the time.
Reception worked at any of them.
The board also got hot, so the processor runs at 80 MHz.
The antenna is the likely reason, but this is not confirmed; the supply is another.
The antenna has since been soldered on the right way round.
So the firmware now transmits at 7 dBm, two levels above the least: the driver has 2, 5, 7, 8.5, 11 dBm and more, up to 20 dBm.
At 7 dBm it was tried on that board, and it works; the levels above were not tried since the antenna was turned round.

The bridge asks for TCP segments of 512 bytes, so that packets have 552 at the most; up to v0.1.0 it was 216, for packets of 256.
Before the 216, replies of about 540 bytes and more did not arrive, and connections were slow or failed.
Whether the short segments cured that is not known: with the board put up again, segments of 1400 bytes worked just as well.

## The rate of the frames

Measured with `WAV:FRAM?` and a 2C72, one channel at 200 ns/div and `SYST:REM ON`, 10 s for each number.

With segments of 512 bytes instead of 216, at -30 dBm before and -44 dBm after, a frame of 3 KB arrives in 38 ms to 39 ms instead of 41 ms.
That makes 16.0 to 17.1 frames a second instead of 16.4 to 16.5, and with a second query sent ahead 22.4 instead of 21.0.
So the size of the segments is not what limits the rate.
With the processor at 160 MHz instead of 80 MHz a frame arrives in 35 ms, 18.5 a second, and 24.2 with a query ahead.
With the flash at 80 MHz instead of 40 MHz too, both in DIO, it is 27 ms, 21.6 and 25.7 a second in two runs, and 31 with a query ahead.
So the code that waits for the flash is a good part of the time.
The clock of the flash is in the header of the bootloader: an update over the air does not change it.
With the code that carries the USB bytes in SRAM too it is 24 ms, 29.3 to 29.8 a second, and 36 with a query ahead.
Without `SYST:REM ON` it is 21 a second, as before that.
27 KB of code are there, and of the 51 KB that are left for the stack about 8 KB were used while a program read frames.
How much the setup and an update over the air use was not measured.
The setup was tried on a board before v0.1.1, and it works.
With that and the processor back at 80 MHz it is 27 ms, 26 a second, and 32.5 with a query ahead.
So it stays at 80 MHz, for the battery; the current was not measured at either.
The firmware now sets the flash to QIO itself, so that the header of the bootloader does not matter and an update over the air brings it.
The chip of the board is `464016`, and its bit QE was set already.
At 40 MHz a frame takes 27 ms, 24 a second and 32.2 with a query ahead, as with DIO at 80 MHz.
At 80 MHz it is 25 ms to 26 ms, 24.5 and 27.4 a second in two runs, and 34.5 with a query ahead.
Updates over the air went from DIO to QIO at 40 MHz and from there to QIO at 80 MHz, with the network still saved.
Not tried: a chip without QE set, and one that refuses it, which is to stay in DIO.

## Several access points

In a network with several access points the board was once at -80 dBm and minutes before at -25 to -48 dBm.
Since then it searches before it connects and takes the strongest: on a board it was at -25 to -29 dBm after that.
Whether the board was in the same place each time was not written down.

On 2026-12-31 the board had a bad time of more than an hour, at -51 to -53 dBm for most of it:
with a program at work 10 to 25 % of the pings to it were lost and none of those to another ESP32 in the network, and a script got 4 to 18 frames a second.
Later, with the same firmware and nothing moved, none was lost, at the same signal, and hantek2xx2-gui got 31 frames a second.
The access point of the bad time is not known: since then `bssid` and `channel` of the status tell it, tried on a board.
With USB on the second core short queries lost fewer packets then, but the frames did not come faster, with and without polling in place of sleep.
So that is not in the firmware.

## The battery

GPIO3 is wired to a divider on the board that was tried; the other pins from GPIO1 to GPIO10 are free.
With a cell at 3.68 V, by a multimeter, GPIO3 had 1.698 V, so the loss before a divider by two is taken as 0.28 V.
That was measured once, at one voltage, and the loss changes with the current: the limits are right to about 0.1 V.
With USB plugged in the input shows the 5 V of USB and not the cell:
it had 2.527 V then, which is half of 5.05 V, and the status page said that the board is powered from USB.
So the divider is by two, and the loss is on the way from the cell only.
SuperMini boards come from several makers.
On one without the divider the input floats and reads close to nothing, which counts as not measured: the WiFi stays on.

The page shows the battery as an icon with four segments and its voltage, without percent: the curve for those was a guess.
The segments go on at 3.45, 3.52, 3.61 and 3.82 V, as in hantek2xx2-fw for a scope of kind 3, where each is a quarter of the time that two 18650 cells lasted.
No discharge was recorded with this board; it draws less, so a segment may stay longer than a quarter of the time.
The icon was tried in Chromium against a made-up bridge at all five levels, and on a board.

With the WiFi off the processor still runs, so the cell goes on being used, only slower, until the board sleeps after a minute.

## Limits

- The TCP port has no password: everybody on the network can control the scope.
- HTTP is not encrypted, so the token can be read by who can listen in the network.
  Without a token everybody in the network can put another firmware on the board, and that can read the password of the WiFi.
- Images are not signed: the hash only tells that one is whole.
- The access point of the setup is open, so the password of the WiFi goes through the air unencrypted during the setup.
  A fixed WPA2 password would close that.
- A network with WPA3 alone is not supported by the settings of esp-radio that are used.
- Only IPv4.
- The origins that may use the WebSocket are fixed in the firmware; the virtual scope has `--origin` for others.
