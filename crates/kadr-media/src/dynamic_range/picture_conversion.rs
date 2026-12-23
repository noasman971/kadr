//! Converting a whole HDR or wide-gamut picture into an SDR one, quickly.
//!
//! For each pixel:
//!
//! 1. YUV to the R'G'B' signal, with the source's matrix;
//! 2. the signal to light, through a table of [`LIGHT_TABLE_SIZE`] entries (for
//!    HLG, the light of the scene, then multiplied by a power of its luminance:
//!    the light of the screen);
//! 3. BT.2020 light to BT.709 light, a colour BT.709 cannot show being brought
//!    back with just enough grey;
//! 4. tone mapping: one gain for the three colours, from the brightest, so that
//!    hues do not turn;
//! 5. light to the R'G'B' of an SDR screen (gamma 2.2), then to BT.709 YUV, U
//!    and V being the average of their 2 × 2 block.
//!
//! The powers are read from tables, and pixels go [`RUN_LENGTH`] at a time through
//! short loops without branches: the compiler turns them into vector
//! instructions. One long loop doing everything took 1.7 times longer, having more
//! numbers at hand than the processor has registers. A 3D table of the whole
//! conversion was tried first and dropped: HLG and PQ pack so much light into a
//! few codes that it was up to 10 codes off on plain greys (decision record 0072).

use rayon::prelude::*;

use super::source_colors::{SourceColors, TransferCurve};
use super::stored_picture::{PlaneSource, StoredPicture};
use super::transfer_curves::{
    HLG_LUMINANCE_EXPONENT, HLG_PEAK, SDR_GAMMA, TONE_MAPPING_KNEE, TONE_MAPPING_RELATIVE_PEAK,
    light_of_signal, luminance_weights, matrix_to_bt709,
};
use crate::video_frame::{YuvColorSpace, YuvPicture, YuvPlaneSizeError, YuvRange};

/// Pixels converted together, on one row (even: U and V cover two pixels).
const RUN_LENGTH: usize = 32;
/// U or V samples covering a run.
const CHROMA_RUN_LENGTH: usize = RUN_LENGTH / 2;

/// Entries of the table from the signal to light: four for each 10-bit code.
const LIGHT_TABLE_SIZE: usize = 4096;
/// The last entry: a signal of 1.
const LAST_LIGHT_ENTRY: f32 = (LIGHT_TABLE_SIZE - 1) as f32;

/// Adding it to a number from 0 to 2²³ leaves that number, rounded, in the low
/// bits of the sum: a rounding every processor does on several numbers at once.
const ROUNDING_SHIFT: f32 = 8_388_608.0;

/// Light so faint that adding it changes nothing, but keeps a black pixel from
/// dividing zero by zero.
const LEAST_LIGHT: f32 = 1e-20;

/// One value for each pixel of a run.
type Run = [f32; RUN_LENGTH];

/// Converts pictures, keeping what it prepared for the last colours it met.
#[derive(Default)]
pub(crate) struct SdrConverter {
    prepared: Option<PreparedConversion>,
}

impl SdrConverter {
    /// `picture` in SDR: BT.709, limited range, 8 bits. Rows are converted in
    /// parallel.
    ///
    /// # Errors
    ///
    /// Fails when the picture's size does not fit its planes; it never should.
    pub(crate) fn convert(
        &mut self,
        picture: &StoredPicture<'_>,
    ) -> Result<YuvPicture, YuvPlaneSizeError> {
        let is_prepared = self.prepared.as_ref().is_some_and(|prepared| {
            prepared.colors == picture.colors && prepared.bit_depth == picture.bit_depth
        });
        if !is_prepared {
            self.prepared = None;
        }
        self.prepared
            .get_or_insert_with(|| PreparedConversion::new(picture.colors, picture.bit_depth))
            .convert(picture)
    }
}

/// The numbers of one conversion.
struct PreparedConversion {
    colors: SourceColors,
    bit_depth: u32,
    /// The light of each signal, from 0 to 1.
    light_table: Box<[f32; LIGHT_TABLE_SIZE]>,
    /// From a Y sample to a table position: a scale and an offset.
    luma_to_position: [f32; 2],
    /// The U or V sample of a grey.
    neutral_chroma: f32,
    /// What V adds to red, U and V to green, and U to blue, in table positions.
    red_from_v: f32,
    green_from_u: f32,
    green_from_v: f32,
    blue_from_u: f32,
    /// How much each source colour counts in the luminance.
    luminance_weights: [f32; 3],
    /// From the source's light to BT.709 light.
    to_bt709: [[f32; 3]; 3],
    /// How the light read from the table is brought to an SDR screen.
    light_kind: LightKind,
    /// The signal that makes an SDR screen show a light from 0 to 1.
    sdr_signals: LightTable<8192>,
}

/// What the light read from the table is.
enum LightKind {
    /// HLG: the light of the filmed scene. The table gives what to multiply it by,
    /// from its luminance, to have the light of the screen in reference whites.
    Scene(LightTable<2048>),
    /// PQ: the light of the screen, in reference whites.
    Screen,
    /// SDR in BT.2020 colours: the light of an ordinary screen, white being 1.
    Ordinary,
}

