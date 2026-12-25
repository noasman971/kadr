//! Kadr's own looks: twelve colour LUTs computed here, for someone who has no
//! `.cube` file (decision record 0158).
//!
//! A ready look is an ordinary colour LUT (`kadr_core::effect::ColorLut`): the
//! project names its file, `kadr-look-<id>.cube`, which the apps write once into
//! their looks folder ([`ReadyLook::write_cube_file`]). The file is there for an
//! older Kadr and other programs: this one recognises the **name**
//! ([`ReadyLook::of_file`]) and computes the table when the file is gone, so a
//! project moved from the phone to the computer keeps its look.
//!
//! # How a look is made
//!
//! Each look is a [`LookRecipe`] applied to the colours of a 33 × 33 × 33 cube, on
//! the same gamma-encoded R'G'B' as every LUT:
//!
//! 1. the tone curve, on each channel ([`ToneCurve`]);
//! 2. the colour split into its brightness and its chroma (Cb, Cr);
//! 3. a range of hues treated apart ([`HueBand`]): greens for *forest*, skin for
//!    *golden skin*, and skin kept alive by the looks that take colour away;
//! 4. the saturation, then a tint for the shadows, the mid tones and the
//!    highlights, which leaves the brightness alone;
//! 5. a colour that does not exist any more comes back towards grey, never cut
//!    channel by channel (which would change its hue).
//!
//! Every step is continuous: a table with a jump would draw bands in a sky.
//! Judge a change by eye, on faces and landscapes, with the example
//! `look_contact_sheet`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use kadr_render::color_lookup_table::{ColorLookupTable, CubeFileError, LookupTableShape};

/// A look's table once computed.
type KeptTable = OnceLock<Result<Arc<ColorLookupTable>, CubeFileError>>;

/// The side of a ready look's cube: the usual size of a `.cube` file.
const TABLE_SIZE: usize = 33;
/// What a ready look's file name starts with; its id follows.
const FILE_NAME_START: &str = "kadr-look-";
/// What it ends with.
const FILE_NAME_END: &str = ".cube";
/// The strength a look starts with: discreet.
const USUAL_STRENGTH: f32 = 0.7;
/// The values of a table have five decimals, like its file: both are the same table.
const VALUE_STEPS: f64 = 100_000.0;

/// The weights of red, green and blue in the brightness (BT.709).
const BRIGHTNESS_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// The largest difference between blue and the brightness, which makes Cb −0.5 to 0.5.
const BLUE_DIFFERENCE_SPAN: f32 = 1.8556;
/// The same between red and the brightness, for Cr.
const RED_DIFFERENCE_SPAN: f32 = 1.5748;
/// The hue of skin, whatever its tone, in degrees from Cb towards Cr.
const SKIN_HUE_IN_DEGREES: f32 = 114.0;

/// One of the looks Kadr brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadyLook {
    /// A gentle curve, soft blacks, highlights slightly cream.
    SoftFilm,
    /// Amber highlights, quiet teal shadows.
    WarmEvening,
    /// Cooler, softer, less colour.
    ColdMorning,
    /// Grey blacks, little colour.
    Faded,
    /// Brighter, mostly in the mid tones.
    Clear,
    /// More contrast, a little darker.
    Deep,
    /// Darker, with blue shadows.
    Night,
    /// Skin warmer and slightly lighter; the rest hardly changes.
    GoldenSkin,
    /// Greens towards olive, and darker; skin is kept.
    Forest,
    /// More colour, above all where there was little.
    Vivid,
    /// Black and white, soft.
    BlackAndWhite,
    /// Black and white, with a strong contrast.
    StrongBlackAndWhite,
}

impl ReadyLook {
    /// Every look, in the order the apps show them.
    pub const ALL: [Self; 12] = [
        Self::SoftFilm,
        Self::WarmEvening,
        Self::ColdMorning,
        Self::Faded,
        Self::Clear,
        Self::Deep,
        Self::Night,
        Self::GoldenSkin,
        Self::Forest,
        Self::Vivid,
        Self::BlackAndWhite,
        Self::StrongBlackAndWhite,
    ];

