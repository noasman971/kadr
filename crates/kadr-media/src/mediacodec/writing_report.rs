//! What the log says of each video written: how many pictures, by which encoder, and
//! where the time went.
//!
//! An export is as slow as its slowest step, and which one that is depends on the
//! phone: drawing the pictures, mixing the sound, or encoding them. Seen from the file
//! being written, the first two are the time until each picture and each piece of sound
//! came, the last one is the time taken to encode them. One line per file tells them
//! apart, for the app to log (`reading_report::send_line`). It names no file.
//!
//! Nothing here calls Android, so it is tested on the development machine.

use std::fmt;
use std::time::{Duration, Instant};

/// What a writer is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Given {
    /// The next picture, to encode.
    Picture,
    /// The next picture, already compressed, to copy.
    CopiedPicture,
    /// The next piece of sound.
    Sound,
}

/// The time spent on the pictures or on the sound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TimeSpent {
    /// Until each one came.
    waiting: Duration,
    /// Encoding them, waiting for the encoder included.
    encoding: Duration,
}

/// Follows a writer: when it is given something, and when it is done with it.
#[derive(Debug, Clone)]
pub(crate) struct WritingClock {
    started: Instant,
    /// When the writer was last given something, or done with it.
    last_change: Instant,
    pictures: TimeSpent,
    sound: TimeSpent,
    picture_count: u64,
    /// How many of them were copied.
    copied_picture_count: u64,
}

impl WritingClock {
    /// Starts now: the encoders are ready.
    pub(crate) fn start() -> Self {
        Self::start_at(Instant::now())
    }

    fn start_at(now: Instant) -> Self {
        Self {
            started: now,
            last_change: now,
            pictures: TimeSpent::default(),
            sound: TimeSpent::default(),
            picture_count: 0,
            copied_picture_count: 0,
        }
    }

    /// The writer is given something: until now, it waited for it.
    pub(crate) fn is_given(&mut self, given: Given) {
        self.is_given_at(given, Instant::now());
    }

    fn is_given_at(&mut self, given: Given, now: Instant) {
        let waited = self.time_since_last_change(now);
        self.time_spent_on(given).waiting += waited;
        if given != Given::Sound {
            self.picture_count += 1;
        }
        if given == Given::CopiedPicture {
            self.copied_picture_count += 1;
        }
    }

    /// The writer is done with what it was given.
    pub(crate) fn is_done_with(&mut self, given: Given) {
        self.is_done_with_at(given, Instant::now());
    }

    fn is_done_with_at(&mut self, given: Given, now: Instant) {
        let encoded = self.time_since_last_change(now);
        self.time_spent_on(given).encoding += encoded;
    }

    fn time_spent_on(&mut self, given: Given) -> &mut TimeSpent {
        match given {
            Given::Picture | Given::CopiedPicture => &mut self.pictures,
            Given::Sound => &mut self.sound,
        }
    }

    fn time_since_last_change(&mut self, now: Instant) -> Duration {
        let elapsed = now.saturating_duration_since(self.last_change);
        self.last_change = now;
        elapsed
    }

    /// The report of the file, finished now: `kind` ("export", "proxy") by
    /// `encoder_name`, `width` × `height`.
    pub(crate) fn report<'names>(
        self,
        kind: &'names str,
        encoder_name: &'names str,
        size: (usize, usize),
    ) -> WritingReport<'names> {
        self.report_at(kind, encoder_name, size, Instant::now())
    }

    fn report_at<'names>(
        self,
        kind: &'names str,
        encoder_name: &'names str,
        size: (usize, usize),
        now: Instant,
    ) -> WritingReport<'names> {
        WritingReport {
            kind,
            encoder_name,
            size,
            whole: now.saturating_duration_since(self.started),
            finishing: now.saturating_duration_since(self.last_change),
            clock: self,
        }
    }
}

/// How one file was written.
#[derive(Debug, Clone)]
pub(crate) struct WritingReport<'names> {
    kind: &'names str,
    encoder_name: &'names str,
    size: (usize, usize),
    /// From the encoders' start to the file's end.
    whole: Duration,
    /// From the last picture or sound to the file's end.
    finishing: Duration,
    clock: WritingClock,
}

