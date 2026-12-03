//! The recognition models Kadr offers.
//!
//! They are whisper.cpp's own `ggml` files, published by its author on Hugging
//! Face (`ggerganov/whisper.cpp`, MIT licence, like OpenAI's Whisper weights).
//! Only multilingual models are offered, quantised so they are smaller and faster
//! for nearly the same words. Each one's length and SHA-256 come from the
//! repository's file list: a download that differs is refused.

/// Where the model files are downloaded from (the file name is appended).
pub const MODEL_DOWNLOAD_BASE_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// Who publishes the models, said to the user before a download.
pub const MODEL_SOURCE_DESCRIPTION: &str = "huggingface.co (ggerganov/whisper.cpp)";

/// A recognition model, named by what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpeechModel {
    /// Whisper "base", quantised: quick drafts, slow computers.
    Fast,
    /// Whisper "small", quantised: good French and English. The default.
    Balanced,
    /// Whisper "large-v3-turbo", quantised: the best words, about three times
    /// slower than [`SpeechModel::Balanced`].
    Accurate,
}

/// What a model file must be.
struct ModelFile {
    file_name: &'static str,
    size_in_bytes: u64,
    sha256: &'static str,
}

impl SpeechModel {
    /// Every model, quickest first.
    pub const ALL: [Self; 3] = [Self::Fast, Self::Balanced, Self::Accurate];

    /// The model used when none is named.
    pub const DEFAULT: Self = Self::Balanced;

    /// Its name in tools and settings: `"fast"`, `"balanced"` or `"accurate"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Accurate => "accurate",
        }
    }

    /// The model called `name` (see [`Self::name`]), if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|model| model.name().eq_ignore_ascii_case(name.trim()))
    }

    fn file(self) -> ModelFile {
        match self {
            Self::Fast => ModelFile {
                file_name: "ggml-base-q5_1.bin",
                size_in_bytes: 59_707_625,
                sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
            },
            Self::Balanced => ModelFile {
                file_name: "ggml-small-q5_1.bin",
                size_in_bytes: 190_085_487,
                sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
            },
            Self::Accurate => ModelFile {
                file_name: "ggml-large-v3-turbo-q5_0.bin",
                size_in_bytes: 574_041_195,
                sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
            },
        }
    }

    /// The file's name, in the model folder and in the download address.
    pub fn file_name(self) -> &'static str {
        self.file().file_name
    }

    /// The file's exact length.
    pub fn size_in_bytes(self) -> u64 {
        self.file().size_in_bytes
    }

    /// The file's SHA-256, in lowercase hexadecimal.
    pub fn sha256(self) -> &'static str {
        self.file().sha256
    }

    /// Where the file is downloaded from.
    pub fn download_url(self) -> String {
        format!("{MODEL_DOWNLOAD_BASE_URL}/{}", self.file_name())
    }

    /// The size in megabytes (10⁶ bytes), rounded, as told to users.
    pub fn size_in_megabytes(self) -> u64 {
        (self.size_in_bytes() + 500_000) / 1_000_000
    }
}

impl std::fmt::Display for SpeechModel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_back_and_files_differ() {
        for model in SpeechModel::ALL {
            assert_eq!(SpeechModel::from_name(model.name()), Some(model));
            assert_eq!(
                SpeechModel::from_name(&model.name().to_uppercase()),
                Some(model)
            );
            assert_eq!(model.sha256().len(), 64);
            assert!(model.sha256().chars().all(|c| c.is_ascii_hexdigit()));
            assert!(model.download_url().starts_with("https://huggingface.co/"));
            assert!(model.download_url().ends_with(model.file_name()));
        }
        assert_eq!(SpeechModel::from_name("huge"), None);
        assert_ne!(
            SpeechModel::Fast.file_name(),
            SpeechModel::Balanced.file_name()
        );
        assert_eq!(SpeechModel::Balanced.size_in_megabytes(), 190);
    }

    #[test]
    fn models_are_listed_quickest_and_smallest_first() {
        let sizes: Vec<u64> = SpeechModel::ALL
            .iter()
            .map(|model| model.size_in_bytes())
            .collect();
        assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(SpeechModel::DEFAULT, SpeechModel::Balanced);
    }
}
