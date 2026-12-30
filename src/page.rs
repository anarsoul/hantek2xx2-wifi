//! The pages of the setup.

use core::fmt::{Display, Formatter, Result, Write};

use crate::network::{Invalid, List};

const HEAD: &str = "<!DOCTYPE html><html lang=en><meta charset=utf-8>\
<meta name=viewport content='width=device-width,initial-scale=1'><title>Hantek WiFi</title>\
<style>body{font:16px sans-serif;max-width:26em;margin:1em auto;padding:0 1em}\
label{display:block;padding:.5em 0}small{color:#666}\
input[type=text],input[type=password],button{font:inherit;width:100%;padding:.6em;\
box-sizing:border-box}button{margin-top:1em}.bad{color:#b00}</style><h1>Hantek WiFi</h1>";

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
    to.write_str("<form method=post action=/save>")?;
    for found in networks.iter() {
        let ssid = Text(&found.ssid);
        let open = if found.open { ", open" } else { "" };
        write!(
            to,
            "<label><input type=radio name=found value=\"{ssid}\"> {ssid} \
             <small>{} dBm{open}</small></label>",
            found.signal
        )?;
    }
    write!(
        to,
        "<label>Another network<input type=text name=ssid maxlength=32 autocapitalize=none></label>\
         <label>Password<input type=password name=password maxlength=64></label>\
         <button>Save</button></form><p><a href=/scan>Search again</a>\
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
}
