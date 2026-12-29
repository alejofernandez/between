//! How often a shared session sends the files of its page, over time (US-071).
//! They are all that a request without a proof can get, so one limit holds for
//! everybody. Between does not look at addresses.
use std::time::Duration;
use tokio::time::Instant;

/// The limit is kept as the time it takes to earn a file: 5 files each second.
const PER_FILE: Duration = Duration::from_millis(200);
/// The most files that can be saved, which is also the amount at the start. The
/// page has 5 files, so 12 visits can start at once.
const MAX_FILES: u32 = 60;

#[derive(Default)]
pub(super) struct FileLimit {
    /// When all files that were sent are earned.
    earned: Option<Instant>,
}

impl FileLimit {
    /// Count one file, or refuse it without counting it. The error is the seconds
    /// until a file can be sent, rounded up.
    pub(super) fn take(&mut self, now: Instant) -> Result<(), u64> {
        let earned = self.earned.map_or(now, |earned| earned.max(now)) + PER_FILE;
        let missing = (earned - now).saturating_sub(PER_FILE * MAX_FILES);
        if !missing.is_zero() {
            return Err(missing.as_secs() + u64::from(missing.subsec_nanos() > 0));
        }
        self.earned = Some(earned);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // SR-31: full, empty, partly earned, and never more than the maximum.
    #[test]
    fn files_are_saved_up_to_a_maximum() {
        let start = Instant::now();
        let take =
            |limit: &mut FileLimit, now| (0..100).take_while(|_| limit.take(now).is_ok()).count();
        let mut limit = FileLimit::default();
        assert_eq!(take(&mut limit, start), 60);
        assert_eq!(limit.take(start), Err(1));
        let nanosecond = Duration::from_nanos(1);
        assert_eq!(limit.take(start + PER_FILE - nanosecond), Err(1));
        assert_eq!(take(&mut limit, start + PER_FILE), 1);
        assert_eq!(take(&mut limit, start + 11 * PER_FILE - nanosecond), 9);
        assert_eq!(take(&mut limit, start + 11 * PER_FILE), 1);
        // An earlier instant earns nothing.
        assert_eq!(limit.take(start), Err(3));
        let later = start + Duration::from_secs(100_000);
        assert_eq!(take(&mut limit, later), 60);
    }
}