    /// Its name in file names and messages. Projects hold it (in the LUT's
    /// path): never change one.
    pub fn id(self) -> &'static str {
        match self {
            Self::SoftFilm => "soft-film",
            Self::WarmEvening => "warm-evening",
            Self::ColdMorning => "cold-morning",
            Self::Faded => "faded",
            Self::Clear => "clear",
            Self::Deep => "deep",
            Self::Night => "night",
            Self::GoldenSkin => "golden-skin",
            Self::Forest => "forest",
            Self::Vivid => "vivid",
            Self::BlackAndWhite => "black-and-white",
            Self::StrongBlackAndWhite => "strong-black-and-white",
        }
    }

    /// The look called `id`.
    pub fn with_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|look| look.id() == id)
    }

    /// The strength it starts with: a black and white picture is one, a colour
    /// look stays discreet.
    pub fn default_strength(self) -> f32 {
        match self {
            Self::BlackAndWhite | Self::StrongBlackAndWhite => 1.0,
            _ => USUAL_STRENGTH,
        }
    }

    /// The name of its file: `kadr-look-warm-evening.cube`.
    pub fn file_name(self) -> String {
        format!("{FILE_NAME_START}{}{FILE_NAME_END}", self.id())
    }

    /// The look whose file `path` names, from the file name alone. The path may
    /// come from another system (a phone's on Windows, and the reverse), so both
    /// kinds of slashes count.
    pub fn of_file(path: &Path) -> Option<Self> {
        let path = path.to_str()?;
        let file_name = path.rsplit(['/', '\\']).next()?;
        let id = file_name
            .strip_prefix(FILE_NAME_START)?
            .strip_suffix(FILE_NAME_END)?;
        Self::with_id(id)
    }

    /// Its table, computed the first time (a few milliseconds) and then kept.
    ///
    /// # Errors
    ///
    /// Never in practice: the table has the size and the entries it needs.
    pub fn table(self) -> Result<Arc<ColorLookupTable>, CubeFileError> {
        static TABLES: [KeptTable; ReadyLook::ALL.len()] =
            [const { OnceLock::new() }; ReadyLook::ALL.len()];
        let kept = Self::ALL
            .iter()
            .position(|look| *look == self)
            .and_then(|place| TABLES.get(place));
        match kept {
            Some(kept) => kept.get_or_init(|| self.compute_table()).clone(),
            None => self.compute_table(),
        }
    }

    /// Writes its `.cube` file into `folder` (made if needed) unless it is there
    /// already; answers its path. The file appears whole or not at all.
    ///
    /// # Errors
    ///
    /// When the folder or the file cannot be written.
    pub fn write_cube_file(self, folder: &Path) -> io::Result<PathBuf> {
        let file_path = folder.join(self.file_name());
        if file_path.is_file() {
            return Ok(file_path);
        }
        fs::create_dir_all(folder)?;
        let being_written = unfinished_file_beside(&file_path);
        fs::write(&being_written, self.cube_text())
            .and_then(|()| fs::rename(&being_written, &file_path))
            .inspect_err(|_| {
                // At worst it stays there, unused.
                let _ = fs::remove_file(&being_written);
            })?;
        Ok(file_path)
    }

    /// The text of its `.cube` file.
    fn cube_text(self) -> String {
        let mut text = format!("TITLE \"Kadr {}\"\nLUT_3D_SIZE {TABLE_SIZE}\n", self.id());
        for [red, green, blue] in self.entries() {
            text.push_str(&format!("{red:.5} {green:.5} {blue:.5}\n"));
        }
        text
    }

    fn compute_table(self) -> Result<Arc<ColorLookupTable>, CubeFileError> {
        ColorLookupTable::from_entries(
            LookupTableShape::ThreeDimensional,
            TABLE_SIZE,
            self.entries(),
        )
        .map(Arc::new)
    }

    /// The cube's colours, red varying fastest.
    fn entries(self) -> Vec<[f32; 3]> {
        let recipe = self.recipe();
        let level = |index: usize| index as f32 / (TABLE_SIZE - 1) as f32;
        let mut entries = Vec::with_capacity(TABLE_SIZE.pow(3));
        for blue in 0..TABLE_SIZE {
            for green in 0..TABLE_SIZE {
                for red in 0..TABLE_SIZE {
                    let color = recipe.apply([level(red), level(green), level(blue)]);
                    entries.push(color.map(as_written));
                }
            }
        }
        entries
    }

    /// What the look does. The figures were chosen by eye, on photographs of
    /// landscapes and on drawn faces of several skin tones, a room and a street
    /// at night (decision record 0158).
    fn recipe(self) -> LookRecipe {
        const PLAIN: LookRecipe = LookRecipe::PLAIN;
        const TONE: ToneCurve = ToneCurve::STRAIGHT;
        match self {
            Self::SoftFilm => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.26,
                    power: 0.96,
                    black: 0.035,
                    white: 0.985,
                },
                saturation: 0.86,
                shadows: ChromaShift::new(0.004, -0.008),
                highlights: ChromaShift::new(-0.018, 0.007),
                ..PLAIN
            },
            Self::WarmEvening => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.12,
                    power: 0.98,
                    ..TONE
                },
                saturation: 1.02,
                shadows: ChromaShift::new(0.008, -0.020),
                highlights: ChromaShift::new(-0.050, 0.028),
                ..PLAIN
            },
            Self::ColdMorning => LookRecipe {
                tone: ToneCurve {
                    contrast: -0.04,
                    power: 0.94,
                    black: 0.015,
                    white: 0.99,
                },
                saturation: 0.84,
                hue_band: Some(HueBand::skin_kept(1.18)),
                shadows: ChromaShift::new(0.012, -0.012),
                mid_tones: ChromaShift::new(0.010, -0.015),
                highlights: ChromaShift::new(0.010, -0.010),
                ..PLAIN
            },
            Self::Faded => LookRecipe {
                tone: ToneCurve {
                    contrast: -0.10,
                    power: 0.95,
                    black: 0.08,
                    white: 0.955,
                },
                saturation: 0.70,
                shadows: ChromaShift::new(0.006, -0.004),
                highlights: ChromaShift::new(-0.012, 0.003),
                ..PLAIN
            },
            Self::Clear => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.06,
                    power: 0.80,
                    ..TONE
                },
                saturation: 1.04,
                extra_for_pale_colors: 0.10,
                ..PLAIN
            },
            Self::Deep => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.55,
                    power: 1.08,
                    ..TONE
                },
                saturation: 0.92,
                shadows: ChromaShift::new(0.004, -0.008),
                ..PLAIN
            },
            Self::Night => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.12,
                    power: 1.22,
                    white: 0.95,
                    ..TONE
                },
                saturation: 0.82,
                hue_band: Some(HueBand::skin_kept(1.18)),
                shadows: ChromaShift::new(0.028, -0.022),
                mid_tones: ChromaShift::new(0.010, -0.013),
                ..PLAIN
            },
            Self::GoldenSkin => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.04,
                    power: 0.96,
                    ..TONE
                },
                hue_band: Some(HueBand {
                    center_in_degrees: SKIN_HUE_IN_DEGREES + 2.0,
                    half_width_in_degrees: 46.0,
                    turn_in_degrees: -3.0,
                    saturation: 1.10,
                    lightening: 0.035,
                    tint: ChromaShift::new(-0.014, 0.004),
                }),
                ..PLAIN
            },
            Self::Forest => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.10,
                    ..TONE
                },
                saturation: 0.94,
                hue_band: Some(HueBand {
                    center_in_degrees: 222.0,
                    half_width_in_degrees: 64.0,
                    turn_in_degrees: -28.0,
                    saturation: 0.72,
                    lightening: -0.06,
                    tint: ChromaShift::NONE,
                }),
                shadows: ChromaShift::new(0.001, -0.003),
                ..PLAIN
            },
            Self::Vivid => LookRecipe {
                tone: ToneCurve {
                    contrast: 0.20,
                    power: 0.98,
                    ..TONE
                },
                saturation: 1.10,
                extra_for_pale_colors: 0.34,
                hue_band: Some(HueBand::skin_kept(0.80)),
                ..PLAIN
            },
            Self::BlackAndWhite => LookRecipe {
                grey_weights: Some([0.30, 0.59, 0.11]),
                tone: ToneCurve {
                    contrast: 0.16,
                    black: 0.012,
                    ..TONE
                },
                ..PLAIN
            },
            Self::StrongBlackAndWhite => LookRecipe {
                grey_weights: Some([0.45, 0.45, 0.10]),
                tone: ToneCurve {
                    contrast: 0.85,
                    power: 1.02,
                    ..TONE
                },
                ..PLAIN
            },
        }
    }
}