/// The numbers of a conversion, for a shader that does the same (`gpu_reading`, on
/// Android). Positions are entries of `light_table`, from 0 to its last one.
#[cfg(all(feature = "mediacodec", target_os = "android"))]
pub(crate) struct ConversionNumbers {
    /// The light of each signal, from black to the brightest.
    pub(crate) light_table: Vec<f32>,
    /// The position of a Y sample: multiplied by the first, plus the second.
    pub(crate) luma_to_position: [f32; 2],
    /// The U and V samples of greys.
    pub(crate) neutral_chroma: f32,
    /// What U and V add to the positions of red, green and blue.
    pub(crate) position_from_chroma: [[f32; 2]; 3],
    /// The part of each colour in the luminance.
    pub(crate) luminance_weights: [f32; 3],
    /// The source's light to BT.709's, row by row.
    pub(crate) to_bt709: [[f32; 3]; 3],
    /// The kind of light of the source.
    pub(crate) transfer: TransferCurve,
    /// The brightest light of a scene on an HLG screen, and the exponent of its
    /// luminance.
    pub(crate) scene_to_screen: [f32; 2],
    /// Where the tone mapping starts, and what the brightest light weighs in it.
    pub(crate) tone_mapping: [f32; 2],
    /// The part of red, green and blue in a BT.709 Y.
    pub(crate) sdr_luma_weights: [f32; 3],
    /// The exponent from light to an SDR signal.
    pub(crate) sdr_exponent: f32,
}

#[cfg(all(feature = "mediacodec", target_os = "android"))]
impl ConversionNumbers {
    /// Those for pictures of `bit_depth` bits in `colors`.
    pub(crate) fn new(colors: SourceColors, bit_depth: u32) -> Self {
        let prepared = PreparedConversion::new(colors, bit_depth);
        Self {
            light_table: prepared.light_table.to_vec(),
            luma_to_position: prepared.luma_to_position,
            neutral_chroma: prepared.neutral_chroma,
            position_from_chroma: [
                [0.0, prepared.red_from_v],
                [prepared.green_from_u, prepared.green_from_v],
                [prepared.blue_from_u, 0.0],
            ],
            luminance_weights: prepared.luminance_weights,
            to_bt709: prepared.to_bt709,
            transfer: colors.transfer,
            scene_to_screen: [HLG_PEAK as f32, HLG_LUMINANCE_EXPONENT as f32],
            tone_mapping: [
                TONE_MAPPING_KNEE as f32,
                (1.0 / (TONE_MAPPING_RELATIVE_PEAK * TONE_MAPPING_RELATIVE_PEAK)) as f32,
            ],
            sdr_luma_weights: BT709_WEIGHTS,
            sdr_exponent: (1.0 / SDR_GAMMA) as f32,
        }
    }
}

impl PreparedConversion {
    fn new(colors: SourceColors, bit_depth: u32) -> Self {
        let mut light_table = Box::new([0.0; LIGHT_TABLE_SIZE]);
        for (index, light) in light_table.iter_mut().enumerate() {
            let signal = index as f64 / f64::from(LAST_LIGHT_ENTRY);
            *light = light_of_signal(signal, colors.transfer) as f32;
        }
        let depth_scale = f64::from(1_u32 << (bit_depth - 8));
        let (black, luma_span, chroma_span) = match colors.range {
            YuvRange::Limited => (16.0 * depth_scale, 219.0 * depth_scale, 224.0 * depth_scale),
            YuvRange::Full => {
                let largest = f64::from((1_u32 << bit_depth) - 1);
                (0.0, largest, largest)
            }
        };
        let positions = f64::from(LAST_LIGHT_ENTRY);
        let luma_scale = positions / luma_span;
        let chroma_scale = positions / chroma_span;
        let (red_weight, blue_weight) = colors.matrix.red_and_blue_weights();
        let green_weight = 1.0 - red_weight - blue_weight;
        // R' = Y' + 2(1−Kr)·Cr ; B' = Y' + 2(1−Kb)·Cb ; Kr·R' + Kg·G' + Kb·B' = Y'.
        let red_from_cr = 2.0 * (1.0 - red_weight);
        let blue_from_cb = 2.0 * (1.0 - blue_weight);
        Self {
            colors,
            bit_depth,
            light_table,
            luma_to_position: [luma_scale as f32, (-black * luma_scale) as f32],
            neutral_chroma: (128.0 * depth_scale) as f32,
            red_from_v: (red_from_cr * chroma_scale) as f32,
            green_from_u: (-blue_weight * blue_from_cb / green_weight * chroma_scale) as f32,
            green_from_v: (-red_weight * red_from_cr / green_weight * chroma_scale) as f32,
            blue_from_u: (blue_from_cb * chroma_scale) as f32,
            luminance_weights: luminance_weights(colors.primaries).map(|weight| weight as f32),
            to_bt709: matrix_to_bt709(colors.primaries).map(|row| row.map(|value| value as f32)),
            light_kind: match colors.transfer {
                TransferCurve::Sdr => LightKind::Ordinary,
                TransferCurve::Hlg => LightKind::Scene(LightTable::new(|luminance| {
                    HLG_PEAK * luminance.powf(HLG_LUMINANCE_EXPONENT)
                })),
                TransferCurve::Pq => LightKind::Screen,
            },
            sdr_signals: LightTable::new(|light| light.powf(1.0 / SDR_GAMMA)),
        }
    }

