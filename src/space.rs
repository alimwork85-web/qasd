//! Low disk space: when a drive is worth a notice, and when it was already told.

/// How full a drive is, in bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    pub letter: char,
    pub free: u64,
    pub total: u64,
}

/// A drive is low under this much free, or under a tenth of it if it is small.
const LOW: u64 = 10 << 30;

fn low_line(total: u64) -> u64 {
    LOW.min(total / 10)
}

/// The drives to tell about now: low, and not in `told`. A drive leaves `told` once it is well
/// above the line (half as much again), so one that hovers around it is told once, not each time.
/// A drive that isn't there (unplugged) stays as it was.
pub fn due(drives: &[Space], told: &mut Vec<char>) -> Vec<Space> {
    told.retain(|c| drives.iter().find(|d| d.letter == *c).is_none_or(|d| d.free < low_line(d.total) / 2 * 3));
    drives.iter().filter(|d| d.free < low_line(d.total) && !told.contains(&d.letter)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn at(letter: char, free: u64, total: u64) -> Space {
        Space { letter, free: free * GB, total: total * GB }
    }

    /// One look at the drives; what is due counts as told. The letters told now.
    fn look(drives: &[Space], told: &mut Vec<char>) -> String {
        let now: String = due(drives, told).iter().map(|d| d.letter).collect();
        told.extend(now.chars());
        now
    }

    #[test]
    fn a_low_drive_is_told_once_until_it_recovers() {
        let mut told = Vec::new();
        assert_eq!(look(&[at('C', 60, 500)], &mut told), "", "plenty");
        assert_eq!(look(&[at('C', 10, 500)], &mut told), "", "on the line is not under it");
        assert_eq!(look(&[at('C', 9, 500)], &mut told), "C", "low");
        assert_eq!(look(&[at('C', 9, 500)], &mut told), "", "still low");
        assert_eq!(look(&[at('C', 2, 500)], &mut told), "", "lower still");
        assert_eq!(look(&[at('C', 12, 500)], &mut told), "", "a little freed");
        assert_eq!(look(&[at('C', 9, 500)], &mut told), "", "hovering around the line");
        assert_eq!(look(&[at('C', 15, 500)], &mut told), "", "recovered");
        assert!(told.is_empty());
        assert_eq!(look(&[at('C', 9, 500)], &mut told), "C", "low again");
    }

    #[test]
    fn drives_are_told_apart() {
        let mut told = Vec::new();
        assert_eq!(look(&[at('C', 5, 500), at('D', 300, 2000)], &mut told), "C");
        assert_eq!(look(&[at('C', 5, 500), at('D', 8, 2000)], &mut told), "D");
        assert_eq!(look(&[at('C', 50, 500), at('D', 8, 2000)], &mut told), "");
        assert_eq!(told, ['D']);
        assert_eq!(look(&[at('C', 5, 500), at('E', 1, 500)], &mut Vec::new()), "CE", "both at once");
    }

    #[test]
    fn an_unplugged_drive_is_not_told_again_when_it_returns() {
        let mut told = Vec::new();
        assert_eq!(look(&[at('E', 3, 1000)], &mut told), "E");
        assert_eq!(look(&[], &mut told), "");
        assert_eq!(look(&[at('E', 3, 1000)], &mut told), "");
    }

    #[test]
    fn a_small_drive_is_low_at_a_tenth() {
        assert_eq!(look(&[at('C', 7, 64)], &mut Vec::new()), "", "7 of 64 is over a tenth");
        assert_eq!(look(&[at('C', 6, 64)], &mut Vec::new()), "C");
        assert_eq!(look(&[Space { letter: 'X', free: 0, total: 0 }], &mut Vec::new()), "", "no size: unknown");
        assert_eq!(look(&[Space { letter: 'X', free: 0, total: 500 * GB }], &mut Vec::new()), "X", "full to the last byte");
    }
}
