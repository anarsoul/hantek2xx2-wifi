//! The pages of the setup, the page of the bridge and the status for it.

use core::fmt::{Display, Formatter, Result, Write};

use crate::battery::Power;
use crate::network::{Invalid, List};

/// The page of the bridge. It asks for `json` by itself.
pub const BRIDGE: &str = concat!(
    "<!DOCTYPE html><html lang=en><meta charset=utf-8>\
     <meta name=viewport content='width=device-width,initial-scale=1'><title>Hantek WiFi</title>\
     <style>",
    include_str!("page/style.css"),
    "</style>",
    include_str!("page/bridge.html")
);

/// The start of the pages of the setup. They work without scripts: what
/// phones open by themselves may not run any.
const HEAD: &str = concat!(
    "<!DOCTYPE html><html lang=en><meta charset=utf-8>\
     <meta name=viewport content='width=device-width,initial-scale=1'><title>Hantek WiFi</title>\
     <style>",
    include_str!("page/style.css"),
    "</style><main><header><h1>Hantek WiFi</h1></header><section>"
);

/// Text in HTML, also inside quotes.
struct Text<'a>(&'a str);

impl Display for Text<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        for c in self.0.chars() {
            match c {
                '&' => f.write_str("&amp;")?,
                '<' => f.write_str("&lt;")?,
                '>' => f.write_str("&gt;")?,
                '"' => f.write_str("&quot;")?,
                '\'' => f.write_str("&#39;")?,
                c => f.write_char(c)?,
            }
        }
        Ok(())
    }
}

/// The form. `host` is the name the bridge will have on the network.
pub fn form(to: &mut impl Write, host: &str, networks: &List, wrong: Option<Invalid>) -> Result {
    to.write_str(HEAD)?;
    match wrong {
        Some(Invalid::Ssid) => to.write_str("<p class=bad>Choose a network or type its name.")?,
        Some(Invalid::Password) => {
            to.write_str("<p class=bad>A password has 8 to 63 characters, or none.")?;
        }
        None => {}
    }
    to.write_str("<h2>Choose a network</h2><form method=post action=/save>")?;
    for found in networks.iter() {
        let ssid = Text(&found.ssid);
        let open = if found.open { ", open" } else { "" };
        write!(
            to,
            "<label class=net><input type=radio name=found value=\"{ssid}\"><span>{ssid}</span>\
             <small>{} dBm{open}</small></label>",
            found.signal
        )?;
    }
    write!(
        to,
        "<label>Another network<input type=text name=ssid maxlength=32 autocapitalize=none></label>\
         <label>Password<input type=password name=password maxlength=64></label>\
         <button>Save and connect</button></form><p><a href=/scan>Search again</a></section>\
         <p>The scope will be at <b>{}.local</b>, port 5025.",
        Text(host)
    )
}

/// After the network was saved.
pub fn saved(to: &mut impl Write, host: &str, ssid: &str) -> Result {
    write!(
        to,
        "{HEAD}<p>Saved. The bridge restarts and connects to <b>{}</b>.\
         <p>The scope will be at <b>{}.local</b>, port 5025.\
         <p>If the LED blinks red, the network was not found or the password is wrong: \
         press BOOT to come back here.",
        Text(ssid),
        Text(host)
    )
}

/// The network could not be written to the flash.
pub fn failed(to: &mut impl Write) -> Result {
    write!(to, "{HEAD}<p class=bad>The network could not be saved.")
}

/// The access point that the bridge is connected to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub bssid: [u8; 6],
    pub channel: u8,
}

/// Its address, as it is written on access points.
struct Address([u8; 6]);

impl Display for Address {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "\"{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}\"")
    }
}

/// What the status tells.
pub struct Report<'a> {
    pub version: &'a str,
    /// The slot in the flash that it runs from.
    pub slot: Option<u8>,
    /// In seconds.
    pub uptime: u64,
    pub host: &'a str,
    pub ssid: &'a str,
    pub address: [u8; 4],
    /// In dBm.
    pub signal: Option<i8>,
    /// The access point: a network can have several.
    pub point: Option<Point>,
    /// The name of the scope at the USB port.
    pub scope: Option<&'a str>,
    /// A program is connected.
    pub busy: bool,
    /// A new firmware is being written.
    pub updating: bool,
    pub power: Power,
    /// The filled segments of the battery icon, 0 to 4.
    pub level: Option<u8>,
    /// The voltage at the battery input in mV.
    pub input: u16,
    /// A token is set.
    pub token: bool,
    /// Bytes of the stack that were never used since the start.
    pub stack_free: usize,
    /// How the flash is read, and its chip.
    pub flash: &'a str,
}

