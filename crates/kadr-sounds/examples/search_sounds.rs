//! Asks the real sites for sounds and prints what they answer: to see, without
//! an app, whether they still answer as Kadr expects. No sound is downloaded.
//!
//! ```text
//! cargo run -p kadr-sounds --example search_sounds -- <cache folder> music piano triste
//! cargo run -p kadr-sounds --example search_sounds -- <cache folder> effects rires
//! ```

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use kadr_sounds::{SoundKind, SoundLibrary, SoundQuery, SoundSearchEvent, SoundSearchPage};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [cache_folder, kind, words @ ..] = arguments.as_slice() else {
        eprintln!("usage: search_sounds <cache folder> music|effects <words>");
        return ExitCode::FAILURE;
    };
    let kind = match kind.as_str() {
        "effects" => SoundKind::Effects,
        _ => SoundKind::Music,
    };
    let Some(query) = SoundQuery::read(&words.join(" ")) else {
        eprintln!("nothing to look for");
        return ExitCode::FAILURE;
    };
    let started = Instant::now();
    let page = SoundSearchPage {
        kind,
        page: 1,
        shows_restricted: false,
    };
    SoundLibrary::new(Path::new(cache_folder)).search(&query, page, &|| true, &mut |event| {
        print!("{:5.2} s  ", started.elapsed().as_secs_f64());
        print_event(&event);
    });
    ExitCode::SUCCESS
}

fn print_event(event: &SoundSearchEvent) {
    let SoundSearchEvent::Results { sounds } = event else {
        println!("{event:?}");
        return;
    };
    println!("{} sounds", sounds.len());
    for sound in sounds {
        println!(
            "         {} | {} | {} s | {} | {}",
            sound.title,
            sound.author,
            sound.duration_in_seconds.unwrap_or_default().round(),
            sound.licence_name,
            sound.tags.join(", "),
        );
    }
}
