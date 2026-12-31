//! When the board has had nothing to do for so long that it goes to sleep.

/// Counts the time without anything to do.
pub struct Idle {
    /// How long there has to be nothing to do, in ms.
    patience: u64,
    since: Option<u64>,
}

impl Idle {
    pub const fn new(patience: u64) -> Self {
        Idle {
            patience,
            since: None,
        }
    }

    /// Takes whether there is nothing to do at the time `ms`, and gives
    /// whether that lasted long enough to sleep.
    pub fn update(&mut self, idle: bool, ms: u64) -> bool {
        if !idle {
            self.since = None;
            return false;
        }
        ms - *self.since.get_or_insert(ms) >= self.patience
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeps_after_its_patience() {
        let mut idle = Idle::new(60_000);
        assert!(!idle.update(true, 1_000));
        assert!(!idle.update(true, 60_999));
        assert!(idle.update(true, 61_000));
    }

    #[test]
    fn something_to_do_starts_the_time_again() {
        let mut idle = Idle::new(60_000);
        assert!(!idle.update(true, 0));
        assert!(!idle.update(false, 59_000));
        assert!(!idle.update(true, 60_000));
        assert!(!idle.update(true, 119_999));
        assert!(idle.update(true, 120_000));
    }

    #[test]
    fn never_sleeps_with_something_to_do() {
        let mut idle = Idle::new(60_000);
        assert!((0..3600).all(|s| !idle.update(false, s * 1000)));
    }
}
