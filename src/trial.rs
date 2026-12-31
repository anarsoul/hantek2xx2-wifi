//! A firmware that came over the air is on trial until it has shown that it
//! can be reached: otherwise the one before comes back.

/// Bytes of a saved trial.
pub const SAVED: usize = 2;
/// How often it may start without being confirmed.
const STARTS: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trial {
    /// The number of the slot with the new firmware.
    pub slot: u8,
    /// How often it has started.
    pub starts: u8,
}

/// What a start has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing is on trial.
    Settled,
    /// Save this, and go on.
    Goes(Trial),
    /// Go back to the firmware before.
    Failed,
    /// The trial is over without the new firmware: the bootloader did not
    /// take it, or another one was flashed.
    Over,
}

impl Trial {
    pub fn new(slot: u8) -> Self {
        Trial { slot, starts: 0 }
    }

    pub fn to_bytes(self) -> [u8; SAVED] {
        [self.slot, self.starts]
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let &[slot, starts] = bytes else {
            return None;
        };
        Some(Trial { slot, starts })
    }
}

/// At a start from the slot `booted`, with the saved trial.
pub fn start(saved: Option<Trial>, booted: Option<u8>) -> Verdict {
    match saved {
        None => Verdict::Settled,
        Some(trial) if booted != Some(trial.slot) => Verdict::Over,
        Some(trial) if trial.starts >= STARTS => Verdict::Failed,
        Some(trial) => Verdict::Goes(Trial {
            starts: trial.starts + 1,
            ..trial
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_back_after_three_starts() {
        let mut saved = Trial::new(1);
        for starts in 1..=3 {
            let Verdict::Goes(trial) = start(Some(saved), Some(1)) else {
                panic!("start {starts}");
            };
            assert_eq!(trial.starts, starts);
            saved = Trial::from_bytes(&trial.to_bytes()).unwrap();
        }
        assert_eq!(start(Some(saved), Some(1)), Verdict::Failed);
    }

    #[test]
    fn only_the_slot_on_trial_counts() {
        assert_eq!(start(None, Some(1)), Verdict::Settled);
        assert_eq!(start(Some(Trial::new(1)), Some(0)), Verdict::Over);
        assert_eq!(start(Some(Trial::new(1)), None), Verdict::Over);
        assert_eq!(Trial::from_bytes(&[]), None);
    }
}
