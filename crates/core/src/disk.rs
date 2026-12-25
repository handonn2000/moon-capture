//! Decides when the disk is too full to go on.

/// Below this, the user is warned.
const LOW: u64 = 2_000_000_000;

/// Below this, the recording is stopped while the file can still be closed.
const FULL: u64 = 500_000_000;

/// How much room is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiskSpace {
    /// Enough for hours.
    Fine,
    /// Less than 2 GB.
    Low,
    /// Less than 500 MB. A recording must stop or must not start.
    Full,
}

impl DiskSpace {
    /// Judges a number of free bytes.
    #[must_use]
    pub fn of(free: u64) -> Self {
        match free {
            ..FULL => Self::Full,
            FULL..LOW => Self::Low,
            _ => Self::Fine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits() {
        assert_eq!(DiskSpace::of(0), DiskSpace::Full);
        assert_eq!(DiskSpace::of(500_000_000), DiskSpace::Low);
        assert_eq!(DiskSpace::of(2_000_000_000), DiskSpace::Fine);
    }
}
