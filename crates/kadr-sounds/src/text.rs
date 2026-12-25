//! Words and addresses as the search compares and writes them.

/// Words written in two pieces as often as in one: the same word for a search.
const JOINED_WORDS: [(&str, &str, &str); 9] = [
    ("lo", "fi", "lofi"),
    ("hip", "hop", "hiphop"),
    ("trip", "hop", "triphop"),
    ("chill", "hop", "chillhop"),
    ("chill", "out", "chillout"),
    ("synth", "wave", "synthwave"),
    ("8", "bit", "8bit"),
    ("foot", "steps", "footsteps"),
    ("heart", "beat", "heartbeat"),
];

/// Words whose last "s" is not a plural.
const WORDS_KEEPING_THEIR_S: [&str; 2] = ["blues", "christmas"];

/// The words of `text`: lower case, without accents, cut at everything that is
/// neither a letter nor a figure, with the spellings of [`JOINED_WORDS`]
/// brought together ("Lo-Fi" and "lofi" are one word).
pub(crate) fn words_of(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in without_accents(text)
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let joined = words.last().and_then(|previous| {
            JOINED_WORDS
                .iter()
                .find(|(first, second, _)| previous == first && word == *second)
                .map(|(_, _, joined)| *joined)
        });
        match joined {
            Some(joined) => {
                words.pop();
                words.push(joined.to_string());
            }
            None => words.push(word.to_string()),
        }
    }
    words
}

/// The words of `text` as they are compared: [`words_of`], without the "s" of
/// plurals ("explosions" finds "Explosion").
pub(crate) fn compared_words_of(text: &str) -> Vec<String> {
    words_of(text)
        .into_iter()
        .map(|word| singular(&word).to_string())
        .collect()
}

/// `word` without a plural "s" ("explosions"), or "es" ("swishes").
pub(crate) fn singular(word: &str) -> &str {
    if ["shes", "ches", "sses", "xes"]
        .iter()
        .any(|ending| word.ends_with(ending))
    {
        return &word[..word.len() - 2];
    }
    let is_plural = word.len() > 3
        && word.ends_with('s')
        && !word.ends_with("ss")
        && !WORDS_KEEPING_THEIR_S.contains(&word);
    if is_plural {
        &word[..word.len() - 1]
    } else {
        word
    }
}

/// `text` in lower case, its letters without their accents.
fn without_accents(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for character in text.chars().flat_map(char::to_lowercase) {
        match character {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => plain.push('a'),
            'ç' => plain.push('c'),
            'è' | 'é' | 'ê' | 'ë' => plain.push('e'),
            'ì' | 'í' | 'î' | 'ï' => plain.push('i'),
            'ñ' => plain.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => plain.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => plain.push('u'),
            'ý' | 'ÿ' => plain.push('y'),
            'œ' => plain.push_str("oe"),
            'æ' => plain.push_str("ae"),
            'ß' => plain.push_str("ss"),
            // Accents written as characters of their own (macOS file names).
            '\u{0300}'..='\u{036F}' => {}
            other => plain.push(other),
        }
    }
    plain
}

/// `text` for an address: everything but letters, figures and `-_.~` as `%XX`.
pub(crate) fn percent_encoded(text: &str) -> String {
    const HEXADECIMAL: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEXADECIMAL[usize::from(byte >> 4)]));
            encoded.push(char::from(HEXADECIMAL[usize::from(byte & 15)]));
        }
    }
    encoded
}

/// A file's path inside an address: [`percent_encoded`], keeping the folders' `/`.
pub(crate) fn percent_encoded_path(path: &str) -> String {
    path.split('/')
        .map(percent_encoded)
        .collect::<Vec<_>>()
        .join("/")
}

/// One line people can read, from a text written by someone else: no control
/// character, single spaces, [`LONGEST_LINE_IN_CHARACTERS`] at most.
pub(crate) fn readable_line(text: &str) -> String {
    let line = text
        .split(|character: char| character.is_whitespace() || character.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if line.chars().count() <= LONGEST_LINE_IN_CHARACTERS {
        return line;
    }
    let cut: String = line.chars().take(LONGEST_LINE_IN_CHARACTERS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The longest title or author's name kept.
const LONGEST_LINE_IN_CHARACTERS: usize = 160;

/// The text of a small piece of HTML (an author's name on Wikimedia Commons):
/// without its tags, its usual entities read.
pub(crate) fn text_of_html(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut is_in_tag = false;
    for character in html.chars() {
        match character {
            '<' => is_in_tag = true,
            '>' if is_in_tag => {
                is_in_tag = false;
                text.push(' ');
            }
            _ if is_in_tag => {}
            other => text.push(other),
        }
    }
    let text = text
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&amp;", "&");
    readable_line(&text)
}

/// A length as the sites write it, "112.56", "01:26" or "1:02:03", in seconds.
pub(crate) fn seconds_of(length: &str) -> Option<f64> {
    let mut seconds = 0.0;
    for part in length.trim().split(':') {
        let part: f64 = part.parse().ok()?;
        if !(part.is_finite() && part >= 0.0) {
            return None;
        }
        seconds = seconds * 60.0 + part;
    }
    (seconds > 0.0).then_some(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_compared_without_accents_case_or_hyphens() {
        assert_eq!(words_of("Épique, l'Été"), ["epique", "l", "ete"]);
        assert_eq!(words_of("Lo-Fi  HIP hop"), ["lofi", "hiphop"]);
        assert_eq!(words_of("e\u{301}pique"), ["epique"]);
        assert_eq!(words_of("(title:*) \\ \"AND\""), ["title", "and"]);
        assert!(words_of(" -- ").is_empty());
        assert_eq!(
            compared_words_of("Explosions Swishes glasses bus Blues"),
            ["explosion", "swish", "glass", "bus", "blues"]
        );
    }

    #[test]
    fn addresses_keep_only_safe_characters() {
        assert_eq!(percent_encoded("Epic Unease.mp3"), "Epic%20Unease.mp3");
        assert_eq!(percent_encoded("a/b#c?é"), "a%2Fb%23c%3F%C3%A9");
        assert_eq!(percent_encoded_path("disc 1/a&b.mp3"), "disc%201/a%26b.mp3");
    }

    #[test]
    fn html_and_long_lines_are_made_readable() {
        assert_eq!(
            text_of_html("<a href=\"//x\" title=\"a\">Jo&amp;Jo</a><br>\n (talk)"),
            "Jo&Jo (talk)"
        );
        assert_eq!(readable_line(" a\r\n\tb\u{0} c "), "a b c");
        let long = readable_line(&"mot ".repeat(200));
        assert!(long.chars().count() <= LONGEST_LINE_IN_CHARACTERS && long.ends_with('…'));
    }

    #[test]
    fn lengths_are_read_in_every_form() {
        assert_eq!(seconds_of("112.56"), Some(112.56));
        assert_eq!(seconds_of("00:26"), Some(26.0));
        assert_eq!(seconds_of("1:02:03"), Some(3723.0));
        assert_eq!(seconds_of("0"), None);
        assert_eq!(seconds_of("long"), None);
        assert_eq!(seconds_of("-3"), None);
        assert_eq!(seconds_of("NaN"), None);
    }
}