    fn convert(&self, picture: &StoredPicture<'_>) -> Result<YuvPicture, YuvPlaneSizeError> {
        let (width, height) = (picture.width, picture.height);
        let chroma_width = width.div_ceil(2);
        let chroma_length = chroma_width * height.div_ceil(2);
        let mut y_plane = vec![0; width * height];
        let mut u_plane = vec![0; chroma_length];
        let mut v_plane = vec![0; chroma_length];
        // Two rows of Y go with one of U and V.
        y_plane
            .par_chunks_mut((width * 2).max(1))
            .zip(u_plane.par_chunks_mut(chroma_width.max(1)))
            .zip(v_plane.par_chunks_mut(chroma_width.max(1)))
            .enumerate()
            .for_each(|(chroma_row, ((y_rows, u_row), v_row))| {
                self.convert_row_pair(picture, chroma_row, y_rows, u_row, v_row);
            });
        YuvPicture::from_planes(
            width as u32,
            height as u32,
            y_plane,
            u_plane,
            v_plane,
            YuvColorSpace::BT709_LIMITED,
        )
    }

    /// Converts the pixels of one row of U and V: two rows of Y, or the last one
    /// alone when the height is odd.
    fn convert_row_pair(
        &self,
        picture: &StoredPicture<'_>,
        chroma_row: usize,
        y_rows: &mut [u8],
        u_row: &mut [u8],
        v_row: &mut [u8],
    ) {
        let width = picture.width;
        let (top_row, bottom_row) = y_rows.split_at_mut(width);
        let has_bottom_row = !bottom_row.is_empty();
        let [y_source, u_source, v_source] = &picture.planes;
        let chroma_runs = u_row
            .chunks_mut(CHROMA_RUN_LENGTH)
            .zip(v_row.chunks_mut(CHROMA_RUN_LENGTH))
            .enumerate();
        for (run_index, (u_run, v_run)) in chroma_runs {
            let first_chroma_column = run_index * CHROMA_RUN_LENGTH;
            let first_column = run_index * RUN_LENGTH;
            let offsets = self.color_offsets(
                &read_run(u_source, chroma_row, first_chroma_column, u_run.len()),
                &read_run(v_source, chroma_row, first_chroma_column, v_run.len()),
            );
            let column_count = RUN_LENGTH.min(width - first_column);
            let convert_row = |row: usize, target: &mut [u8]| -> [Run; 3] {
                let luma = read_run::<RUN_LENGTH>(y_source, row, first_column, column_count);
                let color = self.convert_run(&luma, &offsets);
                write_luma(
                    &color,
                    &mut target[first_column..first_column + column_count],
                );
                color
            };
            let top = convert_row(chroma_row * 2, top_row);
            let bottom = if has_bottom_row {
                convert_row(chroma_row * 2 + 1, bottom_row)
            } else {
                top
            };
            write_chroma(&top, &bottom, u_run, v_run);
        }
    }

    /// What U and V add to the red, green and blue of each pixel of a run, in
    /// table positions.
    fn color_offsets(
        &self,
        u_samples: &[u16; CHROMA_RUN_LENGTH],
        v_samples: &[u16; CHROMA_RUN_LENGTH],
    ) -> [Run; 3] {
        let mut offsets = [[0.0; RUN_LENGTH]; 3];
        for column in 0..RUN_LENGTH {
            let u = f32::from(u_samples[column / 2]) - self.neutral_chroma;
            let v = f32::from(v_samples[column / 2]) - self.neutral_chroma;
            offsets[0][column] = self.red_from_v * v;
            offsets[1][column] = self.green_from_u * u + self.green_from_v * v;
            offsets[2][column] = self.blue_from_u * u;
        }
        offsets
    }

    /// The SDR R'G'B' (0 to 1) of a run of pixels.
    #[inline(always)]
    fn convert_run(&self, luma: &[u16; RUN_LENGTH], offsets: &[Run; 3]) -> [Run; 3] {
        let (luminance, mut color) = self.bt709_light(&self.source_light(luma, offsets));
        let gains = self.gains_to_sdr_screen(&luminance, &color);
        for channel in &mut color {
            for column in 0..RUN_LENGTH {
                channel[column] *= gains[column];
            }
            *channel = self.sdr_signals.read(channel);
        }
        color
    }