/// A shift of the chroma: towards blue (or yellow when negative), and towards red
/// (or cyan).
#[derive(Debug, Clone, Copy)]
struct ChromaShift {
    towards_blue: f32,
    towards_red: f32,
}

impl ChromaShift {
    const NONE: Self = Self::new(0.0, 0.0);

    const fn new(towards_blue: f32, towards_red: f32) -> Self {
        Self {
            towards_blue,
            towards_red,
        }
    }
}

/// The curve every channel goes through. It never goes down.
#[derive(Debug, Clone, Copy)]
struct ToneCurve {
    /// 0 is a straight line, 1 a full S; negative takes contrast away.
    contrast: f32,
    /// Under 1 lifts the mid tones, above 1 darkens them.
    power: f32,
    /// What black becomes.
    black: f32,
    /// What white becomes.
    white: f32,
}

impl ToneCurve {
    const STRAIGHT: Self = Self {
        contrast: 0.0,
        power: 1.0,
        black: 0.0,
        white: 1.0,
    };

    fn apply(&self, level: f32) -> f32 {
        let lifted = level.clamp(0.0, 1.0).powf(self.power);
        let curved = lifted + self.contrast * lifted * (1.0 - lifted) * (2.0 * lifted - 1.0);
        self.black + curved * (self.white - self.black)
    }
}

