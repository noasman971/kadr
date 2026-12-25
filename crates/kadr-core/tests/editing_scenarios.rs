//! End-to-end editing scenarios, using only the public API of `kadr-core`.
//!
//! These tests play the role of the desktop app and of Claude: they build a real
//! project with commands, undo and redo everything, save and reload it.

// The helper functions below build test projects: if a step fails, panicking
// with the error is exactly how the test should fail. Clippy only exempts
// functions marked `#[test]`, so the exemption is extended to the whole file.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use kadr_core::animation::{BezierCurve, BezierHandle, Interpolation, Keyframe};
use kadr_core::beat_markers::{BeatMarker, BeatMarkers};
use kadr_core::clip::{
    AnimatableProperty, ClipContent, FrozenFrame, PlaybackDirection, PlaybackSpeed,
};
use kadr_core::color::Color;
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, ClipEdge, CreatedObjectsExt, EditCommand, ImportMedia, MoveClip,
    RemoveClip, ReplaceEffect, SetBeatMarkers, SetClipDirection, SetClipFlip, SetClipPropertyValue,
    SetClipSpeed, SetClipSpeedRamp, SetClipText, SetClipTransition, SetKeyframe, SetLentPictures,
    SetSoundEffects, SetSoundFades, SetSpeedKeepsPitch, SetTextAnimation, SetTextLoopAnimation,
    SplitClip, TrackPosition, TrimClip,
};
use kadr_core::commands::{
    AddSubtitleCues, SetClipBackgroundFill, SetClipBlendMode, SetSubtitleStyle,
};
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::cuts::{TransitionSelection, find_cuts};
use kadr_core::effect::{
    BlurOffStretch, BlurShape, BlurStyle, CameraPathSample, ColorAdjustment, ColorLut, EffectKind,
    HandPlacedBox, PixelRegion, RegionSample, RegionSampleOrigin, Sharpen, Stabilization,
    TrackedBlur, TrackingConfidence, Vignette,
};
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::project_file::{load_project_from_json, save_project_to_json};
use kadr_core::sound_effect::{Echo, VoicePreset};
use kadr_core::sound_fades::SoundFades;
use kadr_core::speed_ramp::SpeedRampPreset;
use kadr_core::subtitle::{SubtitleBackdrop, SubtitleStyle, TimedSubtitleCue};
use kadr_core::text_animation::{
    TextAnimation, TextAnimationStyle, TextLoopAnimation, TextLoopStyle,
};
use kadr_core::text_style::{
    BackgroundChanges, EffectChange, LetterCase, ShadowChanges, TextShadow, TextStyleChanges,
};
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_core::transition::{SlideDirection, Transition, TransitionStyle, ZoomDirection};
use kadr_core::validation::validate_project;

fn seconds(value: u64) -> Timestamp {
    Timestamp::from_whole_seconds(value)
}

fn interview_video() -> MediaAssetDescription {
    MediaAssetDescription {
        file_path: PathBuf::from("footage/interview.mp4"),
        display_name: "interview.mp4".to_string(),
        kind: MediaKind::Video,
        duration: Some(TimeSpan::from_whole_seconds(30)),
        picture_size: Some(PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        }),
        frame_rate: Some(FrameRate::FPS_30),
        audio_format: Some(AudioFormat {
            sample_rate_in_hertz: 48_000,
            channel_count: 2,
        }),
    }
}

fn background_music() -> MediaAssetDescription {
    MediaAssetDescription {
        file_path: PathBuf::from("music/calm.mp3"),
        display_name: "calm.mp3".to_string(),
        kind: MediaKind::Audio,
        duration: Some(TimeSpan::from_whole_seconds(120)),
        picture_size: None,
        frame_rate: None,
        audio_format: Some(AudioFormat {
            sample_rate_in_hertz: 44_100,
            channel_count: 2,
        }),
    }
}

/// Builds a short vertical video the way a user (or Claude) would:
/// two cuts of an interview, a speed-up, a blurred face, a fading title and music,
/// then (with phase 8) transitions, a text animation, a colour LUT, a title
/// sliding in on eased keyframes, subtitles, a stabilisation, a styled title,
/// sound fades on the music, a mirrored freeze frame, a blurred background
/// fill, sharpening, a vignette, a blend mode, a clip played backwards and a
/// speed curve, and (phase 8p) a telephone voice with an echo on the curved
/// cut, its pitch choice off (it applies once the cut plays at one speed
/// again), and the music's beats; one of the newer transitions at a cut, with
/// pictures lent by the clip before it (decision record 0154); last, a title
/// that rises letter by letter then floats (decision record 0155).
fn edit_a_vertical_interview(session: &mut EditSession) {
    edit_a_vertical_interview_before_text_loops(session);
    let title_clip_id = session
        .project()
        .timeline()
        .all_clips()
        .find_map(|(_, clip)| matches!(clip.content, ClipContent::Text(_)).then_some(clip.id))
        .unwrap();
    session
        .execute(SetTextAnimation::new(
            title_clip_id,
            ClipEdge::Start,
            Some(TextAnimation {
                style: TextAnimationStyle::RiseByLetter,
                duration: TimeSpan::from_milliseconds(700),
            }),
        ))
        .unwrap();
    session
        .execute(SetTextLoopAnimation::new(
            title_clip_id,
            Some(TextLoopAnimation {
                style: TextLoopStyle::Float,
                period: TextLoopStyle::Float.default_period(),
            }),
        ))
        .unwrap();
}

