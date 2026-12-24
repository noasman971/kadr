//! Saving and opening `.kadr` project files on disk.
//!
//! Saving is **atomic**: the project is written to a temporary file next to the
//! target, then renamed over it. A crash or a full disk during saving never
//! leaves a half-written project behind.
//!
//! Interfaces open projects with [`open_project_file`], which also corrects
//! projects saved before pictures were turned upright (decision record 0070).

use std::fs;
use std::path::{Path, PathBuf};

use kadr_core::project::Project;
use kadr_core::project_file::{ProjectFileError, load_project_from_json, save_project_to_json};
use kadr_media::VideoStreamDetails;

use crate::side_by_side::answers_side_by_side;

/// How many media files are described at the same time when a project opens.
/// Fifty videos took 1.8 to 2.6 s one after the other, 0.44 to 0.63 s four at
/// once and 0.32 to 0.46 s eight at once (decision record 0076). A phone reads
/// them through one system service, and has less memory to hold their headers.
const FILES_DESCRIBED_AT_ONCE: usize = if cfg!(target_os = "android") { 4 } else { 8 };

/// Why a project file could not be saved or opened.
#[derive(Debug, thiserror::Error)]
pub enum ProjectFileIoError {
    /// The file could not be read.
    #[error("could not read \"{}\": {reason}", file_path.display())]
    CannotRead {
        /// The file.
        file_path: PathBuf,
        /// What the system said.
        reason: String,
    },
    /// The file could not be written.
    #[error("could not save \"{}\": {reason}", file_path.display())]
    CannotWrite {
        /// The file.
        file_path: PathBuf,
        /// What the system said.
        reason: String,
    },
    /// The file was read but is not a valid project.
    #[error("\"{}\": {source}", file_path.display())]
    InvalidContent {
        /// The file.
        file_path: PathBuf,
        /// What is wrong with it.
        source: ProjectFileError,
    },
}

/// The temporary file used while saving `file_path`.
fn temporary_path_for(file_path: &Path) -> PathBuf {
    let mut temporary_name = file_path.as_os_str().to_owned();
    temporary_name.push(".saving");
    PathBuf::from(temporary_name)
}

/// Saves `project` to `file_path`, replacing the file if it exists.
///
/// # Errors
///
/// Fails when the file cannot be written.
pub fn save_project_file(project: &Project, file_path: &Path) -> Result<(), ProjectFileIoError> {
    let cannot_write = |reason: String| ProjectFileIoError::CannotWrite {
        file_path: file_path.to_path_buf(),
        reason,
    };
    let json_text =
        save_project_to_json(project).map_err(|error| cannot_write(error.to_string()))?;
    let temporary_path = temporary_path_for(file_path);
    fs::write(&temporary_path, json_text).map_err(|error| cannot_write(error.to_string()))?;
    fs::rename(&temporary_path, file_path).map_err(|error| {
        // Best effort: do not leave the temporary file behind.
        let _ = fs::remove_file(&temporary_path);
        cannot_write(error.to_string())
    })
}

/// Describes the pictures of a media file, or `None` when it cannot or may not be
/// read. Opening a project must not read files its opener is not allowed to: the
/// tools Claude calls only describe files inside the allowed folders. Several
/// threads call it at once, each about another file.
pub type PictureDescriber<'describer> =
    dyn Fn(&Path) -> Option<VideoStreamDetails> + Sync + 'describer;

/// Opens the project saved in `file_path` for an interface: reads it
/// ([`load_project_file`]), then turns upright what an earlier version of Kadr
/// saved sideways ([`turn_sideways_media_upright`]).
///
/// # Errors
///
/// Fails when the file cannot be read or does not contain a valid project.
pub fn open_project_file(
    file_path: &Path,
    describe_pictures: &PictureDescriber<'_>,
) -> Result<Project, ProjectFileIoError> {
    let mut project = load_project_file(file_path)?;
    turn_sideways_media_upright(&mut project, describe_pictures);
    Ok(project)
}

