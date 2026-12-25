//! The command-line arguments, declared with `clap`.

use std::path::PathBuf;
use std::sync::LazyLock;

use clap::builder::PossibleValue;
use clap::{Parser, Subcommand, ValueEnum};
use kadr_core::effect::Stabilization;
use kadr_core::text_animation::TextAnimationStyle;
use kadr_core::transition::{SlideDirection, TransitionStyle};
use kadr_engine::silence_analysis::{
    DEFAULT_MINIMUM_SILENCE_IN_SECONDS, DEFAULT_SILENCE_THRESHOLD_IN_DECIBELS,
};

/// Kadr from the command line: inspect media files, build a project, export it.
#[derive(Debug, Parser)]
#[command(name = "kadr-cli", version, about)]
pub struct CommandLine {
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// The available commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Describe a media file: kind, duration, picture size, frame rate, sound.
    Probe {
        /// The video, audio or image file.
        file: PathBuf,
        /// Print the description as JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Create a project placing files end to end (videos and images on a video
    /// track, sound files on an audio track).
    Assemble {
        /// The `.kadr` project file to create (replaced if it exists).
        #[arg(long, short)]
        output: PathBuf,
        /// The shape of the video.
        #[arg(long, value_enum, default_value_t = CanvasFormat::Landscape)]
        format: CanvasFormat,
        /// How long each still image is shown, in seconds.
        #[arg(long, default_value_t = 5.0)]
        image_duration: f64,
        /// A transition at the start of every video and image: from the
        /// background for the first one, from the previous clip for the others.
        #[arg(long, value_enum)]
        transition: Option<TransitionChoice>,
        /// How long each transition lasts, in seconds.
        #[arg(long, default_value_t = 0.5)]
        transition_seconds: f64,
        /// A title shown over the start of the video.
        #[arg(long)]
        title: Option<String>,
        /// How long the title stays on screen, in seconds.
        #[arg(long, default_value_t = 3.0)]
        title_seconds: f64,
        /// How the title appears and disappears.
        #[arg(long, value_enum, default_value_t = TitleAnimationChoice::TypeOn)]
        title_animation: TitleAnimationChoice,
        /// How long the title takes to appear (and to disappear), in seconds.
        #[arg(long, default_value_t = 0.8)]
        title_animation_seconds: f64,
        /// A colour LUT (`.cube` file) giving every video and image its look.
        #[arg(long)]
        lut: Option<PathBuf>,
        /// How much of the LUT's look is applied, from 0 (none) to 1 (all of it).
        #[arg(long, default_value_t = 1.0)]
        lut_strength: f32,
        /// The media files, in order.
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Export a project to an MP4 video (H.264 + AAC).
    Render {
        /// The `.kadr` project file.
        project: PathBuf,
        /// The MP4 file to create (replaced only if the export succeeds).
        output: PathBuf,
        /// Never use a hardware encoder.
        #[arg(long)]
        software_encoder: bool,
        /// Encode faster, with larger files (for previews).
        #[arg(long)]
        fast: bool,
        /// Render on the CPU even if a GPU is available.
        #[arg(long)]
        cpu: bool,
        /// Copy the parts of the videos that nothing changes, without encoding them
        /// again: much quicker, with files as heavy as the videos. The file is then
        /// compressed as they are (H.264 or HEVC).
        #[arg(long)]
        copy_unchanged: bool,
    },
    /// Blur a region of a video through the whole video: the region selected at
    /// one moment is followed forwards and backwards by the tracker (no AI).
    Blur {
        /// The video file.
        video: PathBuf,
        /// The moment the region is selected, in seconds from the start.
        #[arg(long)]
        at: f64,
        /// The region at that moment, in the video's pixels: `left,top,width,height`
        /// (origin at the top-left corner), for example `420,180,160,200`.
        #[arg(long, value_parser = parse_rectangle, allow_hyphen_values = true)]
        rect: RectangleArgument,
        /// The MP4 file to create.
        #[arg(long, short)]
        output: PathBuf,
        /// How the region is hidden.
        #[arg(long, value_enum, default_value_t = HidingStyle::Blur)]
        style: HidingStyle,
        /// Also write `<output>.debug.mp4`, showing the tracked box and the
        /// tracker's confidence on every frame.
        #[arg(long)]
        debug: bool,
        /// Also save the project, with the tracked blur, to this `.kadr` file.
        #[arg(long)]
        save_project: Option<PathBuf>,
        /// Never use a hardware encoder.
        #[arg(long)]
        software_encoder: bool,
        /// Encode faster, with larger files (for previews).
        #[arg(long)]
        fast: bool,
        /// Render on the CPU even if a GPU is available.
        #[arg(long)]
        cpu: bool,
    },
    /// Steady a shaky video: the camera's motion is measured (no AI), smoothed,
    /// and each frame is moved to follow the smoothed motion.
    Stabilize {
        /// The video file.
        video: PathBuf,
        /// The MP4 file to create.
        #[arg(long, short)]
        output: PathBuf,
        /// How strongly the camera's motion is smoothed, in seconds (0.1 to 10):
        /// larger values steady the picture more but enlarge it more.
        #[arg(long = "smoothing", default_value_t = Stabilization::DEFAULT_SMOOTHING_IN_SECONDS)]
        smoothing_in_seconds: f32,
        /// Also save the project, with the stabilisation, to this `.kadr` file.
        #[arg(long)]
        save_project: Option<PathBuf>,
        /// Never use a hardware encoder.
        #[arg(long)]
        software_encoder: bool,
        /// Encode faster, with larger files (for previews).
        #[arg(long)]
        fast: bool,
        /// Render on the CPU even if a GPU is available.
        #[arg(long)]
        cpu: bool,
    },
    /// Shorten the silences of a video (or a sound file) to short pauses and
    /// export the result.
    RemoveSilences {
        /// The video or sound file.
        file: PathBuf,
        /// The MP4 file to create.
        #[arg(long, short)]
        output: PathBuf,
        /// Loudness below which sound is silence, in dBFS (0 is the loudest):
        /// -50 keeps quieter sounds, -30 also removes background noise.
        #[arg(long, default_value_t = DEFAULT_SILENCE_THRESHOLD_IN_DECIBELS, allow_hyphen_values = true)]
        threshold: f32,
        /// Shortest silence shortened, in seconds.
        #[arg(long, default_value_t = DEFAULT_MINIMUM_SILENCE_IN_SECONDS)]
        minimum_silence: f64,
        /// How long each silence lasts once shortened, in seconds (half on each
        /// side of the cut).
        #[arg(long, default_value_t = DEFAULT_KEPT_PAUSE_IN_SECONDS)]
        kept_pause: f64,
        /// Also save the project to this `.kadr` file.
        #[arg(long)]
        save_project: Option<PathBuf>,
        /// Never use a hardware encoder.
        #[arg(long)]
        software_encoder: bool,
        /// Encode faster, with larger files (for previews).
        #[arg(long)]
        fast: bool,
        /// Render on the CPU even if a GPU is available.
        #[arg(long)]
        cpu: bool,
    },
    /// Add the subtitles of an `.srt` file to a project, on a new subtitle track
    /// on top (the project file is changed in place).
    ImportSubtitles {
        /// The `.kadr` project file.
        project: PathBuf,
        /// The `.srt` file.
        subtitles: PathBuf,
        /// Move every subtitle this many seconds later.
        #[arg(long, default_value_t = 0.0)]
        offset: f64,
        /// What is drawn behind the letters (default: an outline).
        #[arg(long, value_enum)]
        backdrop: Option<SubtitleBackdropChoice>,
        /// Where the subtitles sit (default: the bottom).
        #[arg(long, value_enum)]
        position: Option<SubtitlePositionChoice>,
    },
    /// Make subtitles from the speech of a project, on this computer
    /// (whisper.cpp), on a new subtitle track on top (the project file is
    /// changed in place).
    Transcribe {
        /// The `.kadr` project file.
        project: PathBuf,
        /// The spoken language as a two-letter code ("fr", "en"…); detected when
        /// omitted.
        #[arg(long)]
        language: Option<String>,
        /// The recognition model: fast (60 MB), balanced (190 MB) or accurate
        /// (574 MB).
        #[arg(long, value_enum, default_value_t = SpeechModelChoice::Balanced)]
        model: SpeechModelChoice,
        /// Download the model if it is not on this computer yet (once, from
        /// huggingface.co).
        #[arg(long)]
        download_model: bool,
    },
    /// Write the subtitles of a project's subtitle track to an `.srt` file.
    ExportSubtitles {
        /// The `.kadr` project file.
        project: PathBuf,
        /// The `.srt` file to write (replaced if it exists).
        output: PathBuf,
        /// The subtitle track, when the project has several.
        #[arg(long)]
        track: Option<u64>,
    },
}

/// The recognition model of `transcribe --model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SpeechModelChoice {
    /// 60 MB, quickest, rough.
    Fast,
    /// 190 MB, good French and English.
    Balanced,
    /// 574 MB, best, about three times slower.
    Accurate,
}

/// What `import-subtitles --backdrop` draws behind the letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SubtitleBackdropChoice {
    /// A black line around every letter.
    Outline,
    /// A dark box behind each line.
    Box,
    /// Nothing.
    None,
}