/// Hues treated apart from the others, less and less away from the centre. Greys
/// have no hue: they are left alone.
#[derive(Debug, Clone, Copy)]
struct HueBand {
    /// The hue, in degrees from Cb towards Cr.
    center_in_degrees: f32,
    /// How far from it the band ends.
    half_width_in_degrees: f32,
    /// How much the hue turns.
    turn_in_degrees: f32,
    /// The chroma is multiplied by it.
    saturation: f32,
    /// How much brighter (or darker) the mid tones become.
    lightening: f32,
    tint: ChromaShift,
}

impl HueBand {
    /// Skin with its own saturation, before the look's.
    const fn skin_kept(saturation: f32) -> Self {
        Self {
            center_in_degrees: SKIN_HUE_IN_DEGREES,
            half_width_in_degrees: 34.0,
            turn_in_degrees: 0.0,
            saturation,
            lightening: 0.0,
            tint: ChromaShift::NONE,
        }
    }

    fn apply(&self, color: SplitColor) -> SplitColor {
        let SplitColor {
            brightness,
            blue_difference,
            red_difference,
        } = color;
        let hue = red_difference.atan2(blue_difference).to_degrees();
        let distance = ((hue - self.center_in_degrees + 540.0).rem_euclid(360.0) - 180.0).abs();
        let part = (1.0 - smooth_step(0.0, 1.0, distance / self.half_width_in_degrees))
            * smooth_step(0.01, 0.09, color.chroma());
        let (sine, cosine) = (self.turn_in_degrees.to_radians() * part).sin_cos();
        let factor = 1.0 + (self.saturation - 1.0) * part;
        SplitColor {
            brightness: brightness + self.lightening * part * 4.0 * brightness * (1.0 - brightness),
            blue_difference: (blue_difference * cosine - red_difference * sine) * factor,
            red_difference: (blue_difference * sine + red_difference * cosine) * factor,
        }
        .shifted(self.tint, part)
    }
}

