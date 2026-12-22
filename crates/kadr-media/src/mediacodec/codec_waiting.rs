//! How long codecs are waited for: one that gives nothing ([`StallWatch`]), and
//! one that cannot start yet ([`start_with_retries`]).
//!
//! Nothing here calls Android, so the decisions are tested on the development
//! machine.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// How long one wait for a codec buffer lasts.
pub(crate) const CODEC_POLL_TIMEOUT: Duration = Duration::from_millis(10);
/// A codec that produces nothing for this long is considered stuck.
pub(crate) const STALLED_CODEC_TIMEOUT: Duration = Duration::from_secs(10);
/// The most one wait counts for. Codecs are polled every [`CODEC_POLL_TIMEOUT`]: a
/// much longer gap between two looks is the app's, frozen in the background, and
/// says nothing about the codec.
const LONGEST_COUNTED_WAIT: Duration = Duration::from_millis(100);
/// The waits before a codec that did not start is asked again: about a second in
/// all. Phones run few codecs at once, and one that is closing frees its place
/// within a moment.
const WAITS_BEFORE_STARTING_AGAIN: [Duration; 4] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(300),
    Duration::from_millis(400),
];

/// Watches a codec loop and reports a codec that stopped making progress.
pub(crate) struct StallWatch {
    /// How long the codec may give nothing.
    limit: Duration,
    /// How long it has been waited for since it last did something.
    waited: Cell<Duration>,
    /// When the loop last looked.
    last_look: Cell<Instant>,
}

impl StallWatch {
    /// Starts watching now, for [`STALLED_CODEC_TIMEOUT`].
    pub(crate) fn new() -> Self {
        Self::with_limit(STALLED_CODEC_TIMEOUT)
    }

    /// Starts watching now a codec that may give nothing for `limit`.
    pub(crate) fn with_limit(limit: Duration) -> Self {
        Self {
            limit,
            waited: Cell::new(Duration::ZERO),
            last_look: Cell::new(Instant::now()),
        }
    }

    /// Records that the codec did something.
    pub(crate) fn record_progress(&mut self) {
        self.waited.set(Duration::ZERO);
        self.last_look.set(Instant::now());
    }

    /// Fails when the codec was waited for longer than the limit with no progress.
    /// Called after each wait.
    ///
    /// # Errors
    ///
    /// Returns a message naming `what` the codec was doing.
    pub(crate) fn check(&self, what: &str) -> Result<(), String> {
        self.check_at(Instant::now(), what)
    }

    fn check_at(&self, now: Instant, what: &str) -> Result<(), String> {
        let last_wait = now.saturating_duration_since(self.last_look.replace(now));
        self.waited
            .set(self.waited.get() + last_wait.min(LONGEST_COUNTED_WAIT));
        if self.waited.get() > self.limit {
            Err(format!(
                "the codec stopped responding while {what} (nothing for {} s)",
                self.limit.as_secs()
            ))
        } else {
            Ok(())
        }
    }
}

/// Why a codec did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartFailure {
    /// The phone has none for this format: asking again changes nothing.
    NoSuchCodec(String),
    /// It refused, perhaps because other codecs hold everything the phone has.
    Refused(String),
}

/// Starts a codec with `start`, asking again a few times over about a second when
/// it refuses. `wait` waits (a test's does not).
///
/// # Errors
///
/// Returns why the last try failed.
pub(crate) fn start_with_retries<Codec>(
    mut start: impl FnMut() -> Result<Codec, StartFailure>,
    mut wait: impl FnMut(Duration),
) -> Result<Codec, String> {
    let mut waits = WAITS_BEFORE_STARTING_AGAIN.into_iter();
    loop {
        match start() {
            Ok(codec) => return Ok(codec),
            Err(StartFailure::NoSuchCodec(reason)) => return Err(reason),
            Err(StartFailure::Refused(reason)) => match waits.next() {
                Some(duration) => wait(duration),
                None => return Err(reason),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks at the codec every [`CODEC_POLL_TIMEOUT`] for `duration`, from `start`.
    fn poll_for(
        stall_watch: &StallWatch,
        start: Instant,
        duration: Duration,
    ) -> Result<Instant, String> {
        let mut now = start;
        while now < start + duration {
            now += CODEC_POLL_TIMEOUT;
            stall_watch.check_at(now, "decoding")?;
        }
        Ok(now)
    }

    #[test]
    fn a_codec_that_gives_nothing_is_reported_after_the_limit() {
        let stall_watch = StallWatch::with_limit(Duration::from_secs(2));
        let start = stall_watch.last_look.get();
        let now = poll_for(&stall_watch, start, Duration::from_secs(2)).unwrap();
        let error = stall_watch
            .check_at(now + CODEC_POLL_TIMEOUT, "decoding")
            .unwrap_err();
        assert_eq!(
            error,
            "the codec stopped responding while decoding (nothing for 2 s)"
        );
    }

    #[test]
    fn progress_starts_the_count_again() {
        let mut stall_watch = StallWatch::new();
        let start = stall_watch.last_look.get();
        poll_for(&stall_watch, start, Duration::from_secs(9)).unwrap();
        stall_watch.record_progress();
        let start = stall_watch.last_look.get();
        poll_for(&stall_watch, start, Duration::from_secs(9)).unwrap();
    }

    #[test]
    fn a_time_the_app_was_frozen_is_not_the_codecs() {
        let stall_watch = StallWatch::new();
        let start = stall_watch.last_look.get();
        let now = poll_for(&stall_watch, start, Duration::from_secs(5)).unwrap();
        // The app is frozen for ten minutes in the middle of a wait.
        let thawed = now + Duration::from_secs(600);
        stall_watch.check_at(thawed, "decoding").unwrap();
        // A codec that is really stuck is still reported afterwards.
        let now = poll_for(&stall_watch, thawed, Duration::from_secs(4)).unwrap();
        poll_for(&stall_watch, now, Duration::from_secs(2)).unwrap_err();
    }

    /// Starts a codec that refuses `refusals` times, and gives the answer, how many
    /// times it was asked, and how long was waited.
    fn start_after(refusals: usize) -> (Result<usize, String>, usize, Duration) {
        let mut starts = 0;
        let mut waited = Duration::ZERO;
        let answer = start_with_retries(
            || {
                starts += 1;
                if starts > refusals {
                    Ok(starts)
                } else {
                    Err(StartFailure::Refused(format!("refusal {starts}")))
                }
            },
            |duration| waited += duration,
        );
        (answer, starts, waited)
    }

    #[test]
    fn a_codec_that_refuses_is_asked_again_for_about_a_second() {
        assert_eq!(start_after(0), (Ok(1), 1, Duration::ZERO));
        assert_eq!(start_after(2), (Ok(3), 3, Duration::from_millis(300)));
        assert_eq!(
            start_after(usize::MAX),
            (Err("refusal 5".to_string()), 5, Duration::from_secs(1))
        );
    }

    #[test]
    fn a_codec_the_phone_lacks_is_asked_once() {
        let mut starts = 0;
        let answer: Result<(), String> = start_with_retries(
            || {
                starts += 1;
                Err(StartFailure::NoSuchCodec("no decoder".to_string()))
            },
            |_| panic!("nothing to wait for"),
        );
        assert_eq!((answer, starts), (Err("no decoder".to_string()), 1));
    }
}
