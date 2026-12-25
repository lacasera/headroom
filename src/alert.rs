//! When to pop up. Kept free of clocks and disks so it can be tested.

pub const GB: u64 = 1_000_000_000;
const DAY: u64 = 24 * 60 * 60;

/// What was free, and when, the last time the popup came up by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Last {
    pub free: u64,
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Pop up, and remember this.
    Show(Last),
    /// There is room again, so the next drop counts as new.
    Forget,
    Wait,
}

/// Pops up when space first drops below `limit`, then only if 5 GB more goes or a day passes.
pub fn next(free: u64, limit: u64, now: u64, last: Option<Last>) -> Next {
    if free >= limit {
        // A little extra room, so hovering around the limit doesn't pop up again and again.
        return if last.is_some() && free >= limit + 2 * GB { Next::Forget } else { Next::Wait };
    }
    let again = last.is_none_or(|last| free + 5 * GB <= last.free || now >= last.at + DAY || now < last.at);
    if again { Next::Show(Last { free, at: now }) } else { Next::Wait }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 30 * GB;

    #[test]
    fn stays_quiet_with_room() {
        assert_eq!(next(31 * GB, LIMIT, 100, None), Next::Wait);
    }

    #[test]
    fn shows_once_then_waits() {
        let last = Last { free: 29 * GB, at: 100 };
        assert_eq!(next(29 * GB, LIMIT, 100, None), Next::Show(last));
        assert_eq!(next(28 * GB, LIMIT, 160, Some(last)), Next::Wait);
    }

    #[test]
    fn shows_again_after_five_more_gigabytes_or_a_day() {
        let last = Last { free: 29 * GB, at: 100 };
        assert!(matches!(next(24 * GB, LIMIT, 160, Some(last)), Next::Show(_)));
        assert!(matches!(next(29 * GB, LIMIT, 100 + DAY, Some(last)), Next::Show(_)));
    }

    #[test]
    fn hovering_around_the_limit_is_one_alert() {
        let last = Last { free: 29 * GB, at: 100 };
        assert_eq!(next(LIMIT + GB, LIMIT, 160, Some(last)), Next::Wait);
        assert_eq!(next(LIMIT + 2 * GB, LIMIT, 160, Some(last)), Next::Forget);
    }

    #[test]
    fn a_clock_set_back_does_not_silence_it() {
        assert!(matches!(next(29 * GB, LIMIT, 50, Some(Last { free: 29 * GB, at: 100 })), Next::Show(_)));
    }
}
