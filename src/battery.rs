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

/// The icon has one segment more from each of these, in mV at the cell. They
/// are those of hantek2xx2-fw for a scope of kind 3 (`CORRECTED_STEPS`): a
/// quarter each of the time that its two 18650 cells last. With the smaller
/// current of this board a cell has a little more voltage at the same charge.
const SEGMENTS: [u16; 4] = [3450, 3520, 3610, 3820];
/// How far above a step the voltage has to be for a segment more, so that
/// one does not blink.
const HYSTERESIS: u16 = 30;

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

    /// How many of the four segments of the battery icon are filled, `shown`
    /// being those it has now.
    pub fn level(self, shown: Option<u8>) -> Option<u8> {
        let Power::Battery(mv) = self else {
            return None;
        };
        let above = |mv: u16| SEGMENTS.iter().filter(|&&step| mv >= step).count() as u8;
        let level = above(mv);
        Some(match shown {
            Some(shown) if level > shown => above(mv - HYSTERESIS).max(shown),
            _ => level,
        })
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
    fn fills_the_segments() {
        let level = |mv| Power::Battery(mv).level(None).unwrap();
        assert_eq!([3449, 3450, 3520, 3610, 3819].map(level), [0, 1, 2, 3, 3]);
        assert_eq!([3820, 3870, 4200].map(level), [4, 4, 4]);
        assert_eq!(Power::Usb.level(Some(2)), None);
        assert_eq!(Power::Unknown.level(None), None);
    }

    #[test]
    fn a_segment_does_not_blink() {
        let level = |mv, shown| Power::Battery(mv).level(Some(shown)).unwrap();
        assert_eq!((level(3819, 4), level(3820, 3)), (3, 3));
        assert_eq!((level(3849, 3), level(3850, 3)), (3, 4));
        // More than one at a time: to the one it is well above.
        assert_eq!(level(3820, 0), 3);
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