    /// The light of a run of pixels, in the source's primaries.
    #[inline(always)]
    fn source_light(&self, luma: &[u16; RUN_LENGTH], offsets: &[Run; 3]) -> [Run; 3] {
        let [luma_scale, luma_offset] = self.luma_to_position;
        let mut positions = [[0_u32; RUN_LENGTH]; 3];
        for (channel_positions, channel_offsets) in positions.iter_mut().zip(offsets) {
            for column in 0..RUN_LENGTH {
                let position =
                    f32::from(luma[column]) * luma_scale + luma_offset + channel_offsets[column];
                let position = smallest(largest(position, 0.0), LAST_LIGHT_ENTRY);
                channel_positions[column] = (position + ROUNDING_SHIFT).to_bits();
            }
        }
        positions.map(|channel| {
            // The rounding shift leaves the entry's number in the low bits.
            channel.map(|bits| self.light_table[bits as usize % LIGHT_TABLE_SIZE])
        })
    }

    /// The luminance of a run of pixels, and their light in BT.709's primaries: a
    /// colour outside what they can show gets just enough grey to come back.
    #[inline(always)]
    fn bt709_light(&self, source: &[Run; 3]) -> (Run, [Run; 3]) {
        let weighted_sums = |weights: &[f32; 3]| -> Run {
            let mut sums = [0.0; RUN_LENGTH];
            for column in 0..RUN_LENGTH {
                sums[column] = weights[0] * source[0][column]
                    + weights[1] * source[1][column]
                    + weights[2] * source[2][column];
            }
            sums
        };
        // The gamut matrix does not change the luminance.
        let luminance = weighted_sums(&self.luminance_weights);
        let mut light = [
            weighted_sums(&self.to_bt709[0]),
            weighted_sums(&self.to_bt709[1]),
            weighted_sums(&self.to_bt709[2]),
        ];
        let mut kept = [0.0; RUN_LENGTH];
        for column in 0..RUN_LENGTH {
            let lowest = smallest(
                smallest(light[0][column], light[1][column]),
                smallest(light[2][column], 0.0),
            );
            let luminance = luminance[column] + LEAST_LIGHT;
            kept[column] = luminance / (luminance - lowest);
        }
        for channel in &mut light {
            for column in 0..RUN_LENGTH {
                let grey = luminance[column];
                let brought_back = grey + kept[column] * (channel[column] - grey);
                channel[column] = largest(brought_back, 0.0);
            }
        }
        (luminance, light)
    }

    /// What to multiply the BT.709 light of each pixel of a run by, so that an SDR
    /// screen can show it: the same for its three colours.
    #[inline(always)]
    fn gains_to_sdr_screen(&self, luminance: &Run, light: &[Run; 3]) -> Run {
        let mut brightest = [0.0; RUN_LENGTH];
        for column in 0..RUN_LENGTH {
            let red_or_green = largest(light[0][column], light[1][column]);
            brightest[column] = largest(red_or_green, light[2][column]);
        }
        match &self.light_kind {
            LightKind::Scene(screen_gains) => {
                let mut gains = screen_gains.read(luminance);
                for column in 0..RUN_LENGTH {
                    gains[column] *= tone_mapping_gain(brightest[column] * gains[column]);
                }
                gains
            }
            LightKind::Screen => brightest.map(tone_mapping_gain),
            LightKind::Ordinary => brightest.map(|light| 1.0 / largest(light, 1.0)),
        }
    }
}

/// A function of a light from 0 to 1, read from a table whose steps are finer in
/// the dark, as eyes and signals are: `LENGTH / OCTAVES` entries from any light to
/// its double. `LENGTH` is a power of two.
struct LightTable<const LENGTH: usize> {
    entries: Box<[f32; LENGTH]>,
}

/// How many times light doubles from the first entry of a [`LightTable`] to its
/// last; fainter light is black.
const OCTAVES: usize = 32;
/// Bits of a float's mantissa.
const MANTISSA_BITS: u32 = 23;
/// The bits of the faintest light of a table, 2⁻³²: the exponent of a float comes
/// before its mantissa, so its bits grow like its logarithm.
const FAINTEST_LIGHT_BITS: u32 = (127 - OCTAVES as u32) << MANTISSA_BITS;
/// The largest float under 1, for the last entry.
const JUST_UNDER_ONE: f32 = 1.0 - f32::EPSILON / 2.0;

impl<const LENGTH: usize> LightTable<LENGTH> {
    /// Bits of a float below those that choose its entry.
    const DROPPED_BITS: u32 = MANTISSA_BITS - (LENGTH / OCTAVES).ilog2();

    fn new(value_of: impl Fn(f64) -> f64) -> Self {
        let mut entries = Box::new([0.0; LENGTH]);
        for (index, entry) in entries.iter_mut().enumerate() {
            let first_bits = FAINTEST_LIGHT_BITS + ((index as u32) << Self::DROPPED_BITS);
            let middle = f32::from_bits(first_bits + (1 << (Self::DROPPED_BITS - 1)));
            *entry = value_of(f64::from(middle)) as f32;
        }
        // Black and white are exact.
        entries[0] = value_of(0.0) as f32;
        entries[LENGTH - 1] = value_of(1.0) as f32;
        Self { entries }
    }

