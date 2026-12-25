//! How long an edit takes in the back end, on projects of 30 to 5,000 clips.
//!
//! ```text
//! cargo run --release -p kadr-app-backend --example edit_speed -- [folder] [--write-views]
//! ```
//!
//! For each generated project it times, one after the other, what an edit's
//! answer waits for: the edit itself, the view, and the view written as JSON
//! for the front end; then how long after the edit was asked the project is on
//! the disk (decision record 0076). With `--write-views`, the views before and
//! after an edit are written in `folder` (`view_500_before.json`…), for the
//! front end's own measurements.

#[path = "../src/generated_projects.rs"]
mod generated_projects;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use generated_projects::{ProjectShape, generated_project};
use kadr_app_backend::editing::{EditRequest, apply_edit_request};
use kadr_app_backend::open_project::OpenProject;

/// Edits timed on each project.
const EDIT_COUNT: usize = 21;

/// The projects timed: their name and what they hold.
const PROJECTS: [(&str, ProjectShape); 5] = [
    ("30", shape(30, 0, 0)),
    ("500", shape(500, 0, 0)),
    ("5000", shape(5_000, 0, 0)),
    ("2000_cues", shape(30, 2_000, 0)),
    ("30_minutes_of_blur", shape(30, 0, 30)),
];

const fn shape(clip_count: usize, cue_count: usize, blurred_minutes: usize) -> ProjectShape {
    ProjectShape {
        clip_count,
        cue_count,
        blurred_minutes,
        seed: 7,
    }
}

/// The middle one of `durations`.
fn median(durations: &mut [Duration]) -> f64 {
    durations.sort();
    durations[durations.len() / 2].as_secs_f64() * 1_000.0
}

/// Moves a value of a clip in the middle of the main track, as a slider does.
fn volume_edit(open_project: &OpenProject, step: usize) -> Result<EditRequest, Box<dyn Error>> {
    let project = open_project.snapshot();
    let clips = project.timeline().tracks()[0].clips();
    let clip = &clips[clips.len() / 2];
    Ok(serde_json::from_value(serde_json::json!({
        "type": "setClipValue",
        "clipId": clip.id,
        "value": "volume",
        "amount": 0.2 + step as f32 * 0.01,
        "timeTicks": null,
    }))?)
}

fn write_view(open_project: &OpenProject, folder: &Path, name: &str) -> Result<(), Box<dyn Error>> {
    let mut view = open_project.view();
    // The same whatever the run: files of two programs can be compared.
    view.opening_identity = 1;
    view.file_path = "Z:/generated.kadr".to_string();
    std::fs::write(folder.join(name), serde_json::to_string(&view)?)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let writes_views = arguments.iter().any(|argument| argument == "--write-views");
    let folder = arguments
        .iter()
        .find(|argument| !argument.starts_with("--"))
        .map_or_else(
            || std::env::temp_dir().join("kadr-edit-speed"),
            PathBuf::from,
        );
    std::fs::create_dir_all(&folder)?;
    println!("project; edit ms; view ms; JSON ms; answer ms; saved ms; view KB; file KB");
    for (name, shape) in &PROJECTS {
        let file_path = folder.join(format!("generated {name}.kadr"));
        if file_path.exists() {
            std::fs::remove_file(&file_path)?;
        }
        let mut open_project =
            OpenProject::create_with_project(file_path.clone(), generated_project(shape), false)?;
        if writes_views {
            write_view(&open_project, &folder, &format!("view_{name}_before.json"))?;
        }
        let (mut edits, mut views, mut texts, mut answers, mut saves) =
            (vec![], vec![], vec![], vec![], vec![]);
        let mut view_size = 0;
        for step in 0..EDIT_COUNT {
            let request = volume_edit(&open_project, step)?;
            let start = Instant::now();
            open_project.edit(|session, adopts| apply_edit_request(session, adopts, &request))?;
            let edited = start.elapsed();
            let view = open_project.view();
            let viewed = start.elapsed();
            view_size = serde_json::to_string(&view)?.len();
            let answered = start.elapsed();
            open_project.saving().finish()?;
            saves.push(start.elapsed());
            edits.push(edited);
            views.push(viewed - edited);
            texts.push(answered - viewed);
            answers.push(answered);
        }
        if writes_views {
            write_view(&open_project, &folder, &format!("view_{name}_after.json"))?;
        }
        drop(open_project);
        println!(
            "{name}; {:.2}; {:.2}; {:.2}; {:.2}; {:.2}; {}; {}",
            median(&mut edits),
            median(&mut views),
            median(&mut texts),
            median(&mut answers),
            median(&mut saves),
            view_size / 1024,
            std::fs::metadata(&file_path)?.len() / 1024,
        );
        std::fs::remove_file(&file_path)?;
    }
    Ok(())
}
