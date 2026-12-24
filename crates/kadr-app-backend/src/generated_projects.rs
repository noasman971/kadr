//! Projects of any length, made of nothing but numbers: the tests compare the
//! ways of building a view on them, and the `edit_speed` example times edits.
//!
//! The clips are as different as a long edit's are (cuts and gaps, several
//! speeds, reversed clips, freeze frames, transitions, lent pictures,
//! keyframes, titles, sounds, blurs, cues), chosen by a generator that starts
//! from a given number: the same number always gives the same project. Their
//! media files do not exist.

use std::path::PathBuf;

use kadr_core::animation::{Interpolation, Keyframe};
use kadr_core::clip::{AnimatableProperty, PlaybackDirection, PlaybackSpeed};
use kadr_core::commands::{
    AddClip, AddEffect, AddSubtitleCues, AddTrack, ClipEdge, CreatedObject, CreatedObjectsExt,
    EditCommand, FreezeFrame, ImportMedia, SetClipDirection, SetClipSpeed, SetClipTransition,
    SetKeyframe, SetLentPictures, TrackPosition,
};
use kadr_core::effect::{
    EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur, TrackingConfidence,
};
use kadr_core::ids::{ClipId, MediaAssetId, TrackId};
use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::subtitle::TimedSubtitleCue;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_core::transition::{Transition, TransitionStyle};

/// How long each generated media file lasts.
const MEDIA_LENGTH_IN_SECONDS: u64 = 3_600;
/// Clips are cut on frames of this rate.
const FRAME_RATE: FrameRate = FrameRate::FPS_30;

/// How much of everything a generated project holds.
#[derive(Debug, Clone, Copy)]
pub struct ProjectShape {
    /// Clips on every track but the subtitles.
    pub clip_count: usize,
    /// Cues, on one subtitle track.
    pub cue_count: usize,
    /// Minutes of blur, one sample a frame, over the first clips' files.
    pub blurred_minutes: usize,
    /// Where the generator starts.
    pub seed: u64,
}

/// SplitMix64: a small generator, good enough to vary clips.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A number below `limit`.
    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    /// True `count` times in `total`.
    fn chance(&mut self, count: u64, total: u64) -> bool {
        self.below(total) < count
    }
}

/// The project being made. Commands are applied without the check of the whole
/// project each one gets in a session: thousands of them would take minutes.
/// Tests open the result, which checks it once.
struct ProjectMaker {
    project: Project,
    numbers: Numbers,
    videos: Vec<MediaAssetId>,
    sounds: Vec<MediaAssetId>,
}

impl ProjectMaker {
    /// Applies `command`, and says why when it cannot be: the generator only
    /// asks for changes that are possible.
    fn apply(&mut self, mut command: impl EditCommand) -> Vec<CreatedObject> {
        match command.apply(&mut self.project) {
            Ok(created) => created,
            Err(error) => panic!("{}: {error}", command.label()),
        }
    }