/// The same edit as it was possible before looping text animations (format
/// 14): with a newer transition style and pictures lent to it.
fn edit_a_vertical_interview_before_text_loops(session: &mut EditSession) {
    edit_a_vertical_interview_before_many_transitions(session);
    let (clip_before_id, clip_after_id) =
        find_cuts(session.project(), &TransitionSelection::WholeTimeline)
            .unwrap()
            .into_iter()
            .filter(kadr_core::cuts::Cut::takes_transition)
            .find_map(|cut| cut.clip_before_id.zip(Some(cut.clip_after_id)))
            .unwrap();
    session
        .execute(SetClipTransition::new(
            clip_after_id,
            ClipEdge::Start,
            Some(Transition {
                style: TransitionStyle::WhipPan {
                    direction: SlideDirection::Left,
                },
                duration: TimeSpan::from_milliseconds(600),
            }),
        ))
        .unwrap();
    session
        .execute(SetLentPictures::new(
            clip_before_id,
            TimeSpan::from_milliseconds(200),
        ))
        .unwrap();
}

/// The same edit as it was possible with fades, slides and zooms only
/// (format 13): with boxes placed by hand and stretches without blur.
fn edit_a_vertical_interview_before_many_transitions(session: &mut EditSession) {
    edit_a_vertical_interview_before_blur_boxes(session);
    // The face blur gets a box placed by hand at 3 s, and hides nothing from
    // 3.5 s, where the face has left the picture (decision record 0130).
    let (clip_id, effect_id, blur) = session
        .project()
        .timeline()
        .all_clips()
        .find_map(|(_, clip)| {
            clip.effects.iter().find_map(|effect| match &effect.kind {
                EffectKind::TrackedBlur(blur) => Some((clip.id, effect.id, blur.clone())),
                _ => None,
            })
        })
        .unwrap();
    let changed = blur
        .with_hand_placed_box(
            HandPlacedBox {
                source_time: seconds(3),
                region: PixelRegion {
                    left_in_pixels: 830.0,
                    top_in_pixels: 210.0,
                    width_in_pixels: 260.0,
                    height_in_pixels: 300.0,
                },
            },
            FrameRate::FPS_30,
        )
        .with_off_stretches_added(&[BlurOffStretch {
            start_source_time: Timestamp::from_milliseconds(3_500),
            end_source_time: None,
        }]);
    session
        .execute(ReplaceEffect::new(
            clip_id,
            effect_id,
            EffectKind::TrackedBlur(changed),
        ))
        .unwrap();
}

/// The same edit as it was possible before boxes placed by hand and
/// stretches without blur (format 12): with sound effects, the pitch choice
/// and beat markers.
fn edit_a_vertical_interview_before_blur_boxes(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8p(session);
    let interview_clips: Vec<ClipId> = session.project().timeline().tracks()[0]
        .clips()
        .iter()
        .map(|clip| clip.id)
        .collect();
    let curved_clip_id = interview_clips[1];
    session
        .execute(SetSoundEffects::new(
            curved_clip_id,
            VoicePreset::Telephone.sound_effects(),
        ))
        .unwrap();
    session
        .execute(AddEffect::new(
            curved_clip_id,
            EffectKind::Echo(Echo::DEFAULT),
        ))
        .unwrap();
    session
        .execute(SetSpeedKeepsPitch::new(curved_clip_id, false))
        .unwrap();
    let music_clip_id = session.project().timeline().tracks()[2].clips()[0].id;
    session
        .execute(SetBeatMarkers::new(
            music_clip_id,
            Some(BeatMarkers {
                analysed_source_start: Timestamp::ZERO,
                analysed_source_end: seconds(4),
                tempo_in_beats_per_minute: Some(120.0),
                beats: (0..8)
                    .map(|half_seconds| BeatMarker {
                        source_time: Timestamp::from_milliseconds(500 * half_seconds),
                        strength_fraction: if half_seconds % 2 == 0 { 1.0 } else { 0.5 },
                    })
                    .collect(),
            }),
        ))
        .unwrap();
}