/// Text in a string of JSON.
struct Json<'a>(&'a str);

impl Display for Json<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.write_char('"')?;
        for c in self.0.chars() {
            match c {
                '"' | '\\' => write!(f, "\\{c}")?,
                c if c < ' ' => write!(f, "\\u{:04x}", c as u32)?,
                c => f.write_char(c)?,
            }
        }
        f.write_char('"')
    }
}

/// What may not be there, in JSON.
struct Maybe<T>(Option<T>);

impl<T: Display> Display for Maybe<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match &self.0 {
            Some(value) => value.fmt(f),
            None => f.write_str("null"),
        }
    }
}

/// The status in JSON, for the page and for programs.
pub fn json(to: &mut impl Write, report: &Report) -> Result {
    let [a, b, c, d] = report.address;
    let (power, battery) = match report.power {
        Power::Unknown => ("unknown", None),
        Power::Usb => ("usb", None),
        Power::Battery(mv) => ("battery", Some(mv)),
    };
    write!(
        to,
        "{{\"version\":{},\"slot\":{},\"uptime\":{},\"host\":{},\"ssid\":{},\"address\":\"{a}.{b}.{c}.{d}\",\
         \"signal\":{},\"bssid\":{},\"channel\":{},\"scope\":{},\"busy\":{},\"updating\":{},\"power\":\"{power}\",\
         \"battery_mv\":{},\"battery_level\":{},\"input_mv\":{},\"token\":{},\"stack_free\":{},\"flash\":{}}}",
        Json(report.version),
        Maybe(report.slot),
        report.uptime,
        Json(report.host),
        Json(report.ssid),
        Maybe(report.signal),
        Maybe(report.point.map(|point| Address(point.bssid))),
        Maybe(report.point.map(|point| point.channel)),
        Maybe(report.scope.map(Json)),
        report.busy,
        report.updating,
        Maybe(battery),
        Maybe(report.level),
        report.input,
        report.token,
        report.stack_free,
        Json(report.flash),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Found;

    #[test]
    fn a_name_cannot_leave_its_place() {
        let mut list = List::new();
        list.add(Found {
            ssid: "\"><script>'&".try_into().unwrap(),
            signal: -50,
            open: true,
        });
        let mut page = String::new();
        form(&mut page, "hantek-1234", &list, None).unwrap();
        assert!(!page.contains("<script"));
        assert!(page.contains("value=\"&quot;&gt;&lt;script&gt;&#39;&amp;\""));
        assert!(page.contains("-50 dBm, open"));
        assert!(page.contains("hantek-1234.local"));
    }

    #[test]
    fn tells_what_is_wrong() {
        let mut page = String::new();
        form(&mut page, "h", &List::new(), Some(Invalid::Password)).unwrap();
        assert!(page.contains("8 to 63"));
    }

    fn report(scope: Option<&str>, signal: Option<i8>, power: Power) -> String {
        let report = Report {
            version: "0.1.0+abc",
            slot: Some(1),
            uptime: 61,
            host: "hantek-1234",
            ssid: "a\"\\\n<b",
            address: [10, 0, 0, 7],
            signal,
            point: signal.map(|_| Point {
                bssid: [0x80, 0x69, 0x1a, 0, 0x0b, 0xcc],
                channel: 9,
            }),
            scope,
            busy: false,
            updating: false,
            power,
            level: power.level(None),
            input: 1700,
            token: true,
            stack_free: 34432,
            flash: "QIO 40 MHz",
        };
        let mut text = String::new();
        json(&mut text, &report).unwrap();
        text
    }

    #[test]
    fn tells_the_status() {
        assert_eq!(
            report(Some("Hantek 2C72"), Some(-65), Power::Battery(3678)),
            r#"{"version":"0.1.0+abc","slot":1,"uptime":61,"host":"hantek-1234","ssid":"a\"\\\u000a<b","#
                .to_owned()
                + r#""address":"10.0.0.7","signal":-65,"bssid":"80:69:1a:00:0b:cc","channel":9,"#
                + r#""scope":"Hantek 2C72","busy":false,"#
                + r#""updating":false,"power":"battery","battery_mv":3678,"battery_level":3,"#
                + r#""input_mv":1700,"token":true,"stack_free":34432,"flash":"QIO 40 MHz"}"#
        );
    }

    #[test]
    fn tells_what_is_not_there() {
        let text = report(None, None, Power::Usb);
        for part in [
            r#""signal":null,"bssid":null,"channel":null"#,
            r#""scope":null"#,
            r#""power":"usb","battery_mv":null,"battery_level":null"#,
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn loads_nothing_from_elsewhere() {
        assert!(!BRIDGE.contains("src=") && !BRIDGE.contains("://"));
    }
}