    fn import(&mut self, name: String, kind: MediaKind) -> MediaAssetId {
        let has_picture = kind != MediaKind::Audio;
        let created = self.apply(ImportMedia::new(MediaAssetDescription {
            file_path: PathBuf::from(format!("Z:/kadr-generated-media/{name}")),
            display_name: name,
            kind,
            duration: Some(TimeSpan::from_whole_seconds(MEDIA_LENGTH_IN_SECONDS)),
            picture_size: has_picture.then_some(PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            }),
            frame_rate: has_picture.then_some(FRAME_RATE),
            audio_format: Some(AudioFormat {
                sample_rate_in_hertz: 48_000,
                channel_count: 2,
            }),
        }));
        created
            .first_media_asset_id()
            .unwrap_or(MediaAssetId::from_raw(0))
    }

    fn add_track(&mut self, kind: TrackKind) -> TrackId {
        let created = self.apply(AddTrack::new(kind, TrackPosition::Top));
        created.first_track_id().unwrap_or(TrackId::from_raw(0))
    }

    fn add_clip(&mut self, command: AddClip) -> ClipId {
        let created = self.apply(command);
        created.first_clip_id().unwrap_or(ClipId::from_raw(0))
    }

    /// Where clip `clip_id` ends.
    fn end_of(&self, clip_id: ClipId) -> Timestamp {
        self.project
            .timeline()
            .find_clip(clip_id)
            .map_or(Timestamp::ZERO, |(_, clip)| clip.timeline_end())
    }

    /// `count` clips of `track_id`, touching each other but for a gap one time
    /// in `gap_every`. Returns them.
    fn fill_track(
        &mut self,
        track_id: TrackId,
        count: usize,
        gap_every: u64,
        media: &[MediaAssetId],
    ) -> Vec<ClipId> {
        let mut clip_ids = Vec::with_capacity(count);
        let mut start = Timestamp::ZERO;
        for _ in 0..count {
            if self.numbers.chance(1, gap_every) {
                start = FRAME_RATE.frame_start_at_or_after(
                    start + TimeSpan::from_milliseconds(500 + self.numbers.below(2_000)),
                );
            }
            let media_id = media[self.numbers.below(media.len() as u64) as usize];
            // Some clips end with their file: nothing left past their cut.
            let length_in_frames = 20 + self.numbers.below(100);
            let last_frame = MEDIA_LENGTH_IN_SECONDS * 30;
            let first_frame = if self.numbers.chance(1, 8) {
                last_frame - length_in_frames
            } else {
                self.numbers.below(last_frame - 200)
            };
            let clip_id = self.add_clip(AddClip::media(
                track_id,
                media_id,
                FRAME_RATE.timestamp_of_frame(first_frame),
                FRAME_RATE.timestamp_of_frame(first_frame + length_in_frames),
                start,
            ));
            self.vary_time_of(clip_id);
            start = self.end_of(clip_id);
            clip_ids.push(clip_id);
        }
        clip_ids
    }

    /// Changes the speed or the direction of some clips.
    fn vary_time_of(&mut self, clip_id: ClipId) {
        if self.numbers.chance(1, 10) {
            let speed = PlaybackSpeed::from_fraction(3, 2);
            self.apply(SetClipSpeed::new(
                clip_id,
                speed.unwrap_or(PlaybackSpeed::NORMAL),
            ));
        }
        if self.numbers.chance(1, 20) {
            self.apply(SetClipDirection::new(clip_id, PlaybackDirection::Reversed));
        }
    }

    /// Gives some clips transitions, lent pictures and keyframes.
    fn vary_pictures_of(&mut self, clip_ids: &[ClipId]) {
        for clip_id in clip_ids {
            let fade = Transition {
                style: TransitionStyle::Fade,
                duration: TimeSpan::from_milliseconds(100 + self.numbers.below(200)),
            };
            if self.numbers.chance(1, 5) {
                self.apply(SetClipTransition::new(
                    *clip_id,
                    ClipEdge::Start,
                    Some(fade),
                ));
            }
            if self.numbers.chance(1, 15) {
                self.apply(SetClipTransition::new(*clip_id, ClipEdge::End, Some(fade)));
            }
            if self.numbers.chance(1, 15) {
                let lent = TimeSpan::from_milliseconds(200);
                self.apply(SetLentPictures::new(*clip_id, lent));
            }
            if self.numbers.chance(1, 6) {
                for step in 0..4 {
                    self.apply(SetKeyframe::new(
                        *clip_id,
                        AnimatableProperty::Scale,
                        Keyframe {
                            time_offset: TimeSpan::from_milliseconds(step * 100),
                            value: 1.0 + step as f32 * 0.1,
                            interpolation_to_next: Interpolation::Linear,
                        },
                    ));
                }
            }
        }
    }

    /// `count` titles on `track_id`, with gaps.
    fn add_titles(&mut self, track_id: TrackId, count: usize) {
        for index in 0..count {
            let start = Timestamp::from_whole_seconds(index as u64 * 7);
            let duration = TimeSpan::from_whole_seconds(3 + self.numbers.below(5));
            let words = format!("Title {index}\nand its second line");
            self.add_clip(AddClip::text(track_id, words, duration, start));
        }
    }

    /// A blur of `minutes` on `clip_id`, one sample a frame around the clip's
    /// part of the file, as a tracker's path of a hand-held shot.
    fn blur(&mut self, clip_id: ClipId, minutes: usize) {
        let (first_shown, _) = match self.project.timeline().find_clip(clip_id) {
            Some((_, clip)) => (clip.source_time_at(clip.timeline_start), clip),
            None => return,
        };
        let first_shown = first_shown.unwrap_or(Timestamp::ZERO);
        let first_frame = FRAME_RATE.frame_index_at(first_shown);
        let region_samples: Vec<RegionSample> = (0..minutes as u64 * 60 * 30)
            .map(|index| RegionSample {
                source_time: FRAME_RATE.timestamp_of_frame(first_frame + index),
                region: PixelRegion {
                    left_in_pixels: 400.0 + self.numbers.below(20_000) as f32 / 97.0,
                    top_in_pixels: 300.0 + self.numbers.below(20_000) as f32 / 89.0,
                    width_in_pixels: 120.0 + self.numbers.below(1_000) as f32 / 83.0,
                    height_in_pixels: 150.0 + self.numbers.below(1_000) as f32 / 79.0,
                },
                confidence: if index % 200 < 5 {
                    TrackingConfidence::Uncertain
                } else {
                    TrackingConfidence::Confident
                },
                origin: if index == 0 {
                    RegionSampleOrigin::UserSelection
                } else {
                    RegionSampleOrigin::Tracker
                },
            })
            .collect();
        let mut blur = TrackedBlur::with_default_style();
        blur.region_samples = region_samples.into();
        self.apply(AddEffect::new(clip_id, EffectKind::TrackedBlur(blur)));
    }

    fn add_cues(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let style =
            kadr_core::subtitle::SubtitleStyle::for_canvas(self.project.settings().canvas_size);
        let track =
            AddTrack::new(TrackKind::Subtitle, TrackPosition::Top).with_subtitle_style(style);
        let track_id = self
            .apply(track)
            .first_track_id()
            .unwrap_or(TrackId::from_raw(0));
        let cues = (0..count as u64)
            .map(|index| TimedSubtitleCue {
                start: Timestamp::from_milliseconds(index * 2_000),
                end: Timestamp::from_milliseconds(index * 2_000 + 1_500 + (index % 3) * 250),
                text: format!("Words said at cue {index},\n<i>on two lines</i>"),
            })
            .collect();
        self.apply(AddSubtitleCues::new(track_id, cues));
    }
}