/// A colour as its brightness and its chroma.
#[derive(Debug, Clone, Copy)]
struct SplitColor {
    brightness: f32,
    /// Cb, from −0.5 to 0.5.
    blue_difference: f32,
    /// Cr, from −0.5 to 0.5.
    red_difference: f32,
}

impl SplitColor {
    fn of([red, green, blue]: [f32; 3]) -> Self {
        let brightness = weighted_sum([red, green, blue], BRIGHTNESS_WEIGHTS);
        Self {
            brightness,
            blue_difference: (blue - brightness) / BLUE_DIFFERENCE_SPAN,
            red_difference: (red - brightness) / RED_DIFFERENCE_SPAN,
        }
    }

    fn chroma(&self) -> f32 {
        self.blue_difference.hypot(self.red_difference)
    }

    fn shifted(self, shift: ChromaShift, part: f32) -> Self {
        Self {
            blue_difference: self.blue_difference + shift.towards_blue * part,
            red_difference: self.red_difference + shift.towards_red * part,
            ..self
        }
    }

    fn with_chroma_times(self, factor: f32) -> Self {
        Self {
            blue_difference: self.blue_difference * factor,
            red_difference: self.red_difference * factor,
            ..self
        }
    }

    /// The colour as red, green and blue, brought back towards grey when a
    /// channel would leave 0 to 1.
    fn to_rgb(self) -> [f32; 3] {
        let brightness = self.brightness.clamp(0.0, 1.0);
        let red = self.red_difference * RED_DIFFERENCE_SPAN;
        let blue = self.blue_difference * BLUE_DIFFERENCE_SPAN;
        let [red_weight, green_weight, blue_weight] = BRIGHTNESS_WEIGHTS;
        let green = -(red * red_weight + blue * blue_weight) / green_weight;
        let differences = [red, green, blue];
        let room = differences
            .into_iter()
            .map(|difference| {
                if difference > f32::EPSILON {
                    (1.0 - brightness) / difference
                } else if difference < -f32::EPSILON {
                    -brightness / difference
                } else {
                    1.0
                }
            })
            .fold(1.0, f32::min);
        differences.map(|difference| (brightness + difference * room).clamp(0.0, 1.0))
    }
}

/// What a look does to a colour (see the module's documentation).
#[derive(Debug, Clone, Copy)]
struct LookRecipe {
    /// The weights of red, green and blue in the grey, for black and white.
    grey_weights: Option<[f32; 3]>,
    tone: ToneCurve,
    saturation: f32,
    /// More saturation for pale colours, none for those already strong.
    extra_for_pale_colors: f32,
    hue_band: Option<HueBand>,
    shadows: ChromaShift,
    mid_tones: ChromaShift,
    highlights: ChromaShift,
}

impl LookRecipe {
    /// Nothing changes.
    const PLAIN: Self = Self {
        grey_weights: None,
        tone: ToneCurve::STRAIGHT,
        saturation: 1.0,
        extra_for_pale_colors: 0.0,
        hue_band: None,
        shadows: ChromaShift::NONE,
        mid_tones: ChromaShift::NONE,
        highlights: ChromaShift::NONE,
    };

    fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        if let Some(weights) = self.grey_weights {
            return [self.tone.apply(weighted_sum(rgb, weights)); 3];
        }
        let mut color = SplitColor::of(rgb.map(|level| self.tone.apply(level)));
        if let Some(hue_band) = &self.hue_band {
            color = hue_band.apply(color);
        }
        let paleness = 1.0 - smooth_step(0.0, 0.38, color.chroma());
        color = color.with_chroma_times(self.saturation + self.extra_for_pale_colors * paleness);
        let brightness = color.brightness;
        // Black keeps no tint, nor white all of it: a tinted black bar looks wrong.
        let in_shadows =
            smooth_step(0.0, 0.22, brightness) * (1.0 - smooth_step(0.22, 0.62, brightness));
        let in_mid_tones =
            smooth_step(0.12, 0.42, brightness) * (1.0 - smooth_step(0.50, 0.95, brightness));
        let in_highlights =
            smooth_step(0.38, 0.88, brightness) * (1.0 - 0.55 * smooth_step(0.90, 1.0, brightness));
        color
            .shifted(self.shadows, in_shadows)
            .shifted(self.mid_tones, in_mid_tones)
            .shifted(self.highlights, in_highlights)
            .to_rgb()
    }
}

fn weighted_sum(values: [f32; 3], weights: [f32; 3]) -> f32 {
    values
        .iter()
        .zip(weights)
        .map(|(value, weight)| value * weight)
        .sum()
}