impl fmt::Display for WritingReport<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (width, height) = self.size;
        let WritingClock {
            pictures,
            sound,
            picture_count,
            copied_picture_count,
            ..
        } = &self.clock;
        let seconds = self.whole.as_secs_f64();
        let pictures_per_second = if seconds > 0.0 {
            *picture_count as f64 / seconds
        } else {
            0.0
        };
        write!(
            formatter,
            "{} written: {width}x{height} by {}, {picture_count} pictures in {seconds:.2} s \
             ({pictures_per_second:.1} a second); until each picture came {:.2} s, encoding \
             them {:.2} s",
            self.kind,
            self.encoder_name,
            pictures.waiting.as_secs_f64(),
            pictures.encoding.as_secs_f64(),
        )?;
        if *sound != TimeSpent::default() {
            write!(
                formatter,
                "; until the sound came {:.2} s, encoding it {:.2} s",
                sound.waiting.as_secs_f64(),
                sound.encoding.as_secs_f64(),
            )?;
        }
        if *copied_picture_count > 0 {
            write!(formatter, "; {copied_picture_count} pictures copied")?;
        }
        write!(
            formatter,
            "; finishing {:.2} s",
            self.finishing.as_secs_f64()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves `now` forward and gives the new moment.
    fn after(now: &mut Instant, milliseconds: u64) -> Instant {
        *now += Duration::from_millis(milliseconds);
        *now
    }

    #[test]
    fn an_exports_time_is_told_step_by_step() {
        let mut now = Instant::now();
        let mut clock = WritingClock::start_at(now);
        for _ in 0..10 {
            clock.is_given_at(Given::Picture, after(&mut now, 30));
            clock.is_done_with_at(Given::Picture, after(&mut now, 8));
            clock.is_given_at(Given::Sound, after(&mut now, 2));
            clock.is_done_with_at(Given::Sound, after(&mut now, 1));
        }
        let end = after(&mut now, 90);

        let report = clock.report_at("export", "c2.phone.avc.encoder", (1920, 1080), end);

        assert_eq!(
            report.to_string(),
            "export written: 1920x1080 by c2.phone.avc.encoder, 10 pictures in 0.50 s (20.0 a \
             second); until each picture came 0.30 s, encoding them 0.08 s; until the sound came \
             0.02 s, encoding it 0.01 s; finishing 0.09 s"
        );
    }

    #[test]
    fn copied_pictures_are_counted_apart() {
        let mut now = Instant::now();
        let mut clock = WritingClock::start_at(now);
        for given in [Given::CopiedPicture, Given::CopiedPicture, Given::Picture] {
            clock.is_given_at(given, after(&mut now, 10));
            clock.is_done_with_at(given, after(&mut now, 0));
        }

        let report = clock.report_at("export", "an encoder", (1920, 1080), now);

        assert!(report.to_string().contains(" 3 pictures in 0.03 s"));
        assert!(report.to_string().contains("; 2 pictures copied;"));
    }

    #[test]
    fn a_proxy_has_no_sound_to_speak_of() {
        let mut now = Instant::now();
        let mut clock = WritingClock::start_at(now);
        clock.is_given_at(Given::Picture, after(&mut now, 40));
        clock.is_done_with_at(Given::Picture, after(&mut now, 10));

        let report = clock.report_at("proxy", "an encoder", (1280, 720), now);

        assert_eq!(
            report.to_string(),
            "proxy written: 1280x720 by an encoder, 1 pictures in 0.05 s (20.0 a second); until \
             each picture came 0.04 s, encoding them 0.01 s; finishing 0.00 s"
        );
    }

    #[test]
    fn a_file_finished_at_once_divides_by_nothing() {
        let now = Instant::now();
        let report = WritingClock::start_at(now).report_at("export", "-", (2, 2), now);
        assert!(
            report
                .to_string()
                .contains("0 pictures in 0.00 s (0.0 a second)")
        );
    }
}
