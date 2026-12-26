//! How many unchanged lines one session may read, over time (ADR 0036).
use std::time::{Duration, Instant};

/// The allowance is kept as the time it takes to earn it: 5 lines each second.
const PER_LINE: Duration = Duration::from_millis(200);
/// The most lines that can be saved, which is also the amount at the start.
const MAX_LINES: u32 = 2000;
/// A request costs at least this many lines, because each one computes a diff.
const MIN_COST: u32 = 20;
/// The shortest wait after the first refusal. Each later refusal doubles it.
const FIRST_WAIT: Duration = Duration::from_secs(5);
/// The longest wait. It also limits what the viewer accepts.
pub(super) const MAX_WAIT: Duration = Duration::from_secs(300);
/// The shortest wait halves for each such time without a refusal.
const FORGIVE: Duration = Duration::from_secs(300);
/// Requests during a wait, in one session, that end it.
const MAX_EARLY: u32 = 5;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The seconds until a request can be answered, rounded up.
    Wait(u64),
    /// The session must end.
    End,
}

#[derive(Default)]
pub(super) struct Allowance {
    /// The latest instant seen. An earlier one counts as this one.
    latest: Option<Instant>,
    /// The time still needed to earn all lines that were read.
    owed: Duration,
    /// The end of the last wait.
    until: Option<Instant>,
    /// The last refusal, and the shortest wait that applied to it.
    refused: Option<(Instant, Duration)>,
    early: u32,
}

impl Allowance {
    /// Charge one request, or refuse it without a charge. During a wait, every
    /// request is refused.
    pub(super) fn take(&mut self, lines: u32, now: Instant) -> Result<(), Refusal> {
        let latest = self.latest.unwrap_or(now);
        let now = now.max(latest);
        self.latest = Some(now);
        self.owed = self.owed.saturating_sub(now - latest);

        let remaining = self
            .until
            .map_or(Duration::ZERO, |until| until.saturating_duration_since(now));
        let owed = self.owed + PER_LINE * lines.max(MIN_COST);
        let missing = owed.saturating_sub(PER_LINE * MAX_LINES);
        if remaining.is_zero() && missing.is_zero() {
            self.owed = owed;
            return Ok(());
        }
        if !remaining.is_zero() {
            self.early += 1;
            if self.early >= MAX_EARLY {
                return Err(Refusal::End);
            }
        }
        let shortest = self.shortest_wait(now);
        self.refused = Some((now, shortest));
        // A new refusal never ends an earlier wait sooner.
        let wait = missing.max(shortest).max(remaining);
        self.until = Some(now + wait);
        let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
        Err(Refusal::Wait(seconds))
    }