/// Where `import-subtitles --position` puts the subtitles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SubtitlePositionChoice {
    /// Above the bottom margin.
    Bottom,
    /// Below the top margin.
    Top,
}

/// `kadr_engine::silence_removal::DEFAULT_KEPT_PAUSE`, in seconds.
pub const DEFAULT_KEPT_PAUSE_IN_SECONDS: f64 = 0.2;

/// A rectangle given on the command line as `left,top,width,height`, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectangleArgument {
    /// Distance from the left edge.
    pub left: f32,
    /// Distance from the top edge.
    pub top: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

/// Reads `left,top,width,height`.
fn parse_rectangle(text: &str) -> Result<RectangleArgument, String> {
    let numbers: Vec<f32> = text
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("\"{text}\" is not four numbers separated by commas"))?;
    let [left, top, width, height] = numbers[..] else {
        return Err(format!(
            "\"{text}\" has {} numbers: give left,top,width,height",
            numbers.len()
        ));
    };
    let has_a_size = width > 0.0 && height > 0.0;
    if !has_a_size {
        return Err("the width and the height must be greater than zero".to_string());
    }
    Ok(RectangleArgument {
        left,
        top,
        width,
        height,
    })
}

/// How `blur` hides the region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum HidingStyle {
    /// A strong gaussian blur.
    Blur,
    /// Big square pixels.
    Pixelate,
    /// A black mask.
    Fill,
}