/// Corrects the media files a project describes lying on their side, because it
/// was saved before Kadr applied the rotation phones write in their videos: their
/// picture size, and the crops, blur regions and stabilisations of the clips showing
/// them. Returns how many files were corrected.
///
/// Only a file whose size is exactly the stored one, before its quarter turn, is
/// corrected: a project already corrected, or whose file changed, is left alone. A
/// file that cannot be described is left lying, pictures, crops, blurs and
/// stabilisations together
/// ([`MediaBackend::open_video_source_as_described`](kadr_media::MediaBackend::open_video_source_as_described)),
/// until the project is opened when it can be.
///
/// The files are described several at once, then corrected one after the other in
/// the project's order (decision record 0076).
pub fn turn_sideways_media_upright(
    project: &mut Project,
    describe_pictures: &PictureDescriber<'_>,
) -> usize {
    let described_pictures: Vec<_> = project
        .media_assets()
        .iter()
        .filter_map(|asset| {
            let described_size = asset.description.picture_size?;
            Some((
                asset.id,
                described_size,
                asset.description.file_path.clone(),
            ))
        })
        .collect();
    let details_of_files = answers_side_by_side(
        &described_pictures,
        FILES_DESCRIBED_AT_ONCE,
        |(_, _, file_path)| describe_pictures(file_path),
    );
    let mut corrected_count = 0;
    for ((media_asset_id, described_size, _), details) in
        described_pictures.into_iter().zip(details_of_files)
    {
        let Some(details) = details else {
            continue;
        };
        let is_sideways = details.orientation.is_transposed
            && details.orientation.turned_size(described_size) == details.picture_size;
        if is_sideways
            && project
                .turn_media_asset_upright(media_asset_id, details.orientation)
                .is_ok()
        {
            corrected_count += 1;
        }
    }
    corrected_count
}