/// The same edit as it was possible before phase 8p (format 11): with a clip
/// played backwards and a speed curve.
fn edit_a_vertical_interview_before_phase_8p(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8q(session);
    let interview_clip_ids: Vec<ClipId> = session.project().timeline().tracks()[0]
        .clips()
        .iter()
        .map(|clip| clip.id)
        .collect();
    // The steadied first cut plays backwards, its sound too; the second one
    // starts fast and settles to normal speed (it gets shorter).
    session
        .execute(SetClipDirection::new(
            interview_clip_ids[0],
            PlaybackDirection::Reversed,
        ))
        .unwrap();
    session
        .execute(SetClipSpeedRamp::new(
            interview_clip_ids[1],
            Some(SpeedRampPreset::FlashIn.shape()),
        ))
        .unwrap();
}

/// The same edit as it was possible before phase 8q (format 10): with sound
/// fades on the music, a mirrored freeze frame, and a blurred background fill,
/// sharpening, a vignette and a blend mode.
fn edit_a_vertical_interview_before_phase_8q(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8o(session);
    // The landscape interview fills the vertical canvas with a blurred copy
    // of itself, sharpened a little, with a vignette; the title is screened
    // over it.
    let interview_clip_ids: Vec<ClipId> = session.project().timeline().tracks()[0]
        .clips()
        .iter()
        .map(|clip| clip.id)
        .collect();
    let second_interview_clip_id = interview_clip_ids[1];
    session
        .execute(SetClipBackgroundFill::new(
            second_interview_clip_id,
            Some(BackgroundFill::BlurredCopy { blur_strength: 0.6 }),
        ))
        .unwrap();
    session
        .execute(AddEffect::new(
            second_interview_clip_id,
            EffectKind::Sharpen(Sharpen { amount: 0.25 }),
        ))
        .unwrap();
    session
        .execute(AddEffect::new(
            second_interview_clip_id,
            EffectKind::Vignette(Vignette {
                amount: 0.4,
                softness: Vignette::DEFAULT_SOFTNESS,
            }),
        ))
        .unwrap();
    let title_id = session.project().timeline().tracks()[1].clips()[0].id;
    session
        .execute(SetClipBlendMode::new(title_id, BlendMode::Screen))
        .unwrap();
}