/// The shape of the video created by `assemble`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CanvasFormat {
    /// 1920 × 1080 (YouTube).
    Landscape,
    /// 1080 × 1920 (TikTok, Reels, Shorts).
    Vertical,
    /// 1080 × 1080.
    Square,
}

/// The name of a style on the command line: `whip-pan-up`.
fn transition_name(style: TransitionStyle) -> String {
    let kind = style.kind().name().replace('_', "-");
    match style.direction() {
        Some(direction) => format!("{kind}-{}", direction.name()),
        None => kind,
    }
}

/// A transition `assemble --transition` offers: every style in every direction,
/// named like `fade`, `dip-to-black` or `slide-left`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionChoice(TransitionStyle);

impl TransitionChoice {
    /// The transition style it stands for.
    pub fn style(self) -> TransitionStyle {
        self.0
    }
}

impl ValueEnum for TransitionChoice {
    fn value_variants<'variants>() -> &'variants [Self] {
        static CHOICES: LazyLock<Vec<TransitionChoice>> =
            LazyLock::new(|| TransitionStyle::all().map(TransitionChoice).collect());
        &CHOICES
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        static NAMES: LazyLock<Vec<(TransitionStyle, String)>> = LazyLock::new(|| {
            TransitionStyle::all()
                .map(|style| (style, transition_name(style)))
                .collect()
        });
        let (_, name) = NAMES.iter().find(|(style, _)| *style == self.0)?;
        Some(PossibleValue::new(name.as_str()))
    }
}

/// The text animations `assemble --title-animation` offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TitleAnimationChoice {
    /// Fade in and out.
    Fade,
    /// Rise into place, and on out of the picture.
    SlideUp,
    /// Grow from nothing with a small bounce.
    Pop,
    /// Letters appear one after another, and are erased at the end.
    TypeOn,
    /// Words appear one after another.
    WordByWord,
}

