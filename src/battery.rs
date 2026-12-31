//! What the voltage at the battery input means.

/// Below this the WiFi goes off, in mV at the cell.
const LOW: u16 = 3400;
/// From here on it goes on again. A cell recovers once the load is gone:
/// with one limit for both the bridge would go on and off.
const GOOD: u16 = 3600;
/// How long it has to be below or above: the load changes all the time.
const SETTLE_MS: u64 = 10_000;

/// The input is behind a divider by two, and that behind a diode. The loss
/// was measured on one board: 3.68 V at the cell, 1.698 V at the input.
const DIODE: u16 = 280;
/// Less than this is not a cell that the board could run from.
const LEAST: u16 = 2500;
/// More than this is not a cell at all but the 5 V of USB.
const MOST: u16 = 4400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Power {
    /// The input tells nothing: a board without the divider.
    #[default]
    Unknown,
    Usb,
    /// The voltage of the cell in mV.
    Battery(u16),
}

impl Power {
    /// From the voltage at the input in mV.
    pub fn from_input(mv: u16) -> Self {
        match mv.saturating_mul(2).saturating_add(DIODE) {
            ..LEAST => Power::Unknown,
            mv @ LEAST..=MOST => Power::Battery(mv),
            _ => Power::Usb,
        }
    }

    /// Whether the radio may start. After it went off for a low cell
    /// (`was_low`) only once the cell is good again.
    pub fn enough(self, was_low: bool) -> bool {
        match self {
            Power::Battery(mv) => mv >= if was_low { GOOD } else { LOW },
            Power::Unknown | Power::Usb => true,
        }
    }

    /// About how full the cell is, in percent; the curve is that of a usual
    /// LiPo cell without load.
    pub fn percent(self) -> Option<u8> {
        const CURVE: [(u16, u8); 9] = [
            (3300, 0),
            (3600, 8),
            (3700, 20),
            (3750, 35),
            (3800, 48),
            (3900, 65),
            (4000, 80),
            (4100, 92),
            (4200, 100),
        ];
        let Power::Battery(mv) = self else {
            return None;
        };
        let Some(above) = CURVE.iter().position(|&(v, _)| v >= mv) else {
            return Some(100);
        };
        let Some(below) = above.checked_sub(1) else {
            return Some(0);
        };
        let ((v0, p0), (v1, p1)) = (CURVE[below], CURVE[above]);
        let part = u32::from(mv - v0) * u32::from(p1 - p0) / u32::from(v1 - v0);
        Some(p0 + part as u8)
    }
}

/// Tells when to switch the radio off or on.
pub struct Monitor {
    low: bool,
    /// Since when the voltage asks for the other state.
    since: Option<u64>,
}

impl Monitor {
    pub const fn new(low: bool) -> Self {
        Monitor { low, since: None }
    }

    /// Takes the power at the time `ms`, and gives whether the cell is low.
    pub fn update(&mut self, power: Power, ms: u64) -> bool {
        if power.enough(self.low) != self.low {
            self.since = None;
        } else if ms - *self.since.get_or_insert(ms) >= SETTLE_MS {
            self.low = !self.low;
            self.since = None;
        }
        self.low
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_input() {
        assert_eq!(Power::from_input(1700), Power::Battery(3680));
        assert_eq!(Power::from_input(2432), Power::Usb);
        assert_eq!(Power::from_input(300), Power::Unknown);
        assert_eq!(Power::from_input(u16::MAX), Power::Usb);
    }

    #[test]
    fn percent_goes_up_with_the_voltage() {
        let percent = |mv| Power::Battery(mv).percent().unwrap();
        assert_eq!((percent(3000), percent(3800), percent(4300)), (0, 48, 100));
        assert!((3200..4300).all(|mv| percent(mv) <= percent(mv + 1)));
        assert_eq!(Power::Usb.percent(), None);
    }

    #[test]
    fn goes_off_only_when_it_stays_low() {
        let mut monitor = Monitor::new(false);
        assert!(!monitor.update(Power::Battery(3390), 0));
        assert!(!monitor.update(Power::Battery(3390), 9_000));
        assert!(!monitor.update(Power::Battery(3400), 9_500));
        assert!(!monitor.update(Power::Battery(3390), 10_000));
        assert!(!monitor.update(Power::Battery(3390), 19_999));
        assert!(monitor.update(Power::Battery(3390), 20_000));
    }

    #[test]
    fn comes_back_only_when_it_is_good() {
        let mut monitor = Monitor::new(true);
        assert!(monitor.update(Power::Battery(3590), 0));
        assert!(monitor.update(Power::Battery(3590), 60_000));
        assert!(monitor.update(Power::Usb, 61_000));
        assert!(!monitor.update(Power::Usb, 71_000));
    }

    #[test]
    fn an_unknown_one_never_stops_it() {
        let mut monitor = Monitor::new(false);
        assert!(!monitor.update(Power::Unknown, 0));
        assert!(!monitor.update(Power::Unknown, 100_000));
    }

    #[test]
    fn starts_again_only_when_it_is_good() {
        assert!(Power::Battery(3450).enough(false));
        assert!(!Power::Battery(3450).enough(true));
        assert!(!Power::Battery(3399).enough(false));
        assert!(Power::Battery(3600).enough(true));
    }
}