    /// The shortest wait of a refusal at this instant.
    fn shortest_wait(&self, now: Instant) -> Duration {
        let Some((at, mut shortest)) = self.refused else {
            return FIRST_WAIT;
        };
        let mut quiet = now.saturating_duration_since(at);
        while quiet >= FORGIVE && shortest >= FIRST_WAIT {
            quiet -= FORGIVE;
            shortest /= 2;
        }
        if shortest < FIRST_WAIT {
            FIRST_WAIT
        } else {
            (shortest * 2).min(MAX_WAIT)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const WAIT: fn(u64) -> Result<(), Refusal> = |seconds| Err(Refusal::Wait(seconds));

    /// An allowance without a line left, and never refused.
    fn empty(now: Instant) -> Allowance {
        let mut allowance = Allowance::default();
        for _ in 0..4 {
            assert_eq!(allowance.take(500, now), Ok(()));
        }
        allowance
    }

    // SR-32: full, empty, partly earned, and never more than the maximum.
    #[test]
    fn lines_are_saved_up_to_a_maximum() {
        let start = Instant::now();
        // The exact time that each number of lines needs.
        for (lines, seconds) in [(500, 100), (499, 100), (496, 100), (495, 99), (26, 6)] {
            let mut allowance = empty(start);
            assert_eq!(allowance.take(lines, start), WAIT(seconds), "{lines}");
        }
        let exact = start + 100 * SECOND;
        let early = exact - Duration::from_nanos(1);
        // The missing nanosecond rounds up, but the first wait is longer.
        assert_eq!(empty(start).take(500, early), WAIT(5));
        assert_eq!(empty(start).take(500, exact), Ok(()));
        let mut partial = empty(start);
        assert_eq!(partial.take(300, start + 60 * SECOND), Ok(()));
        assert_eq!(partial.take(100, start + 60 * SECOND), WAIT(20));
        // Much later it is full, and not more than full.
        let later = start + 100_000 * SECOND;
        for _ in 0..4 {
            assert_eq!(partial.take(500, later), Ok(()));
        }
        assert_eq!(partial.take(1, later), WAIT(5));
    }

    #[test]
    fn a_small_request_costs_twenty_lines() {
        let start = Instant::now();
        let mut allowance = Allowance::default();
        for _ in 0..100 {
            assert_eq!(allowance.take(1, start), Ok(()));
        }
        assert_eq!(allowance.take(1, start), WAIT(5));
    }

    // An instant before the latest one earns nothing, now or later.
    #[test]
    fn an_earlier_instant_earns_nothing() {
        let start = Instant::now() + 1000 * SECOND;
        let mut allowance = Allowance::default();
        for _ in 0..3 {
            assert_eq!(allowance.take(500, start), Ok(()));
        }
        assert_eq!(allowance.take(500, start - 500 * SECOND), Ok(()));
        assert_eq!(allowance.take(500, start), WAIT(100));
    }

    /// Spend everything, so that the next request is refused, and refuse it.
    fn refused(allowance: &mut Allowance, now: Instant) -> u64 {
        for _ in 0..=MAX_LINES / 20 {
            match allowance.take(20, now) {
                Ok(()) => (),
                Err(Refusal::Wait(seconds)) => return seconds,
                Err(Refusal::End) => panic!("not early"),
            }
        }
        panic!("no limit")
    }

    #[test]
    fn each_refusal_doubles_the_shortest_wait() {
        let mut now = Instant::now();
        let mut allowance = Allowance::default();
        for seconds in [5, 10, 20, 40, 80, 160, 300, 300, 300] {
            assert_eq!(refused(&mut allowance, now), seconds);
            now += Duration::from_secs(seconds);
        }
    }

    #[test]
    fn the_shortest_wait_halves_with_time() {
        let start = Instant::now();
        let raised = || {
            let mut now = start;
            let mut allowance = Allowance::default();
            for seconds in [5, 10, 20, 40, 80] {
                assert_eq!(refused(&mut allowance, now), seconds);
                now += Duration::from_secs(seconds);
            }
            // The instant of the last refusal, of 80 seconds.
            (allowance, now - 80 * SECOND)
        };
        for (after, seconds) in [
            (80, 160),
            (299, 160),
            (300, 80),
            (599, 80),
            (600, 40),
            (900, 20),
            (1200, 10),
            (1500, 5),
            (100_000, 5),
        ] {
            let (mut allowance, last) = raised();
            let now = last + after * SECOND;
            assert_eq!(refused(&mut allowance, now), seconds, "after {after}");
        }
    }

    #[test]
    fn a_wait_refuses_a_request_that_the_allowance_covers() {
        let start = Instant::now();
        let mut allowance = empty(start);
        assert_eq!(allowance.take(500, start), WAIT(100));
        // 90 seconds earned 450 lines. The next wait is at least 10 seconds.
        assert_eq!(allowance.take(20, start + 90 * SECOND), WAIT(10));
        assert_eq!(allowance.take(20, start + 100 * SECOND), Ok(()));
        // Asking again never shortens a wait.
        let mut allowance = empty(start);
        assert_eq!(allowance.take(500, start), WAIT(100));
        assert_eq!(allowance.take(20, start + SECOND), WAIT(99));
        // The refused requests cost nothing.
        assert_eq!(allowance.take(500, start + 100 * SECOND), Ok(()));
    }

    #[test]
    fn the_fifth_early_request_ends_the_session() {
        let start = Instant::now();
        let mut allowance = empty(start);
        assert_eq!(allowance.take(20, start), WAIT(5));
        for seconds in [10, 20, 40] {
            assert_eq!(allowance.take(20, start), WAIT(seconds));
        }
        // They count together, however far apart they are.
        let later = start + 10_000 * SECOND;
        assert_eq!(refused(&mut allowance, later), 5);
        assert_eq!(allowance.take(20, later + 4 * SECOND), WAIT(10));
        assert_eq!(allowance.take(20, later + 13 * SECOND), Err(Refusal::End));
    }

    // A viewer that waits for the reported seconds is never early.
    #[test]
    fn a_patient_viewer_is_never_early() {
        let mut now = Instant::now();
        let mut allowance = Allowance::default();
        let mut refusals = 0;
        for request in 0..5000_u32 {
            now += Duration::from_millis(u64::from(request * 7919 % 700));
            match allowance.take(1 + request * 104_729 % 500, now) {
                Ok(()) => (),
                Err(Refusal::Wait(seconds)) => {
                    refusals += 1;
                    assert!((1..=MAX_WAIT.as_secs()).contains(&seconds));
                    now += Duration::from_secs(seconds);
                }
                Err(Refusal::End) => panic!("request {request} was early"),
            }
        }
        assert!(refusals > 500);
    }
}