impl TitleAnimationChoice {
    /// The text animation style it stands for.
    pub fn style(self) -> TextAnimationStyle {
        match self {
            TitleAnimationChoice::Fade => TextAnimationStyle::Fade,
            TitleAnimationChoice::SlideUp => TextAnimationStyle::Slide {
                direction: SlideDirection::Up,
            },
            TitleAnimationChoice::Pop => TextAnimationStyle::Pop,
            TitleAnimationChoice::TypeOn => TextAnimationStyle::TypeOn,
            TitleAnimationChoice::WordByWord => TextAnimationStyle::WordByWord,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn the_argument_definitions_are_consistent() {
        CommandLine::command().debug_assert();
    }

    #[test]
    fn render_options_are_parsed() {
        let parsed =
            CommandLine::try_parse_from(["kadr-cli", "render", "edit.kadr", "out.mp4", "--fast"])
                .unwrap();
        let Command::Render {
            project,
            output,
            software_encoder,
            fast,
            cpu,
            copy_unchanged,
        } = parsed.command
        else {
            panic!("expected the render command");
        };
        assert_eq!(project, PathBuf::from("edit.kadr"));
        assert_eq!(output, PathBuf::from("out.mp4"));
        assert!(fast && !software_encoder && !cpu && !copy_unchanged);
    }

    #[test]
    fn stabilize_parses_its_options() {
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "stabilize",
            "shaky.mp4",
            "-o",
            "steady.mp4",
            "--smoothing",
            "1.5",
            "--save-project",
            "steady.kadr",
            "--cpu",
        ])
        .unwrap();
        let Command::Stabilize {
            video,
            output,
            smoothing_in_seconds,
            save_project,
            software_encoder,
            fast,
            cpu,
        } = parsed.command
        else {
            panic!("expected the stabilize command");
        };
        assert_eq!(video, PathBuf::from("shaky.mp4"));
        assert_eq!(output, PathBuf::from("steady.mp4"));
        assert_eq!(smoothing_in_seconds, 1.5);
        assert_eq!(save_project, Some(PathBuf::from("steady.kadr")));
        assert!(cpu && !fast && !software_encoder);
    }

    #[test]
    fn stabilize_uses_the_default_smoothing() {
        let parsed =
            CommandLine::try_parse_from(["kadr-cli", "stabilize", "shaky.mp4", "-o", "steady.mp4"])
                .unwrap();
        let Command::Stabilize {
            smoothing_in_seconds,
            save_project,
            ..
        } = parsed.command
        else {
            panic!("expected the stabilize command");
        };
        assert_eq!(
            smoothing_in_seconds,
            Stabilization::DEFAULT_SMOOTHING_IN_SECONDS
        );
        assert_eq!(save_project, None);
    }