/// The same edit as it was possible before phase 8o (format 9): with sound
/// fades on the music and a mirrored freeze frame.
fn edit_a_vertical_interview_before_phase_8o(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8m(session);
    // A small mirrored still of the interview above everything, from 1 s to
    // 3 s: a freeze frame of its fifth second on a track of its own.
    let interview_id = session.project().timeline().tracks()[0].clips()[0]
        .media_asset_id()
        .unwrap();
    let still_track_id = add_track(session, TrackKind::Video);
    let still_id = session
        .execute(AddClip::new(
            still_track_id,
            ClipContent::FrozenFrame(FrozenFrame {
                media_asset_id: interview_id,
                source_time: seconds(5),
                duration: TimeSpan::from_whole_seconds(2),
            }),
            seconds(1),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    session
        .execute(SetClipPropertyValue::new(
            still_id,
            AnimatableProperty::Scale,
            0.4,
        ))
        .unwrap();
    session
        .execute(SetClipFlip::new(still_id).horizontally(true))
        .unwrap();
}

/// The same edit as it was possible before phase 8m (format 8): with sound
/// fades on the music.
fn edit_a_vertical_interview_before_phase_8m(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8k(session);
    // The music rises over its first second and fades out over its last two.
    let music_clip_id = session.project().timeline().tracks()[2].clips()[0].id;
    session
        .execute(SetSoundFades::new(
            music_clip_id,
            SoundFades {
                fade_in: TimeSpan::from_whole_seconds(1),
                fade_out: TimeSpan::from_whole_seconds(2),
            },
        ))
        .unwrap();
}

/// The same edit as it was possible before phase 8k (format 7): with a styled
/// title.
fn edit_a_vertical_interview_before_phase_8k(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8l(session);
    // The title gets a look: bold capitals on a rounded box with a soft
    // shadow; the subtitles a shadow and a little letter spacing.
    let (title_id, title_words, title_style) = session
        .project()
        .timeline()
        .all_clips()
        .find_map(|(_, clip)| match &clip.content {
            ClipContent::Text(text) => Some((clip.id, text.text.clone(), text.style.clone())),
            ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => None,
        })
        .unwrap();
    let styled = TextStyleChanges {
        is_bold: Some(true),
        letter_case: Some(LetterCase::Uppercase),
        letter_spacing_in_pixels: Some(2.5),
        shadow: Some(EffectChange::Set(ShadowChanges::default())),
        background: Some(EffectChange::Set(BackgroundChanges {
            color: Some(Color::from_hex("#1E1E1ECC").unwrap()),
            ..BackgroundChanges::default()
        })),
        ..TextStyleChanges::default()
    }
    .applied_to(&title_style);
    session
        .execute(SetClipText::new(title_id, title_words).with_style(styled))
        .unwrap();
    let subtitle_track = session
        .project()
        .timeline()
        .subtitle_tracks()
        .next()
        .unwrap();
    let mut subtitle_style = subtitle_track.subtitle_style.clone().unwrap();
    subtitle_style.letter_spacing_in_pixels = 1.0;
    subtitle_style.shadow = Some(TextShadow::default_for_font_size(
        subtitle_style.font_size_in_pixels,
    ));
    let subtitle_track_id = subtitle_track.id;
    session
        .execute(SetSubtitleStyle::new(subtitle_track_id, subtitle_style))
        .unwrap();
}

/// The same edit as it was possible before phase 8l (format 6): with a
/// stabilisation.
fn edit_a_vertical_interview_before_phase_8l(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8d(session);
    // The first part of the interview was filmed by hand: steady it. A real
    // analysis stores one sample per frame of the clip and a second around it;
    // three hand-written frames are enough for the file format. The third frame
    // follows a cut, so its motion is not measured.
    let first_interview_clip_id = session.project().timeline().tracks()[0].clips()[0].id;
    let camera_sample =
        |frame_index: u64, shift_in_pixels: (f32, f32), rotation_in_degrees, scale_factor| {
            CameraPathSample {
                source_time: FrameRate::FPS_30.timestamp_of_frame(frame_index),
                shift_x_in_pixels: shift_in_pixels.0,
                shift_y_in_pixels: shift_in_pixels.1,
                rotation_in_degrees,
                scale_factor,
                motion_was_measured: frame_index == 61,
            }
        };
    let camera_path = vec![
        camera_sample(60, (0.0, 0.0), 0.0, 1.0),
        camera_sample(61, (1.25, -0.5), 0.125, 1.0001),
        camera_sample(62, (2.5, -1.0), 0.25, 1.0002),
    ];
    session
        .execute(AddEffect::new(
            first_interview_clip_id,
            EffectKind::Stabilization(Stabilization {
                smoothing_in_seconds: Stabilization::DEFAULT_SMOOTHING_IN_SECONDS,
                zoom_factor: 1.05,
                analysed_picture_size: PictureSize {
                    width_in_pixels: 1920,
                    height_in_pixels: 1080,
                },
                camera_path: camera_path.into(),
            }),
        ))
        .unwrap();
}

/// The same edit as it was possible before phase 8d (format 5): with
/// subtitles.
fn edit_a_vertical_interview_before_phase_8d(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8g(session);
    // Two subtitle cues on a track of their own, in white on a dark box.
    let subtitle_track_id = add_track(session, TrackKind::Subtitle);
    let cue = |start_millisecond, end_millisecond, text: &str| TimedSubtitleCue {
        start: Timestamp::from_milliseconds(start_millisecond),
        end: Timestamp::from_milliseconds(end_millisecond),
        text: text.to_string(),
    };
    session
        .execute(AddSubtitleCues::new(
            subtitle_track_id,
            vec![
                cue(1_000, 3_500, "So, how did it start?"),
                cue(3_500, 6_000, "<i>Honestly?</i>\nBy accident."),
            ],
        ))
        .unwrap();
    let mut style = SubtitleStyle::for_canvas(session.project().settings().canvas_size);
    style.backdrop = SubtitleBackdrop::Box {
        color: Color::from_hex("#000000B3").unwrap(),
    };
    session
        .execute(SetSubtitleStyle::new(subtitle_track_id, style))
        .unwrap();
}

/// The same edit as it was possible before phase 8g (format 4): the title
/// slides in on eased keyframes.
fn edit_a_vertical_interview_before_phase_8g(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8e(session);
    // The title slides in from the left, slowing down as it arrives, and grows
    // slightly along a hand-drawn curve: one undo step.
    let title_clip_id = session.project().timeline().tracks()[1].clips()[0].id;
    let keyframe = |at_milliseconds, value, interpolation_to_next| Keyframe {
        time_offset: TimeSpan::from_milliseconds(at_milliseconds),
        value,
        interpolation_to_next,
    };
    let grow_curve = Interpolation::CubicBezier(BezierCurve {
        start_handle: BezierHandle {
            time_fraction: 0.25,
            progress_fraction: 0.0,
        },
        end_handle: BezierHandle {
            time_fraction: 0.5,
            progress_fraction: 1.0,
        },
    });
    let slide_in: Vec<Box<dyn EditCommand>> = vec![
        Box::new(SetKeyframe::new(
            title_clip_id,
            AnimatableProperty::PositionX,
            keyframe(0, -600.0, Interpolation::EaseOut),
        )),
        Box::new(SetKeyframe::new(
            title_clip_id,
            AnimatableProperty::PositionX,
            keyframe(800, 0.0, Interpolation::Linear),
        )),
        Box::new(SetKeyframe::new(
            title_clip_id,
            AnimatableProperty::Scale,
            keyframe(0, 0.9, grow_curve),
        )),
        Box::new(SetKeyframe::new(
            title_clip_id,
            AnimatableProperty::Scale,
            keyframe(1_000, 1.0, Interpolation::Linear),
        )),
    ];
    session.execute_all("Slide the title in", slide_in).unwrap();
}

/// The same edit as it was possible before phase 8e (format 3).
fn edit_a_vertical_interview_before_phase_8e(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8c(session);
    // The second part of the interview gets a teal-and-orange look, at 80 %. The
    // path is written with forward slashes so the snapshot is the same on every
    // system; the rules do not look at the disk.
    let last_interview_clip_id = session.project().timeline().tracks()[0].clips()[1].id;
    session
        .execute(AddEffect::new(
            last_interview_clip_id,
            EffectKind::ColorLut(ColorLut {
                file_path: PathBuf::from("looks/teal_orange.cube"),
                strength_fraction: 0.8,
            }),
        ))
        .unwrap();
}

/// The same edit as it was possible before phase 8c (format 2).
fn edit_a_vertical_interview_before_phase_8c(session: &mut EditSession) {
    edit_a_vertical_interview_before_phase_8(session);
    let timeline = session.project().timeline();
    let interview_clip_ids: Vec<ClipId> = timeline.tracks()[0]
        .clips()
        .iter()
        .map(|clip| clip.id)
        .collect();
    let title_clip_id = timeline.tracks()[1].clips()[0].id;
    let transition = |style, duration_in_milliseconds| {
        Some(Transition {
            style,
            duration: TimeSpan::from_milliseconds(duration_in_milliseconds),
        })
    };

    // Fade in from black, push from the first cut to the second, zoom out at the end.
    session
        .execute(SetClipTransition::new(
            interview_clip_ids[0],
            ClipEdge::Start,
            transition(TransitionStyle::Fade, 500),
        ))
        .unwrap();
    session
        .execute(SetClipTransition::new(
            interview_clip_ids[1],
            ClipEdge::Start,
            transition(
                TransitionStyle::Slide {
                    direction: SlideDirection::Left,
                },
                400,
            ),
        ))
        .unwrap();
    session
        .execute(SetClipTransition::new(
            interview_clip_ids[1],
            ClipEdge::End,
            transition(
                TransitionStyle::Zoom {
                    direction: ZoomDirection::Out,
                },
                1_000,
            ),
        ))
        .unwrap();
    // The title is erased letter by letter when it leaves.
    session
        .execute(SetTextAnimation::new(
            title_clip_id,
            ClipEdge::End,
            Some(TextAnimation {
                style: TextAnimationStyle::TypeOn,
                duration: TimeSpan::from_milliseconds(800),
            }),
        ))
        .unwrap();
}

/// The same edit as it was possible before phase 8 (format 1).
fn edit_a_vertical_interview_before_phase_8(session: &mut EditSession) {
    let video_id = session
        .execute(ImportMedia::new(interview_video()))
        .unwrap()
        .first_media_asset_id()
        .unwrap();
    let music_id = session
        .execute(ImportMedia::new(background_music()))
        .unwrap()
        .first_media_asset_id()
        .unwrap();
    let video_track_id = add_track(session, TrackKind::Video);
    let title_track_id = add_track(session, TrackKind::Video);
    let music_track_id = add_track(session, TrackKind::Audio);

    // The interview from 2 s to 20 s, then cut out the part between 8 s and 11 s.
    let interview_clip_id = session
        .execute(AddClip::media(
            video_track_id,
            video_id,
            seconds(2),
            seconds(20),
            seconds(0),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    let middle_clip_id = split(session, interview_clip_id, seconds(6));
    let last_clip_id = split(session, middle_clip_id, seconds(9));
    session.execute(RemoveClip::new(middle_clip_id)).unwrap();
    session
        .execute(MoveClip::along_track(last_clip_id, seconds(6)))
        .unwrap();
    session
        .execute(SetClipSpeed::new(
            last_clip_id,
            PlaybackSpeed::from_multiplier(1.5).unwrap(),
        ))
        .unwrap();

    // Blur the interviewee's face on the first part, then store tracked regions.
    let blur_id = session
        .execute(AddEffect::new(
            interview_clip_id,
            EffectKind::TrackedBlur(TrackedBlur::with_default_style()),
        ))
        .unwrap()
        .first_effect_id()
        .unwrap();
    let tracked_blur = TrackedBlur {
        style: BlurStyle::Pixelate {
            block_size_in_pixels: 24,
        },
        shape: BlurShape::Ellipse,
        margin_in_percent: 25.0,
        edge_softness_in_pixels: 6.0,
        region_samples: vec![
            region_sample(
                2,
                800.0,
                RegionSampleOrigin::UserSelection,
                TrackingConfidence::Confident,
            ),
            region_sample(
                3,
                812.5,
                RegionSampleOrigin::Tracker,
                TrackingConfidence::Confident,
            ),
            region_sample(
                4,
                830.0,
                RegionSampleOrigin::Tracker,
                TrackingConfidence::Uncertain,
            ),
        ]
        .into(),
        hand_placed_boxes: Vec::new(),
        off_stretches: Vec::new(),
    };
    session
        .execute(ReplaceEffect::new(
            interview_clip_id,
            blur_id,
            EffectKind::TrackedBlur(tracked_blur),
        ))
        .unwrap();
    session
        .execute(AddEffect::new(
            last_clip_id,
            EffectKind::ColorAdjustment(ColorAdjustment {
                saturation_multiplier: 1.2,
                ..ColorAdjustment::NEUTRAL
            }),
        ))
        .unwrap();

    // A title fading in over one second, done as a single undo step.
    session
        .transaction("Add a fading title", |transaction| {
            let title_clip_id = transaction
                .execute(AddClip::text(
                    title_track_id,
                    "Meet Alex",
                    TimeSpan::from_whole_seconds(3),
                    seconds(0),
                ))?
                .first_clip_id()
                .expect("the title clip was created");
            for (at_second, opacity) in [(0, 0.0), (1, 1.0)] {
                transaction.execute(SetKeyframe::new(
                    title_clip_id,
                    AnimatableProperty::Opacity,
                    Keyframe {
                        time_offset: TimeSpan::from_whole_seconds(at_second),
                        value: opacity,
                        interpolation_to_next: Interpolation::EaseInOut,
                    },
                ))?;
            }
            Ok(())
        })
        .unwrap();

    // Quiet background music under the whole edit.
    let music_clip_id = session
        .execute(AddClip::media(
            music_track_id,
            music_id,
            seconds(0),
            seconds(12),
            seconds(0),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    session
        .execute(SetClipPropertyValue::new(
            music_clip_id,
            AnimatableProperty::Volume,
            0.3,
        ))
        .unwrap();
}

fn add_track(session: &mut EditSession, kind: TrackKind) -> TrackId {
    session
        .execute(AddTrack::new(kind, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap()
}

fn split(session: &mut EditSession, clip_id: ClipId, at: Timestamp) -> ClipId {
    session
        .execute(SplitClip::new(clip_id, at))
        .unwrap()
        .first_clip_id()
        .unwrap()
}

fn region_sample(
    at_second: u64,
    left_in_pixels: f32,
    origin: RegionSampleOrigin,
    confidence: TrackingConfidence,
) -> RegionSample {
    RegionSample {
        source_time: seconds(at_second),
        region: PixelRegion {
            left_in_pixels,
            top_in_pixels: 200.0,
            width_in_pixels: 180.0,
            height_in_pixels: 220.0,
        },
        confidence,
        origin,
    }
}

#[test]
fn a_full_edit_can_be_undone_and_redone_step_by_step() {
    let empty_project = Project::new(ProjectSettings::vertical_1080x1920());
    let mut session = EditSession::new(empty_project.clone()).unwrap();
    edit_a_vertical_interview(&mut session);
    let finished_project = session.project().clone();

    let mut undone_step_count = 0;
    while session.can_undo() {
        session.undo().unwrap();
        validate_project(session.project()).unwrap();
        undone_step_count += 1;
    }
    assert_eq!(session.project(), &empty_project);
    // 2 imports, 3 tracks, 1 clip, 2 splits, 1 removal, 1 move, 1 speed change,
    // 3 effect changes, 1 grouped title (with its 2 keyframes), 1 music clip, 1 volume,
    // 3 transitions, 1 text animation, 1 colour LUT, 1 grouped slide-in (4 keyframes),
    // 1 subtitle track, its 2 cues (one step) and its style, 1 stabilisation,
    // 1 pair of sound fades, 1 title style and 1 subtitle style, 1 track, a
    // freeze frame on it, its scale and its flip, 1 background fill, 1
    // sharpening, 1 vignette, 1 blend mode, 1 reversal and 1 speed curve, and
    // (phase 8p) 1 voice preset, 1 echo, 1 pitch choice and 1 set of beat
    // markers, 1 blur with a box placed by hand and a stretch without blur, and
    // 1 transition of a newer style with the pictures lent to it, and 1 letter by
    // letter entry and 1 loop of the title.
    assert_eq!(undone_step_count, 49);

    while session.can_redo() {
        session.redo().unwrap();
    }
    assert_eq!(session.project(), &finished_project);
}

#[test]
fn the_edited_timeline_has_the_expected_shape() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview(&mut session);
    let timeline = session.project().timeline();

    let video_track = &timeline.tracks()[0];
    let clip_ranges: Vec<(Timestamp, Timestamp)> = video_track
        .clips()
        .iter()
        .map(|clip| (clip.timeline_start, clip.timeline_end()))
        .collect();
    // The interview (source 2–20 s) ran 0–18 s on the timeline. Cutting at 6 s and
    // 9 s and removing the middle leaves 0–6 s and 9–18 s. The last part (9 s of
    // source) moved to 6 s and played at 1.5× lasted 6 s. Its "flash in" curve
    // eases from 5× to 1× over its first 40 %, then stays at 1×: a mean speed of
    // 0.4 × (5 − 4 × 2/3) + 0.6 = 23/15, so the 9 s last 135/23 s (to the tick
    // below).
    let curve_length = TimeSpan::from_ticks(135 * TICKS_PER_SECOND / 23);
    assert_eq!(
        clip_ranges,
        vec![
            (seconds(0), seconds(6)),
            (seconds(6), seconds(6) + curve_length)
        ]
    );
    assert_eq!(timeline.duration(), TimeSpan::from_whole_seconds(12));

    let title_clip = &timeline.tracks()[1].clips()[0];
    assert_eq!(
        title_clip
            .opacity
            .value_at(TimeSpan::from_milliseconds(500)),
        0.5
    );
}

#[test]
fn a_project_survives_saving_and_loading() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview(&mut session);

    let json_text = save_project_to_json(session.project()).unwrap();
    let reloaded_project = load_project_from_json(&json_text).unwrap();

    assert_eq!(&reloaded_project, session.project());
    // insta reads the snapshot from the source folder, which a phone running the
    // test program does not have: the file's text is checked on desktop only.
    #[cfg(not(target_os = "android"))]
    insta::assert_snapshot!("vertical_interview_project_file", json_text);
}

#[test]
fn a_format_1_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8(&mut session);

    // The snapshot of this edit saved before phase 8 changed the format.
    let format_1_file = include_str!("fixtures/vertical_interview_format_1.kadr");
    assert!(format_1_file.contains("\"format_version\": 1"));
    assert_eq!(
        &load_project_from_json(format_1_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_3_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8e(&mut session);

    // The snapshot of this edit saved before phase 8e changed the format.
    let format_3_file = include_str!("fixtures/vertical_interview_format_3.kadr");
    assert!(format_3_file.contains("\"format_version\": 3"));
    assert_eq!(
        &load_project_from_json(format_3_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_8_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8m(&mut session);

    // The snapshot of this edit saved before phase 8m changed the format.
    let format_8_file = include_str!("fixtures/vertical_interview_format_8.kadr");
    assert!(format_8_file.contains("\"format_version\": 8"));
    assert_eq!(
        &load_project_from_json(format_8_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_6_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8l(&mut session);

    // The snapshot of this edit saved before phase 8l changed the format.
    let format_6_file = include_str!("fixtures/vertical_interview_format_6.kadr");
    assert!(format_6_file.contains("\"format_version\": 6"));
    assert_eq!(
        &load_project_from_json(format_6_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_10_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8q(&mut session);

    // The snapshot of this edit saved before phase 8q changed the format.
    let format_10_file = include_str!("fixtures/vertical_interview_format_10.kadr");
    assert!(format_10_file.contains("\"format_version\": 10"));
    assert_eq!(
        &load_project_from_json(format_10_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_9_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8o(&mut session);

    // The snapshot of this edit saved before phase 8o changed the format.
    let format_9_file = include_str!("fixtures/vertical_interview_format_9.kadr");
    assert!(format_9_file.contains("\"format_version\": 9"));
    assert_eq!(
        &load_project_from_json(format_9_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_5_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8d(&mut session);

    // The snapshot of this edit saved before phase 8d changed the format.
    let format_5_file = include_str!("fixtures/vertical_interview_format_5.kadr");
    assert!(format_5_file.contains("\"format_version\": 5"));
    assert_eq!(
        &load_project_from_json(format_5_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_14_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_text_loops(&mut session);

    // The snapshot of this edit saved before looping text animations changed
    // the format.
    let format_14_file = include_str!("fixtures/vertical_interview_format_14.kadr");
    assert!(format_14_file.contains("\"format_version\": 14"));
    assert_eq!(
        &load_project_from_json(format_14_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_13_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_many_transitions(&mut session);

    // The snapshot of this edit saved before the newer transition styles and
    // lent pictures changed the format.
    let format_13_file = include_str!("fixtures/vertical_interview_format_13.kadr");
    assert!(format_13_file.contains("\"format_version\": 13"));
    assert_eq!(
        &load_project_from_json(format_13_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_12_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_blur_boxes(&mut session);

    // The snapshot of this edit saved before boxes placed by hand and
    // stretches without blur changed the format.
    let format_12_file = include_str!("fixtures/vertical_interview_format_12.kadr");
    assert!(format_12_file.contains("\"format_version\": 12"));
    assert_eq!(
        &load_project_from_json(format_12_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_11_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8p(&mut session);

    // The snapshot of this edit saved before phase 8p changed the format.
    let format_11_file = include_str!("fixtures/vertical_interview_format_11.kadr");
    assert!(format_11_file.contains("\"format_version\": 11"));
    assert_eq!(
        &load_project_from_json(format_11_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_7_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8k(&mut session);

    // The snapshot of this edit saved before phase 8k changed the format.
    let format_7_file = include_str!("fixtures/vertical_interview_format_7.kadr");
    assert!(format_7_file.contains("\"format_version\": 7"));
    assert_eq!(
        &load_project_from_json(format_7_file).unwrap(),
        session.project()
    );
}

#[test]
fn the_title_slides_in_on_eased_keyframes() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview(&mut session);
    let title_clip = &session.project().timeline().tracks()[1].clips()[0];
    let position_x = &title_clip.transform.position_x_in_pixels;

    // Ease out: past the middle of the distance at the middle of the time.
    let halfway = position_x.value_at(TimeSpan::from_milliseconds(400));
    assert_eq!(halfway, -150.0);
    assert_eq!(position_x.value_at(TimeSpan::from_whole_seconds(2)), 0.0);
    let scale = &title_clip.transform.scale_factor;
    let scale_at_middle = scale.value_at(TimeSpan::from_milliseconds(500));
    assert!(
        scale_at_middle > 0.95 && scale_at_middle < 1.0,
        "{scale_at_middle}"
    );
}

#[test]
fn a_format_2_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8c(&mut session);

    // The snapshot of this edit saved before phase 8c changed the format.
    let format_2_file = include_str!("fixtures/vertical_interview_format_2.kadr");
    assert!(format_2_file.contains("\"format_version\": 2"));
    assert_eq!(
        &load_project_from_json(format_2_file).unwrap(),
        session.project()
    );
}

#[test]
fn a_format_4_file_is_upgraded_to_the_same_project() {
    let mut session =
        EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
    edit_a_vertical_interview_before_phase_8g(&mut session);

    // The snapshot of this edit saved before phase 8g changed the format.
    let format_4_file = include_str!("fixtures/vertical_interview_format_4.kadr");
    assert!(format_4_file.contains("\"format_version\": 4"));
    assert_eq!(
        &load_project_from_json(format_4_file).unwrap(),
        session.project()
    );
}

/// A tiny deterministic random number generator, so the test is reproducible
/// without an extra dependency.
struct PseudoRandomSequence {
    state: u64,
}

impl PseudoRandomSequence {
    fn next_below(&mut self, upper_bound: u64) -> u64 {
        // Knuth's MMIX linear congruential generator.
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.state >> 33) % upper_bound
    }
}

#[test]
fn hundreds_of_random_edits_keep_the_project_valid_and_fully_undoable() {
    let empty_project = Project::new(ProjectSettings::landscape_1080p());
    let mut session = EditSession::new(empty_project.clone()).unwrap();
    let video_id = session
        .execute(ImportMedia::new(interview_video()))
        .unwrap()
        .first_media_asset_id()
        .unwrap();
    let track_ids = [
        add_track(&mut session, TrackKind::Video),
        add_track(&mut session, TrackKind::Video),
    ];
    let mut random = PseudoRandomSequence { state: 42 };
    let mut refused_change_count = 0;

    for _ in 0..400 {
        let existing_clip_ids = session.project().timeline().clip_ids();
        let any_clip = || {
            existing_clip_ids
                .get(random.state as usize % existing_clip_ids.len().max(1))
                .copied()
                .unwrap_or(ClipId::from_raw(9_999))
        };
        let picked_clip_id = any_clip();
        let some_time = seconds(random.next_below(40));
        let some_track_id = track_ids[random.next_below(2) as usize];
        let command: Box<dyn EditCommand> = match random.next_below(6) {
            0 => {
                let source_start = random.next_below(25);
                Box::new(AddClip::media(
                    some_track_id,
                    video_id,
                    seconds(source_start),
                    seconds(source_start + 1 + random.next_below(5)),
                    some_time,
                ))
            }
            1 => Box::new(SplitClip::new(picked_clip_id, some_time)),
            2 => Box::new(MoveClip::to_track(picked_clip_id, some_track_id, some_time)),
            3 => Box::new(TrimClip::new(picked_clip_id, ClipEdge::End, some_time)),
            4 => Box::new(TrimClip::new(picked_clip_id, ClipEdge::Start, some_time)),
            _ => Box::new(RemoveClip::new(picked_clip_id)),
        };
        let project_before = session.project().clone();
        if session.execute_all("Random edit", vec![command]).is_err() {
            refused_change_count += 1;
            assert_eq!(
                session.project(),
                &project_before,
                "a refused change must change nothing"
            );
        }
        validate_project(session.project()).unwrap();
    }

    assert!(
        refused_change_count > 0,
        "the sequence should hit some refusals"
    );
    assert!(
        refused_change_count < 400,
        "the sequence should apply some changes"
    );
    while session.can_undo() {
        session.undo().unwrap();
    }
    assert_eq!(session.project(), &empty_project);
}