/// Reads the project saved in `file_path`, exactly as it was saved.
///
/// # Errors
///
/// Fails when the file cannot be read or does not contain a valid project.
pub fn load_project_file(file_path: &Path) -> Result<Project, ProjectFileIoError> {
    let json_text =
        fs::read_to_string(file_path).map_err(|error| ProjectFileIoError::CannotRead {
            file_path: file_path.to_path_buf(),
            reason: error.to_string(),
        })?;
    load_project_from_json(&json_text).map_err(|source| ProjectFileIoError::InvalidContent {
        file_path: file_path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::clip::CropInsets;
    use kadr_core::commands::{
        AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, SetClipCrop, TrackPosition,
    };
    use kadr_core::effect::{
        CameraPathSample, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, Stabilization,
        TrackedBlur, TrackingConfidence,
    };
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::picture_orientation::PictureOrientation;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
    use kadr_core::timeline::TrackKind;
    use kadr_media::ChromaSubsampling;

    const LYING: PictureSize = PictureSize {
        width_in_pixels: 1920,
        height_in_pixels: 1080,
    };
    const UPRIGHT: PictureSize = PictureSize {
        width_in_pixels: 1080,
        height_in_pixels: 1920,
    };

    /// A shaky camera path measured on pictures of `analysed_size`: two seconds
    /// at 30 fps, shifting and turning.
    fn shaky_stabilization(analysed_size: PictureSize) -> Stabilization {
        let camera_path: Vec<CameraPathSample> = (0..60_u32)
            .map(|frame_index| {
                let phase = frame_index as f32 * 0.7;
                CameraPathSample {
                    source_time: FrameRate::FPS_30.timestamp_of_frame(u64::from(frame_index)),
                    shift_x_in_pixels: 0.5 * frame_index as f32 + 6.0 * phase.sin(),
                    shift_y_in_pixels: 2.0 * (1.3 * phase).cos(),
                    rotation_in_degrees: 0.4 * (0.9 * phase).sin(),
                    scale_factor: 1.0 + 0.002 * phase.cos(),
                    motion_was_measured: frame_index > 0,
                }
            })
            .collect();
        let unfitted = Stabilization {
            smoothing_in_seconds: Stabilization::DEFAULT_SMOOTHING_IN_SECONDS,
            zoom_factor: Stabilization::MINIMUM_ZOOM_FACTOR,
            analysed_picture_size: analysed_size,
            camera_path: camera_path.into(),
        };
        crate::stabilization_with_smoothing(&unfitted, unfitted.smoothing_in_seconds)
    }

    /// A project whose one video is described as `described_size`, with a crop, a
    /// blur and a stabilisation measured at that size on its clip.
    fn project_with_video(described_size: PictureSize) -> Project {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::vertical_1080x1920())).unwrap();
        let media_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("C:/videos/phone.mov"),
                display_name: "phone.mov".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(4)),
                picture_size: Some(described_size),
                frame_rate: Some(FrameRate::FPS_30),
                audio_format: None,
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(4),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        session
            .execute(SetClipCrop::new(
                clip_id,
                CropInsets {
                    left_fraction: 0.1,
                    ..CropInsets::default()
                },
            ))
            .unwrap();
        session
            .execute(AddEffect::new(
                clip_id,
                EffectKind::TrackedBlur(TrackedBlur {
                    region_samples: vec![RegionSample {
                        source_time: Timestamp::ZERO,
                        region: PixelRegion {
                            left_in_pixels: 0.0,
                            top_in_pixels: 980.0,
                            width_in_pixels: 200.0,
                            height_in_pixels: 100.0,
                        },
                        confidence: TrackingConfidence::Confident,
                        origin: RegionSampleOrigin::UserSelection,
                    }]
                    .into(),
                    ..TrackedBlur::with_default_style()
                }),
            ))
            .unwrap();
        session
            .execute(AddEffect::new(
                clip_id,
                EffectKind::Stabilization(shaky_stabilization(described_size)),
            ))
            .unwrap();
        session.project().clone()
    }

    fn stabilization_of(project: &Project) -> &Stabilization {
        let (_, clip) = project.timeline().all_clips().next().unwrap();
        clip.effects
            .iter()
            .find_map(|effect| match &effect.kind {
                EffectKind::Stabilization(stabilization) => Some(stabilization),
                _ => None,
            })
            .unwrap()
    }

    fn described(
        picture_size: PictureSize,
        orientation: PictureOrientation,
    ) -> Option<VideoStreamDetails> {
        Some(VideoStreamDetails {
            codec_name: "hevc".to_string(),
            picture_size,
            orientation,
            frame_rate: Some(FrameRate::FPS_30),
            bits_per_sample: 10,
            chroma_subsampling: ChromaSubsampling::Yuv420,
            bit_rate_in_bits_per_second: None,
            has_transparency: false,
        })
    }

    #[test]
    fn a_project_saved_sideways_opens_upright_with_its_crops_and_blurs() {
        let directory = tempfile::tempdir().unwrap();
        let file_path = directory.path().join("phone.kadr");
        save_project_file(&project_with_video(LYING), &file_path).unwrap();
        let phone = |_: &Path| described(UPRIGHT, PictureOrientation::QUARTER_TURN_CLOCKWISE);

        let opened = open_project_file(&file_path, &phone).unwrap();

        let asset = &opened.media_assets()[0];
        assert_eq!(asset.description.picture_size, Some(UPRIGHT));
        let (_, clip) = opened.timeline().all_clips().next().unwrap();
        // The left edge of the lying picture is the top of the upright one.
        assert_eq!(
            clip.transform.crop,
            CropInsets {
                top_fraction: 0.1,
                ..CropInsets::default()
            }
        );
        // Its bottom-left corner is the top-left one.
        let EffectKind::TrackedBlur(blur) = &clip.effects[0].kind else {
            panic!("the clip has a blur");
        };
        assert_eq!(
            blur.region_samples[0].region,
            PixelRegion {
                left_in_pixels: 0.0,
                top_in_pixels: 0.0,
                width_in_pixels: 100.0,
                height_in_pixels: 200.0,
            }
        );

        // Saved, then opened again: nothing more to turn.
        save_project_file(&opened, &file_path).unwrap();
        assert_eq!(open_project_file(&file_path, &phone).unwrap(), opened);
    }

    /// A stabilisation measured on the lying pictures (a project that could not
    /// be corrected when it was opened, stabilised before it was) steadies the
    /// upright ones the same way: every frame's correction is the lying one
    /// turned a quarter turn clockwise, and its enlargement still fits.
    #[test]
    fn a_stabilization_measured_sideways_turns_upright_with_its_video() {
        let lying_project = project_with_video(LYING);
        let mut project = lying_project.clone();
        let phone = |_: &Path| described(UPRIGHT, PictureOrientation::QUARTER_TURN_CLOCKWISE);

        assert_eq!(turn_sideways_media_upright(&mut project, &phone), 1);

        let lying = stabilization_of(&lying_project);
        let upright = stabilization_of(&project);
        assert_eq!(upright.analysed_picture_size, UPRIGHT);
        assert_eq!(upright.smoothing_in_seconds, lying.smoothing_in_seconds);
        let refitted = crate::stabilization_with_smoothing(upright, upright.smoothing_in_seconds);
        assert_eq!(upright.zoom_factor, refitted.zoom_factor);
        for sample in lying.camera_path.iter() {
            let lying_correction =
                crate::stabilization_correction_at(lying, sample.source_time, LYING);
            let upright_correction =
                crate::stabilization_correction_at(upright, sample.source_time, UPRIGHT);
            let (expected, found) = (
                lying_correction.source_correction,
                upright_correction.source_correction,
            );
            // The lying picture's right is the upright one's bottom, its bottom the
            // left; a turn stays a turn.
            let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
            assert!(
                close(found.shift_x_in_pixels, -expected.shift_y_in_pixels)
                    && close(found.shift_y_in_pixels, expected.shift_x_in_pixels)
                    && close(found.rotation_in_degrees, expected.rotation_in_degrees)
                    && close(found.scale_factor, expected.scale_factor)
                    && close(
                        upright_correction.fraction_applied,
                        lying_correction.fraction_applied
                    ),
                "{:?}: {lying_correction:?} turned is not {upright_correction:?}",
                sample.source_time
            );
        }
    }

    #[test]
    fn other_media_are_left_as_the_project_describes_them() {
        let unchanged = |described_size: PictureSize, describe: &PictureDescriber<'_>| {
            let original = project_with_video(described_size);
            let mut project = original.clone();
            assert_eq!(turn_sideways_media_upright(&mut project, describe), 0);
            assert_eq!(project, original);
        };
        // A landscape video, and one that cannot or may not be read.
        unchanged(LYING, &|_| described(LYING, PictureOrientation::UPRIGHT));
        unchanged(LYING, &|_| None);
        // The file was replaced by one of another size.
        let smaller = PictureSize {
            width_in_pixels: 720,
            height_in_pixels: 1280,
        };
        unchanged(LYING, &|_| {
            described(smaller, PictureOrientation::QUARTER_TURN_CLOCKWISE)
        });
        // A portrait video, already upright.
        unchanged(UPRIGHT, &|_| {
            described(UPRIGHT, PictureOrientation::QUARTER_TURN_CLOCKWISE)
        });
    }

    /// Files described at the same time, the first ones last: each is corrected
    /// with what was said of it, as when they were described one after the other.
    #[test]
    fn many_files_are_each_corrected_with_their_own_description() {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        for number in 0..20_u32 {
            let size = if number % 4 == 1 { UPRIGHT } else { LYING };
            let is_sound = number % 7 == 6;
            session
                .execute(ImportMedia::new(MediaAssetDescription {
                    file_path: PathBuf::from(number.to_string()),
                    display_name: number.to_string(),
                    kind: if is_sound {
                        MediaKind::Audio
                    } else {
                        MediaKind::Video
                    },
                    duration: Some(TimeSpan::from_whole_seconds(4)),
                    picture_size: (!is_sound).then_some(size),
                    frame_rate: (!is_sound).then_some(FrameRate::FPS_30),
                    audio_format: is_sound.then_some(AudioFormat {
                        sample_rate_in_hertz: 48_000,
                        channel_count: 2,
                    }),
                }))
                .unwrap();
        }
        let describe = |path: &Path| {
            let number: u32 = path.to_str().unwrap().parse().unwrap();
            std::thread::sleep(std::time::Duration::from_micros(u64::from(
                400 - number * 20,
            )));
            match number % 4 {
                0 => described(UPRIGHT, PictureOrientation::QUARTER_TURN_CLOCKWISE),
                1 | 2 => described(LYING, PictureOrientation::UPRIGHT),
                _ => None,
            }
        };
        let original = session.project().clone();
        let mut project = original.clone();

        let corrected_count = turn_sideways_media_upright(&mut project, &describe);

        let mut one_by_one = original.clone();
        let mut expected_count = 0;
        for (number, asset) in original.media_assets().iter().enumerate() {
            if number % 4 == 0 && number % 7 != 6 {
                one_by_one
                    .turn_media_asset_upright(asset.id, PictureOrientation::QUARTER_TURN_CLOCKWISE)
                    .unwrap();
                expected_count += 1;
            }
        }
        assert_eq!(corrected_count, expected_count);
        assert_eq!(project, one_by_one);
    }

    #[test]
    fn a_saved_project_opens_identically_and_leaves_no_temporary_file() {
        let directory = tempfile::tempdir().unwrap();
        let file_path = directory.path().join("my edit.kadr");
        let project = Project::new(ProjectSettings::vertical_1080x1920());

        save_project_file(&project, &file_path).unwrap();
        save_project_file(&project, &file_path).unwrap(); // overwriting works too

        assert_eq!(load_project_file(&file_path).unwrap(), project);
        assert!(!temporary_path_for(&file_path).exists());
    }

    #[test]
    fn errors_name_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.kadr");
        assert!(
            load_project_file(&missing)
                .unwrap_err()
                .to_string()
                .contains("missing.kadr")
        );

        let damaged = directory.path().join("damaged.kadr");
        fs::write(&damaged, "{ not json").unwrap();
        let error = load_project_file(&damaged).unwrap_err();
        assert!(matches!(error, ProjectFileIoError::InvalidContent { .. }));
        assert!(error.to_string().contains("damaged.kadr"));
    }
}