    #[test]
    fn blur_options_are_parsed() {
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "blur",
            "interview.mp4",
            "--at",
            "2.5",
            "--rect",
            "420,180,160,200",
            "-o",
            "blurred.mp4",
            "--style",
            "pixelate",
            "--debug",
        ])
        .unwrap();
        let Command::Blur {
            at,
            rect,
            style,
            debug,
            ..
        } = parsed.command
        else {
            panic!("expected the blur command");
        };
        assert_eq!(at, 2.5);
        assert_eq!(
            rect,
            RectangleArgument {
                left: 420.0,
                top: 180.0,
                width: 160.0,
                height: 200.0
            }
        );
        assert_eq!(style, HidingStyle::Pixelate);
        assert!(debug);
    }

    #[test]
    fn a_region_cut_by_the_left_edge_can_be_given() {
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "blur",
            "in.mp4",
            "--at",
            "1",
            "--rect",
            "-20,100,160,200",
            "-o",
            "out.mp4",
        ])
        .unwrap();
        let Command::Blur { rect, .. } = parsed.command else {
            panic!("expected the blur command");
        };
        assert_eq!(rect.left, -20.0);
    }

    #[test]
    fn bad_rectangles_are_explained() {
        assert!(parse_rectangle("1,2,3").unwrap_err().contains("3 numbers"));
        assert!(
            parse_rectangle("1,2,a,4")
                .unwrap_err()
                .contains("not four numbers")
        );
        assert!(
            parse_rectangle("1,2,0,4")
                .unwrap_err()
                .contains("greater than zero")
        );
        assert_eq!(parse_rectangle(" 1, 2, 3, 4 ").unwrap().height, 4.0);
    }

    #[test]
    fn remove_silences_takes_a_negative_threshold_and_defaults_to_the_engine_pause() {
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "remove-silences",
            "talk.mp4",
            "-o",
            "short.mp4",
            "--threshold",
            "-45",
        ])
        .unwrap();
        let Command::RemoveSilences {
            threshold,
            minimum_silence,
            kept_pause,
            ..
        } = parsed.command
        else {
            panic!("expected the remove-silences command");
        };
        assert_eq!(threshold, -45.0);
        assert_eq!(minimum_silence, DEFAULT_MINIMUM_SILENCE_IN_SECONDS);
        assert_eq!(
            kadr_core::time::TimeSpan::from_seconds(kept_pause).unwrap(),
            kadr_engine::silence_removal::DEFAULT_KEPT_PAUSE
        );
    }

    #[test]
    fn subtitle_commands_take_a_project_and_a_file() {
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "import-subtitles",
            "edit.kadr",
            "film.srt",
            "--offset",
            "2.5",
            "--backdrop",
            "box",
        ])
        .unwrap();
        assert!(matches!(
            parsed.command,
            Command::ImportSubtitles {
                offset,
                backdrop: Some(SubtitleBackdropChoice::Box),
                position: None,
                ..
            } if offset == 2.5
        ));
        let parsed =
            CommandLine::try_parse_from(["kadr-cli", "export-subtitles", "edit.kadr", "out.srt"])
                .unwrap();
        assert!(matches!(
            parsed.command,
            Command::ExportSubtitles { track: None, .. }
        ));
        assert!(
            CommandLine::try_parse_from(["kadr-cli", "import-subtitles", "edit.kadr"]).is_err()
        );
    }

    #[test]
    fn assemble_needs_at_least_one_file() {
        assert!(CommandLine::try_parse_from(["kadr-cli", "assemble", "-o", "edit.kadr"]).is_err());
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "assemble",
            "-o",
            "edit.kadr",
            "--format",
            "vertical",
            "a.mp4",
        ])
        .unwrap();
        assert!(matches!(
            parsed.command,
            Command::Assemble {
                format: CanvasFormat::Vertical,
                transition: None,
                title: None,
                lut: None,
                lut_strength: 1.0,
                ..
            }
        ));
    }

    #[test]
    fn assemble_takes_every_transition_by_name() {
        for (name, style) in [
            ("fade", TransitionStyle::Fade),
            ("dip-to-black", TransitionStyle::DipToBlack),
            (
                "whip-pan-up",
                TransitionStyle::WhipPan {
                    direction: SlideDirection::Up,
                },
            ),
        ] {
            let parsed = CommandLine::try_parse_from([
                "kadr-cli",
                "assemble",
                "-o",
                "out.kadr",
                "--transition",
                name,
                "a.mp4",
            ])
            .unwrap();
            let Command::Assemble { transition, .. } = parsed.command else {
                panic!("expected the assemble command");
            };
            assert_eq!(transition.map(TransitionChoice::style), Some(style));
        }
        assert_eq!(
            TransitionChoice::value_variants().len(),
            TransitionStyle::all().count()
        );
    }

    #[test]
    fn assemble_takes_a_lut_and_its_strength() {
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "assemble",
            "-o",
            "graded.kadr",
            "--lut",
            "looks/film.cube",
            "--lut-strength",
            "0.8",
            "a.mp4",
        ])
        .unwrap();
        let Command::Assemble {
            lut, lut_strength, ..
        } = parsed.command
        else {
            panic!("expected the assemble command");
        };
        assert_eq!(lut, Some(PathBuf::from("looks/film.cube")));
        assert_eq!(lut_strength, 0.8);
    }

    #[test]
    fn assemble_takes_a_transition_and_an_animated_title() {
        let parsed = CommandLine::try_parse_from([
            "kadr-cli",
            "assemble",
            "-o",
            "edit.kadr",
            "--transition",
            "slide-left",
            "--title",
            "Hello",
            "--title-animation",
            "word-by-word",
            "a.mp4",
        ])
        .unwrap();
        let Command::Assemble {
            transition,
            transition_seconds,
            title,
            title_animation,
            ..
        } = parsed.command
        else {
            panic!("expected the assemble command");
        };
        assert_eq!(
            transition,
            Some(TransitionChoice(TransitionStyle::Slide {
                direction: SlideDirection::Left,
            }))
        );
        assert_eq!(transition_seconds, 0.5);
        assert_eq!(title.as_deref(), Some("Hello"));
        assert_eq!(title_animation.style(), TextAnimationStyle::WordByWord);
    }
}