    /// The function's value for each light.
    #[inline(always)]
    fn read(&self, light: &Run) -> Run {
        const FAINTEST_LIGHT: f32 = f32::from_bits(FAINTEST_LIGHT_BITS);
        let mut positions = [0_u32; RUN_LENGTH];
        for column in 0..RUN_LENGTH {
            let light = smallest(largest(light[column], FAINTEST_LIGHT), JUST_UNDER_ONE);
            positions[column] = (light.to_bits() - FAINTEST_LIGHT_BITS) >> Self::DROPPED_BITS;
        }
        positions.map(|position| self.entries[position as usize % LENGTH])
    }
}

/// Reads `count` samples of a row, the rest of the run repeating the last one.
#[inline(always)]
fn read_run<const LENGTH: usize>(
    plane: &PlaneSource<'_>,
    row: usize,
    first_column: usize,
    count: usize,
) -> [u16; LENGTH] {
    let mut samples = [0; LENGTH];
    plane.read_samples(row, first_column, &mut samples[..count]);
    if count > 0 && count < LENGTH {
        let last = samples[count - 1];
        samples[count..].fill(last);
    }
    samples
}

/// What to multiply a colour by so that its brightest component, `light` (in
/// reference whites), fits an SDR screen (decision record 0072): 1 up to the
/// knee.
#[inline(always)]
fn tone_mapping_gain(light: f32) -> f32 {
    const KNEE: f32 = TONE_MAPPING_KNEE as f32;
    const HEADROOM: f32 = 1.0 - KNEE;
    const PEAK_FACTOR: f32 =
        (1.0 / (TONE_MAPPING_RELATIVE_PEAK * TONE_MAPPING_RELATIVE_PEAK)) as f32;
    let bounded = largest(light, KNEE);
    let above = (bounded - KNEE) / HEADROOM;
    let compressed = above * (1.0 + above * PEAK_FACTOR) / (1.0 + above);
    let shown = smallest(KNEE + HEADROOM * compressed, 1.0);
    shown / bounded
}

/// The larger of two numbers, neither being NaN: unlike `f32::max`, one
/// instruction on several numbers at once.
#[inline(always)]
fn largest(first: f32, second: f32) -> f32 {
    if first > second { first } else { second }
}

/// The smaller of two numbers, neither being NaN (see [`largest`]).
#[inline(always)]
fn smallest(first: f32, second: f32) -> f32 {
    if first < second { first } else { second }
}

/// Y' of an SDR R'G'B' colour, from 0 to 1.
#[inline(always)]
fn sdr_luma(red: f32, green: f32, blue: f32) -> f32 {
    let [red_weight, green_weight, blue_weight] = BT709_WEIGHTS;
    red_weight * red + green_weight * green + blue_weight * blue
}

/// BT.709's weights of red, green and blue in Y'.
const BT709_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// The nearest whole number of a value from 0 to 255.
#[inline(always)]
fn to_byte(value: f32) -> u8 {
    (value + ROUNDING_SHIFT).to_bits() as u8
}

/// Writes the Y samples (BT.709, limited range) of a run of R'G'B' colours.
#[inline(always)]
fn write_luma([red, green, blue]: &[Run; 3], target: &mut [u8]) {
    let mut samples = [0; RUN_LENGTH];
    for column in 0..RUN_LENGTH {
        let luma = sdr_luma(red[column], green[column], blue[column]);
        samples[column] = to_byte(16.0 + 219.0 * smallest(luma, 1.0));
    }
    target.copy_from_slice(&samples[..target.len()]);
}