/// 0 up to `start`, 1 from `end` on, and a smooth way between them.
fn smooth_step(start: f32, end: f32, value: f32) -> f32 {
    let part = ((value - start) / (end - start)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// `value` as the file's text gives it back.
fn as_written(value: f32) -> f32 {
    ((f64::from(value) * VALUE_STEPS).round() / VALUE_STEPS) as f32
}

/// A name of its own to write `file_path` under before it is whole: two clips may
/// be given the same look at the same moment.
fn unfinished_file_beside(file_path: &Path) -> PathBuf {
    static WRITTEN: AtomicU32 = AtomicU32::new(0);
    let number = WRITTEN.fetch_add(1, Ordering::Relaxed);
    let mut name = file_path.as_os_str().to_os_string();
    name.push(format!(".{}-{number}.part", std::process::id()));
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every fourth level: 0, 0.125 … 1.
    fn levels() -> impl Iterator<Item = f32> + Clone {
        (0..=8).map(|step| step as f32 / 8.0)
    }

    fn largest_gap(first: [f32; 3], second: [f32; 3]) -> f32 {
        first
            .iter()
            .zip(second)
            .map(|(one, other)| (one - other).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn every_table_is_a_cube_of_colours_that_exist() {
        for look in ReadyLook::ALL {
            let entries = look.entries();
            assert_eq!(entries.len(), 33 * 33 * 33, "{look:?}");
            assert!(
                entries
                    .iter()
                    .flatten()
                    .all(|value| (0.0..=1.0).contains(value)),
                "{look:?}"
            );
            let table = look.table().unwrap();
            assert_eq!(table.size(), 33);
            assert_eq!(table.shape(), LookupTableShape::ThreeDimensional);
            assert!(
                Arc::ptr_eq(&table, &look.table().unwrap()),
                "computed twice"
            );
        }
    }

    #[test]
    fn a_lighter_grey_never_comes_out_darker() {
        // A twentieth of one of a video's levels: near white, a tint fading out
        // takes back up to 0.02 of a level, which no picture can show.
        let invisible = 0.05 / 255.0;
        for look in ReadyLook::ALL {
            let table = look.table().unwrap();
            let grey = |level: u8| table.look_up([f32::from(level) / 255.0; 3]);
            let mut lightest_so_far = grey(0);
            for level in 1..=255 {
                let shown = grey(level);
                for channel in 0..3 {
                    assert!(
                        shown[channel] >= lightest_so_far[channel] - invisible,
                        "{look:?} at {level}: {shown:?} after {lightest_so_far:?}"
                    );
                    lightest_so_far[channel] = lightest_so_far[channel].max(shown[channel]);
                }
            }
            assert!(grey(0)[1] < grey(128)[1] && grey(128)[1] < grey(255)[1]);
        }
    }

    #[test]
    fn colours_side_by_side_stay_side_by_side() {
        // A jump draws bands in a sky: between two levels of a video (1/255), no
        // channel may move more than a few levels.
        let step = 1.0 / 255.0;
        for look in ReadyLook::ALL {
            let recipe = look.recipe();
            for red in levels() {
                for green in levels() {
                    for blue in levels() {
                        let here = recipe.apply([red, green, blue]);
                        let beside = recipe.apply([red, green, (blue - step).max(0.0)]);
                        let gap = largest_gap(here, beside);
                        assert!(gap < 8.0 * step, "{look:?} at {red} {green} {blue}: {gap}");
                    }
                }
            }
        }
    }

    #[test]
    fn black_and_white_looks_have_no_colour() {
        for look in [ReadyLook::BlackAndWhite, ReadyLook::StrongBlackAndWhite] {
            for color in [[1.0, 0.2, 0.1], [0.1, 0.6, 0.3], [0.2, 0.3, 0.9]] {
                let [red, green, blue] = look.table().unwrap().look_up(color);
                assert_eq!((red, green), (green, blue), "{look:?}");
            }
            assert_eq!(look.default_strength(), 1.0);
        }
    }

    #[test]
    fn looks_for_one_range_of_hues_leave_greys_alone() {
        for look in [ReadyLook::GoldenSkin, ReadyLook::Forest] {
            let table = look.table().unwrap();
            for level in levels() {
                let gap = largest_gap(table.look_up([level; 3]), [level; 3]);
                assert!(gap < 0.02, "{look:?} at {level}: {gap}");
            }
        }
    }

    #[test]
    fn a_skin_stays_a_skin() {
        // The light and dark skins of a colour chart: red above green above blue,
        // in every colour look, at full strength.
        for skin in [[194.0, 150.0, 130.0], [115.0, 82.0, 68.0]] {
            for look in &ReadyLook::ALL[..10] {
                let [red, green, blue] = look
                    .table()
                    .unwrap()
                    .look_up(skin.map(|level| level / 255.0));
                assert!(red > green + 0.02, "{look:?}: {red} {green} {blue}");
                assert!(green > blue - 0.012, "{look:?}: {red} {green} {blue}");
            }
        }
    }

    #[test]
    fn a_file_name_names_its_look_whatever_the_system_it_comes_from() {
        for look in ReadyLook::ALL {
            assert_eq!(ReadyLook::with_id(look.id()), Some(look));
            assert_eq!(ReadyLook::of_file(Path::new(&look.file_name())), Some(look));
        }
        let night = Some(ReadyLook::Night);
        assert_eq!(
            ReadyLook::of_file(Path::new("C:\\Kadr\\looks\\kadr-look-night.cube")),
            night
        );
        assert_eq!(
            ReadyLook::of_file(Path::new("/data/Looks/kadr-look-night.cube")),
            night
        );
        for other in [
            "night.cube",
            "kadr-look-night.png",
            "kadr-look-.cube",
            "kadr-look-day.cube",
        ] {
            assert_eq!(ReadyLook::of_file(Path::new(other)), None, "{other}");
        }
    }

    #[test]
    fn the_file_holds_the_same_table_and_is_written_once() {
        let folder = tempfile::tempdir().unwrap();
        let looks = folder.path().join("looks");

        let file_path = ReadyLook::WarmEvening.write_cube_file(&looks).unwrap();
        let read = ColorLookupTable::from_cube_text(&fs::read_to_string(&file_path).unwrap());
        assert_eq!(
            read.unwrap().fingerprint(),
            ReadyLook::WarmEvening.table().unwrap().fingerprint()
        );
        assert_eq!(fs::read_dir(&looks).unwrap().count(), 1, "no .part left");

        // The user's own changes to the file stay.
        fs::write(&file_path, "changed").unwrap();
        ReadyLook::WarmEvening.write_cube_file(&looks).unwrap();
        assert_eq!(fs::read_to_string(&file_path).unwrap(), "changed");
    }
}
