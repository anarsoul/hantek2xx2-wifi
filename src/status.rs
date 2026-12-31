//! What the LED tells.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    /// The access point with the setup page is on.
    Setup,
    /// The battery is low, and the radio is off.
    LowBattery,
    /// In deep sleep.
    Asleep,
    /// Connecting to the WiFi network.
    Connecting,
    /// The WiFi network refuses the password or is not there.
    WifiFailed,
    /// No scope at the USB port.
    NoScope,
    /// Ready for a program to connect.
    Ready,
    /// A program is connected and bytes go through.
    Traffic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

const OFF: Colour = colour(0, 0, 0);

const fn colour(red: u8, green: u8, blue: u8) -> Colour {
    Colour { red, green, blue }
}

/// How it is with the WiFi network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wifi {
    Connecting,
    /// The last try failed; it goes on trying.
    Failed,
    /// With an address.
    Connected,
}

impl Status {
    /// The status of the bridge: what is missing first comes first.
    pub fn bridge(wifi: Wifi, scope: bool, traffic: bool) -> Self {
        match wifi {
            Wifi::Connecting => Status::Connecting,
            Wifi::Failed => Status::WifiFailed,
            Wifi::Connected if !scope => Status::NoScope,
            Wifi::Connected if traffic => Status::Traffic,
            Wifi::Connected => Status::Ready,
        }
    }

    /// The colour of the LED at `ms`, a time that counts up. The LED is far
    /// too bright at full power, so the numbers are low.
    pub fn colour(self, ms: u64) -> Colour {
        let (colour, half_period) = match self {
            // Short and seldom: it runs from what is left.
            Status::LowBattery if ms % 2000 < 100 => return colour(16, 0, 20),
            Status::LowBattery | Status::Asleep => return OFF,
            Status::Setup => (colour(0, 0, 24), 500),
            Status::Connecting => (colour(16, 10, 0), 250),
            Status::WifiFailed => (colour(24, 0, 0), 250),
            Status::NoScope => return colour(0, 10, 10),
            Status::Ready => return colour(0, 16, 0),
            Status::Traffic => (colour(0, 16, 0), 100),
        };
        if (ms / half_period).is_multiple_of(2) {
            colour
        } else {
            OFF
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_ones_do_not_blink() {
        for status in [Status::NoScope, Status::Ready] {
            assert!((0..3000).all(|ms| status.colour(ms) == status.colour(0)));
            assert_ne!(status.colour(0), OFF);
        }
    }

    #[test]
    fn dark_while_asleep() {
        assert!((0..3000).all(|ms| Status::Asleep.colour(ms) == OFF));
    }

    #[test]
    fn the_others_blink() {
        for (status, half) in [
            (Status::Setup, 500),
            (Status::Connecting, 250),
            (Status::WifiFailed, 250),
            (Status::Traffic, 100),
        ] {
            assert_ne!(status.colour(half - 1), OFF);
            assert_eq!(status.colour(half), OFF);
            assert_eq!(status.colour(2 * half), status.colour(0));
        }
    }

    #[test]
    fn the_first_that_is_missing() {
        use Wifi::*;
        assert_eq!(Status::bridge(Failed, false, false), Status::WifiFailed);
        assert_eq!(Status::bridge(Connecting, true, true), Status::Connecting);
        assert_eq!(Status::bridge(Connected, false, true), Status::NoScope);
        assert_eq!(Status::bridge(Connected, true, true), Status::Traffic);
        assert_eq!(Status::bridge(Connected, true, false), Status::Ready);
    }

    #[test]
    fn a_low_battery_flashes_seldom() {
        let on = (0..20_000).filter(|&ms| Status::LowBattery.colour(ms) != OFF);
        assert_eq!(on.count(), 1000);
    }
}