/// A valid project of `shape`: a main track of touching clips (three quarters
/// of them), a second video track with gaps, sounds, titles, and cues.
pub fn generated_project(shape: &ProjectShape) -> Project {
    let mut maker = ProjectMaker {
        project: Project::new(ProjectSettings::landscape_1080p()),
        numbers: Numbers(shape.seed),
        videos: Vec::new(),
        sounds: Vec::new(),
    };
    let file_count = (shape.clip_count / 10).clamp(2, 50);
    for index in 0..file_count {
        let video = maker.import(format!("video {index}.mp4"), MediaKind::Video);
        maker.videos.push(video);
        let sound = maker.import(format!("sound {index}.mp3"), MediaKind::Audio);
        maker.sounds.push(sound);
    }
    let (videos, sounds) = (maker.videos.clone(), maker.sounds.clone());
    let on_main_track = shape.clip_count * 3 / 4;
    let elsewhere = (shape.clip_count - on_main_track) / 3;

    let main_track = maker.add_track(TrackKind::Video);
    let main_clips = maker.fill_track(main_track, on_main_track, 40, &videos);
    maker.vary_pictures_of(&main_clips);
    let second_track = maker.add_track(TrackKind::Video);
    let second_clips = maker.fill_track(second_track, elsewhere, 3, &videos);
    maker.vary_pictures_of(&second_clips);
    let sound_track = maker.add_track(TrackKind::Audio);
    maker.fill_track(sound_track, elsewhere, 4, &sounds);
    let title_track = maker.add_track(TrackKind::Video);
    maker.add_titles(
        title_track,
        shape.clip_count - on_main_track - 2 * elsewhere,
    );
    maker.add_cues(shape.cue_count);

    // Blurs of three minutes at most: the longest a clip here needs.
    let mut minutes_left = shape.blurred_minutes;
    for clip_id in main_clips.iter().step_by(2) {
        if minutes_left == 0 {
            break;
        }
        let minutes = minutes_left.min(3);
        maker.blur(*clip_id, minutes);
        minutes_left -= minutes;
    }
    if let Some(clip_id) = main_clips.get(1) {
        let start = maker
            .project
            .timeline()
            .find_clip(*clip_id)
            .map_or(Timestamp::ZERO, |(_, clip)| clip.timeline_start);
        maker.apply(FreezeFrame::new(
            *clip_id,
            FRAME_RATE.frame_start_at_or_after(start + TimeSpan::from_milliseconds(200)),
            TimeSpan::from_whole_seconds(1),
        ));
    }
    maker.project
}