/// Writes the U and V samples (BT.709, limited range) of a run of two rows of
/// R'G'B' colours, each the average of a 2 × 2 block.
#[inline(always)]
fn write_chroma(top: &[Run; 3], bottom: &[Run; 3], u_target: &mut [u8], v_target: &mut [u8]) {
    const CB_SCALE: f32 = 224.0 / (2.0 * (1.0 - BT709_WEIGHTS[2]));
    const CR_SCALE: f32 = 224.0 / (2.0 * (1.0 - BT709_WEIGHTS[0]));
    let mut averages = [[0.0; CHROMA_RUN_LENGTH]; 3];
    for (average, (top, bottom)) in averages.iter_mut().zip(top.iter().zip(bottom)) {
        for (column, average) in average.iter_mut().enumerate() {
            let (left, right) = (column * 2, column * 2 + 1);
            *average = 0.25 * (top[left] + top[right] + bottom[left] + bottom[right]);
        }
    }
    let [red, green, blue] = &averages;
    let mut u_samples = [0; CHROMA_RUN_LENGTH];
    let mut v_samples = [0; CHROMA_RUN_LENGTH];
    for column in 0..CHROMA_RUN_LENGTH {
        let luma = sdr_luma(red[column], green[column], blue[column]);
        u_samples[column] = to_byte(128.0 + CB_SCALE * (blue[column] - luma));
        v_samples[column] = to_byte(128.0 + CR_SCALE * (red[column] - luma));
    }
    u_target.copy_from_slice(&u_samples[..u_target.len()]);
    v_target.copy_from_slice(&v_samples[..v_target.len()]);
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::source_colors::{SourceMatrix, SourcePrimaries};
    use super::super::stored_picture::SampleStorage;
    use super::super::transfer_curves::exact::{
        limited_samples_of, sdr_color_of, signal_of, signal_showing, weighted_sum,
    };
    use super::super::transfer_curves::matrix_to_bt709 as exact_matrix_to_bt709;
    use super::*;

    const HLG: SourceColors = bt2020(TransferCurve::Hlg);
    const PQ: SourceColors = bt2020(TransferCurve::Pq);
    const WIDE_GAMUT_SDR: SourceColors = bt2020(TransferCurve::Sdr);

    const fn bt2020(transfer: TransferCurve) -> SourceColors {
        SourceColors {
            matrix: SourceMatrix::Bt2020,
            range: YuvRange::Limited,
            primaries: SourcePrimaries::Bt2020,
            transfer,
        }
    }

    /// A picture whose 2 × 2 blocks each have one colour, given as Y, U and V
    /// samples, on one row of blocks.
    struct Blocks {
        width: usize,
        planes: [Vec<u8>; 3],
        storage: SampleStorage,
    }

    impl Blocks {
        fn new(samples: &[[u16; 3]], storage: SampleStorage) -> Self {
            let stored = |value: u16| -> Vec<u8> {
                match storage {
                    SampleStorage::EightBits => vec![value as u8],
                    SampleStorage::TenBitsLow => value.to_le_bytes().to_vec(),
                    SampleStorage::TenBitsHigh => (value << 6).to_le_bytes().to_vec(),
                }
            };
            let plane = |channel: usize, repeats: usize| -> Vec<u8> {
                samples
                    .iter()
                    .flat_map(|sample| stored(sample[channel]).repeat(repeats))
                    .collect()
            };
            let luma_row = plane(0, 2);
            Self {
                width: samples.len() * 2,
                planes: [luma_row.repeat(2), plane(1, 1), plane(2, 1)],
                storage,
            }
        }

        fn as_stored(&self, colors: SourceColors) -> StoredPicture<'_> {
            let pixel_step = if self.storage == SampleStorage::EightBits {
                1
            } else {
                2
            };
            let row_samples = [self.width, self.width / 2, self.width / 2];
            StoredPicture {
                width: self.width,
                height: 2,
                planes: std::array::from_fn(|index| PlaneSource::Buffer {
                    bytes: &self.planes[index],
                    row_step: row_samples[index] * pixel_step,
                    pixel_step,
                    storage: self.storage,
                }),
                bit_depth: self.storage.bit_depth(),
                colors,
            }
        }
    }

    /// The SDR samples each of `samples`' colours becomes.
    fn converted(
        samples: &[[u16; 3]],
        storage: SampleStorage,
        colors: SourceColors,
    ) -> Vec<[u8; 3]> {
        let blocks = Blocks::new(samples, storage);
        let picture = SdrConverter::default()
            .convert(&blocks.as_stored(colors))
            .unwrap();
        assert_eq!(picture.color_space(), YuvColorSpace::BT709_LIMITED);
        (0..samples.len())
            .map(|index| {
                [
                    picture.y_plane()[index * 2],
                    picture.u_plane()[index],
                    picture.v_plane()[index],
                ]
            })
            .collect()
    }

    /// What the exact maths make of stored samples, not rounded.
    fn exactly_converted(sample: [u16; 3], bit_depth: u32, colors: SourceColors) -> [f64; 3] {
        let sdr = sdr_color_of(signal_of(sample.map(f64::from), bit_depth, colors), colors);
        let bt709 = SourceColors {
            matrix: SourceMatrix::Bt709,
            ..colors
        };
        limited_samples_of(sdr, 8, bt709)
    }

    /// Colours all over the 10-bit limited range of Y, U and V.
    fn grid_of_samples() -> Vec<[u16; 3]> {
        let mut samples = Vec::new();
        for y in (64..=940).step_by(12) {
            for u in (64..=960).step_by(28) {
                for v in (64..=960).step_by(28) {
                    samples.push([y, u, v]);
                }
            }
        }
        samples
    }

    #[test]
    fn the_fast_conversion_agrees_with_the_exact_one() {
        // Half a code of rounding, and what the tables add. Colours with a nearly
        // black component go further: there, half a code of the 10-bit source moves
        // the exact result by up to 3 codes too.
        const USUAL_DIFFERENCE: f64 = 1.0;
        const LARGEST_DIFFERENCE: f64 = 3.0;
        const LARGEST_SHARE_OF_UNUSUAL_COLOURS: f64 = 0.001;
        let samples = grid_of_samples();
        for colors in [
            HLG,
            PQ,
            WIDE_GAMUT_SDR,
            SourceColors {
                range: YuvRange::Full,
                ..HLG
            },
            SourceColors {
                matrix: SourceMatrix::Bt709,
                primaries: SourcePrimaries::Bt709,
                ..PQ
            },
        ] {
            let converted = converted(&samples, SampleStorage::TenBitsLow, colors);
            let mut unusual_colors = 0;
            let mut largest_difference = 0.0_f64;
            for (sample, converted) in samples.iter().zip(&converted) {
                let expected = exactly_converted(*sample, 10, colors);
                let difference = converted
                    .iter()
                    .zip(expected)
                    .map(|(value, expected)| (f64::from(*value) - expected).abs())
                    .fold(0.0, f64::max);
                assert!(
                    difference <= LARGEST_DIFFERENCE,
                    "{colors:?} {sample:?}: {converted:?} instead of {expected:?}"
                );
                largest_difference = largest_difference.max(difference);
                unusual_colors += usize::from(difference > USUAL_DIFFERENCE);
            }
            let share = unusual_colors as f64 / samples.len() as f64;
            println!(
                "{colors:?}: at most {largest_difference:.2} codes from the exact maths, \
                 {unusual_colors} of {} colours more than {USUAL_DIFFERENCE}",
                samples.len()
            );
            assert!(
                share <= LARGEST_SHARE_OF_UNUSUAL_COLOURS,
                "{colors:?}: {unusual_colors} colours are off"
            );
        }
    }

    #[test]
    fn every_storage_gives_the_same_colours() {
        let ten_bits = [[64, 512, 512], [600, 440, 580], [720, 512, 512]];
        let expected = converted(&ten_bits, SampleStorage::TenBitsLow, HLG);
        assert_eq!(
            converted(&ten_bits, SampleStorage::TenBitsHigh, HLG),
            expected
        );
        let eight_bits = ten_bits.map(|sample| sample.map(|value| value / 4));
        assert_eq!(
            converted(&eight_bits, SampleStorage::EightBits, HLG),
            expected
        );
    }

    #[test]
    fn greys_stay_neutral_and_in_order_from_black_to_white() {
        for colors in [HLG, PQ, WIDE_GAMUT_SDR] {
            let greys: Vec<[u16; 3]> = (64..=940).map(|y| [y, 512, 512]).collect();
            let converted = converted(&greys, SampleStorage::TenBitsLow, colors);
            assert_eq!(converted[0], [16, 128, 128], "{colors:?} black");
            assert_eq!(
                converted[converted.len() - 1],
                [235, 128, 128],
                "{colors:?} white"
            );
            for pair in converted.windows(2) {
                assert!(pair[1][0] >= pair[0][0], "{colors:?}: {pair:?}");
                assert_eq!(pair[0][1..], [128, 128], "{colors:?}");
            }
        }
    }

    #[test]
    fn hdr_reference_white_stays_bright_without_reaching_white() {
        // 75 % HLG and 58 % PQ, the white of a page: below the highlights.
        for (colors, signal) in [(HLG, 0.75), (PQ, 0.58)] {
            let y = (64.0 + 876.0 * signal) as u16;
            let [luma, ..] = converted(&[[y, 512, 512]], SampleStorage::TenBitsLow, colors)[0];
            assert!((205..=212).contains(&luma), "{colors:?}: {luma}");
        }
    }

    /// The HDR signal showing the light of an SDR R'G'B' colour.
    fn signal_showing_sdr(sdr_color: [f64; 3], colors: SourceColors) -> [f64; 3] {
        let light = sdr_color.map(|value| value.powf(SDR_GAMMA));
        // BT.709 to BT.2020: the inverse of the conversion's matrix.
        let to_bt2020 = inverse(exact_matrix_to_bt709(SourcePrimaries::Bt2020));
        signal_showing(to_bt2020.map(|row| weighted_sum(row, light)), colors)
    }

    /// Every colour whose red, green and blue are among `levels`.
    fn colors_of_levels(levels: &[f64]) -> Vec<[f64; 3]> {
        let mut sdr_colors = Vec::new();
        for &red in levels {
            for &green in levels {
                sdr_colors.extend(levels.iter().map(|&blue| [red, green, blue]));
            }
        }
        sdr_colors
    }

    fn inverse(matrix: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
        let cofactor = |row: usize, column: usize| {
            let at = |r: usize, c: usize| matrix[(row + r) % 3][(column + c) % 3];
            at(1, 1) * at(2, 2) - at(1, 2) * at(2, 1)
        };
        let determinant: f64 = (0..3)
            .map(|column| matrix[0][column] * cofactor(0, column))
            .sum();
        std::array::from_fn(|row| std::array::from_fn(|column| cofactor(column, row) / determinant))
    }

    #[test]
    fn sdr_colours_inside_an_hdr_signal_come_back() {
        let bt709 = SourceColors {
            matrix: SourceMatrix::Bt709,
            ..HLG
        };
        // Below the knee: 0.5 of light is a signal of 0.73.
        for (colors, tolerance) in [(HLG, 2.0), (PQ, 3.0), (WIDE_GAMUT_SDR, 2.0)] {
            for sdr_color in colors_of_levels(&[0.0, 0.15, 0.35, 0.55, 0.72]) {
                let shown = sdr_color_of(signal_showing_sdr(sdr_color, colors), colors);
                for (value, expected) in shown.iter().zip(sdr_color) {
                    assert!(
                        (value - expected).abs() < 0.002,
                        "{colors:?} {sdr_color:?}: {shown:?}"
                    );
                }
            }

            // Stored with 10 bits. A colour with no red, green or blue at all loses
            // up to 8 codes to that rounding alone, whoever converts it: `the_fast_conversion_agrees_with_the_exact_one` covers them.
            let sdr_colors = colors_of_levels(&[0.15, 0.35, 0.55, 0.72]);
            let samples: Vec<[u16; 3]> = sdr_colors
                .iter()
                .map(|&color| {
                    limited_samples_of(signal_showing_sdr(color, colors), 10, colors)
                        .map(|value| value.round() as u16)
                })
                .collect();
            let converted = converted(&samples, SampleStorage::TenBitsLow, colors);
            for (sdr_color, converted) in sdr_colors.iter().zip(&converted) {
                let expected = limited_samples_of(*sdr_color, 8, bt709);
                for (value, expected) in converted.iter().zip(expected) {
                    assert!(
                        (f64::from(*value) - expected).abs() <= tolerance,
                        "{colors:?} {sdr_color:?}: {converted:?} instead of {expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn odd_sizes_and_padded_rows_are_converted_whole() {
        let (width, height) = (67, 5);
        let (chroma_width, chroma_height) = (34, 3);
        let (row_step, chroma_row_step) = (160, 96);
        let plane = |value: u16, row_step: usize, rows: usize| -> Vec<u8> {
            value.to_le_bytes().repeat(row_step / 2 * rows)
        };
        let luma = plane(600, row_step, height);
        let chroma = plane(512, chroma_row_step, chroma_height);
        let buffer = |bytes, row_step| PlaneSource::Buffer {
            bytes,
            row_step,
            pixel_step: 2,
            storage: SampleStorage::TenBitsLow,
        };
        let picture = SdrConverter::default()
            .convert(&StoredPicture {
                width,
                height,
                planes: [
                    buffer(&luma, row_step),
                    buffer(&chroma, chroma_row_step),
                    buffer(&chroma, chroma_row_step),
                ],
                bit_depth: 10,
                colors: HLG,
            })
            .unwrap();
        let [grey, ..] = converted(&[[600, 512, 512]], SampleStorage::TenBitsLow, HLG)[0];
        assert_eq!((picture.width(), picture.height()), (67, 5));
        assert!(picture.y_plane().iter().all(|&value| value == grey));
        assert_eq!(picture.u_plane().len(), chroma_width * chroma_height);
        assert!(picture.u_plane().iter().all(|&value| value == 128));
        assert!(picture.v_plane().iter().all(|&value| value == 128));
    }

    #[test]
    fn a_converter_follows_the_colours_of_each_picture() {
        let sample = [[600, 512, 512]];
        let blocks = Blocks::new(&sample, SampleStorage::TenBitsLow);
        let mut converter = SdrConverter::default();
        for colors in [HLG, PQ, HLG] {
            let picture = converter.convert(&blocks.as_stored(colors)).unwrap();
            assert_eq!(
                picture.y_plane()[0],
                converted(&sample, SampleStorage::TenBitsLow, colors)[0][0]
            );
        }
    }

    /// Measures the conversion: `cargo test --release -p kadr-media --lib
    /// conversion_speed -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, to run in release"]
    fn conversion_speed() {
        const PICTURE_COUNT: u32 = 60;
        for (width, height) in [(1920_usize, 1080_usize), (3840, 2160)] {
            // Changing values, so that no branch or cache line is always the same.
            let plane = |length: usize, low: usize, span: usize| -> Vec<u8> {
                (0..length)
                    .flat_map(|index| ((low + index * 7919 % span) as u16).to_le_bytes())
                    .collect()
            };
            let chroma_length = width / 2 * (height / 2);
            let planes = [
                plane(width * height, 64, 876),
                plane(chroma_length, 400, 224),
                plane(chroma_length, 400, 224),
            ];
            let row_steps = [width * 2, width, width];
            for colors in [HLG, PQ, WIDE_GAMUT_SDR] {
                let stored = StoredPicture {
                    width,
                    height,
                    planes: std::array::from_fn(|index| PlaneSource::Buffer {
                        bytes: &planes[index],
                        row_step: row_steps[index],
                        pixel_step: 2,
                        storage: SampleStorage::TenBitsLow,
                    }),
                    bit_depth: 10,
                    colors,
                };
                let mut converter = SdrConverter::default();
                // The best of many: other programs only ever make it slower.
                let mut measure = || {
                    (0..PICTURE_COUNT)
                        .map(|_| {
                            let start = Instant::now();
                            let picture = converter.convert(&stored).unwrap();
                            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                            assert!(picture.y_plane()[0] >= 16);
                            elapsed
                        })
                        .fold(f64::MAX, f64::min)
                };
                let every_core = measure();
                let one_thread = rayon::ThreadPoolBuilder::new()
                    .num_threads(1)
                    .build()
                    .unwrap()
                    .install(&mut measure);
                println!(
                    "{width}x{height} {:?}: {every_core:.1} ms on {} threads, {one_thread:.1} ms on one",
                    colors.transfer,
                    rayon::current_num_threads()
                );
            }
        }
    }
}
