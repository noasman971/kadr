//! The project open in the window: its edit history, its file, and automatic saving.
//!
//! Every change goes through [`OpenProject::edit`], which applies it as one undo
//! step, bumps the revision, refreshes the snapshot the preview threads read and
//! has the file written. Nothing else changes the project.
//!
//! The file is written just after the change, on a thread of its own
//! ([`ProjectWriter`], decision record 0076). Saving, renaming, "save as" and
//! dropping the project (closing it, or opening another) wait until the newest
//! state is on the disk; so must whatever ends the program
//! ([`OpenProject::saving`]). Whoever can tell the user asks first whether the
//! project left could be saved ([`OpenProject::save_before_leaving`]).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::project::{Project, ProjectSettings};
use kadr_engine::project_files::{PictureDescriber, open_project_file};
#[cfg(feature = "claude")]
use kadr_tools::{CLAUDE_UNDO_LABEL_PREFIX, EditableProject, ToolError, ToolSteps, run_tool_steps};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::ADD_FIRST_VIDEO_UNDO_LABEL;
use crate::known_files::{KnownFiles, MissingFileMarks};
use crate::project_view::{ProjectView, ViewContext, build_project_view, files_shown_in};
use crate::project_writer::{
    ProjectSaving, ProjectWriter, finish_writing_file, write_project_file,
};

/// Extension of Kadr project files.
pub const PROJECT_FILE_EXTENSION: &str = "kadr";

/// Numbers the projects opened since the app started (see [`OpenProject::identity`]).
static LAST_OPENING_NUMBER: AtomicU64 = AtomicU64::new(0);

/// The project being edited.
pub struct OpenProject {
    session: EditSession,
    /// Which opening this is, unchanged by renaming or "save as".
    identity: u64,
    file_path: PathBuf,
    /// Writes the project to `file_path` after every change.
    writer: ProjectWriter,
    revision: u64,
    /// The format follows the first video placed on the timeline ("Automatic").
    adopts_first_video_format: bool,
    /// The current project, shared with the preview and sound threads.
    snapshot: Arc<Project>,
    /// The clips Claude's last change touched, for the front end to outline.
    clips_changed_by_claude: Vec<ClipId>,
    /// Which of its files are on the disk.
    files: KnownFiles,
}

impl OpenProject {
    /// Creates a new, empty project and saves it to `file_path` (which must not exist).
    ///
    /// # Errors
    ///
    /// Fails when a file already exists there or the file cannot be written.
    pub fn create(
        file_path: PathBuf,
        settings: ProjectSettings,
        adopts_first_video_format: bool,
    ) -> CommandResult<Self> {
        Self::create_with_project(file_path, Project::new(settings), adopts_first_video_format)
    }

    /// Saves `project` as a new project file at `file_path` (which must not
    /// exist) and opens it with an empty history: the mobile app makes a new
    /// project's first clip this way, so undo cannot take it away (decision
    /// record 0047).
    ///
    /// # Errors
    ///
    /// Fails when a file already exists there or the file cannot be written.
    pub fn create_with_project(
        file_path: PathBuf,
        project: Project,
        adopts_first_video_format: bool,
    ) -> CommandResult<Self> {
        if file_path.exists() {
            return Err(CommandError::new(
                ErrorCode::ProjectNameTaken,
                format!("\"{}\" already exists", file_path.display()),
            )
            .about_file(&file_path));
        }
        if let Some(folder) = file_path.parent() {
            fs::create_dir_all(folder).map_err(|error| {
                CommandError::new(ErrorCode::ProjectFileNotSaved, error).about_file(&file_path)
            })?;
        }
        write_project_file(&project, &file_path).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileNotSaved, error).about_file(&file_path)
        })?;
        Self::with_project(project, file_path, adopts_first_video_format)
    }

    /// Opens the project saved in `file_path`. `describe_pictures` describes its
    /// media files, to correct a project saved before pictures were turned upright.
    /// A file this program is still writing (the project open now, opened again)
    /// is read once it is written.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read or is not a valid project.
    pub fn open(
        file_path: PathBuf,
        describe_pictures: &PictureDescriber<'_>,
    ) -> CommandResult<Self> {
        finish_writing_file(&file_path);
        let project = open_project_file(&file_path, describe_pictures).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileUnreadable, error).about_file(&file_path)
        })?;
        Self::with_project(project, file_path, false)
    }

    fn with_project(
        project: Project,
        file_path: PathBuf,
        adopts_first_video_format: bool,
    ) -> CommandResult<Self> {
        let snapshot = Arc::new(project.clone());
        let session = EditSession::new(project).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileUnreadable, error).about_file(&file_path)
        })?;
        let files = KnownFiles::default();
        files.look_for_all(files_shown_in(&snapshot));
        Ok(Self {
            files,
            session,
            identity: LAST_OPENING_NUMBER.fetch_add(1, Ordering::Relaxed) + 1,
            writer: ProjectWriter::new(file_path.clone()),
            file_path,
            revision: 1,
            adopts_first_video_format,
            snapshot,
            clips_changed_by_claude: Vec::new(),
        })
    }

    /// The project as it is now.
    pub fn project(&self) -> &Project {
        self.session.project()
    }

    /// A cheap, shareable copy of the project as it is now.
    pub fn snapshot(&self) -> Arc<Project> {
        Arc::clone(&self.snapshot)
    }

    /// The `.kadr` file.
    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// A number naming this opening of the project: background work started on
    /// it (a tracking analysis) checks it is still the open project before
    /// changing it. Renaming or "save as" keeps it; closing and reopening does not.
    pub fn identity(&self) -> u64 {
        self.identity
    }

    /// The change counter.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Checks that a request made on the view of opening `shown_opening` (its
    /// `opening_identity`) applies to this opening. A gesture made on one
    /// project's view and answered after Claude opened another must not change
    /// that other project: its clip ids belong to the first. `None` checks
    /// nothing.
    ///
    /// # Errors
    ///
    /// When `shown_opening` names another opening.
    pub fn check_shown_opening(&self, shown_opening: Option<u64>) -> CommandResult<()> {
        match shown_opening {
            Some(shown_opening) if shown_opening != self.identity => Err(CommandError::new(
                ErrorCode::ProjectChanged,
                "the change was made on another project than the one now open",
            )),
            _ => Ok(()),
        }
    }

    /// The project as it is now, and this opening, for background work asked
    /// on the view of opening `shown_opening` (a Stabilise click, "Blur and
    /// follow"): the work checks the opening again when it lands. Like an edit,
    /// it is refused when another project is open now. Its request may have
    /// waited for the project while Claude opened another one, whose clip of
    /// the same id is another clip.
    ///
    /// # Errors
    ///
    /// When `shown_opening` names another opening ([`Self::check_shown_opening`]).
    pub fn snapshot_of_shown_opening(
        &self,
        shown_opening: Option<u64>,
    ) -> CommandResult<(Arc<Project>, u64)> {
        self.check_shown_opening(shown_opening)?;
        Ok((self.snapshot(), self.identity))
    }

    /// Checks that the last step is still the one on top at `shown_revision`
    /// (the revision of the view announcing it: Claude's notice offers to undo
    /// Claude's step, not a step made after it). `None` checks nothing.
    ///
    /// # Errors
    ///
    /// When the project changed since `shown_revision`.
    pub fn check_last_step_shown_at(&self, shown_revision: Option<u64>) -> CommandResult<()> {
        match shown_revision {
            Some(shown_revision) if shown_revision != self.revision => Err(CommandError::new(
                ErrorCode::UndoStepNotLast,
                format!(
                    "the project changed after the step to undo (revision {shown_revision}, now \
                     {})",
                    self.revision
                ),
            )),
            _ => Ok(()),
        }
    }

    /// The view the front end draws. The files it says are missing are looked for
    /// again from time to time, without waiting for the disk: a view that turns
    /// out to be wrong about one is said to be ([`Self::missing_file_marks`]).
    pub fn view(&self) -> ProjectView {
        self.files.show(files_shown_in(self.session.project()));
        let save_failure = self.writer.saving().failure();
        build_project_view(
            self.session.project(),
            &ViewContext {
                opening_identity: self.identity,
                revision: self.revision,
                file_path: &self.file_path,
                save_failure: save_failure.as_deref(),
                adopts_first_video_format: self.adopts_first_video_format,
                undo_label: self.session.next_undo_label(),
                redo_label: self.session.next_redo_label(),
                files: &self.files,
            },
        )
    }

    /// Tells whether the last view is still right about the files it said were
    /// missing or not, without holding the project.
    pub fn missing_file_marks(&self) -> MissingFileMarks {
        self.files.missing_marks()
    }

    /// Applies a change: `change` receives the session and the "Automatic format"
    /// flag. On success the revision goes up and the project starts being saved,
    /// without waiting for the disk; on failure nothing changed.
    ///
    /// # Errors
    ///
    /// The engine's refusal.
    pub fn edit<Output>(
        &mut self,
        change: impl FnOnce(&mut EditSession, &mut bool) -> Result<Output, EditError>,
    ) -> CommandResult<Output> {
        let output = change(&mut self.session, &mut self.adopts_first_video_format)?;
        self.after_change();
        Ok(output)
    }

    /// Undoes the last step and returns its label. Undoing the step that placed
    /// the first video makes the format automatic again.
    ///
    /// # Errors
    ///
    /// When there is nothing to undo.
    pub fn undo(&mut self) -> CommandResult<String> {
        let label = self.session.undo()?;
        if label == ADD_FIRST_VIDEO_UNDO_LABEL {
            self.adopts_first_video_format = true;
        }
        self.after_change();
        Ok(label)
    }

    /// Redoes the last undone step and returns its label. Redoing the step that
    /// placed the first video fixes the format again.
    ///
    /// # Errors
    ///
    /// When there is nothing to redo.
    pub fn redo(&mut self) -> CommandResult<String> {
        let label = self.session.redo()?;
        if label == ADD_FIRST_VIDEO_UNDO_LABEL {
            self.adopts_first_video_format = false;
        }
        self.after_change();
        Ok(label)
    }

    /// Gives the project a new name: its file is renamed in the same folder.
    ///
    /// # Errors
    ///
    /// When the name is empty or taken, or the file cannot be renamed.
    pub fn rename(&mut self, new_name: &str) -> CommandResult<()> {
        let new_name = new_name.trim();
        let is_valid = !new_name.is_empty()
            && !new_name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']);
        if !is_valid {
            return Err(CommandError::new(
                ErrorCode::ProjectFileNotSaved,
                format!("\"{new_name}\" cannot be used as a file name"),
            ));
        }
        let new_path = self
            .file_path
            .with_file_name(format!("{new_name}.{PROJECT_FILE_EXTENSION}"));
        if new_path == self.file_path {
            return Ok(());
        }
        if new_path.exists() {
            return Err(CommandError::new(
                ErrorCode::ProjectNameTaken,
                format!("\"{}\" already exists", new_path.display()),
            )
            .about_file(&new_path));
        }
        // The file that gets the new name holds the newest state, and nothing
        // writes the old one again.
        let _ = self.writer.saving().finish();
        fs::rename(&self.file_path, &new_path).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileNotSaved, error).about_file(&new_path)
        })?;
        self.writer.follow_file(new_path.clone());
        self.file_path = new_path;
        self.revision += 1;
        Ok(())
    }

    /// Saves the project to `new_path`, which becomes its file from now on. The
    /// file it leaves keeps the last state before that.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn save_as(&mut self, new_path: PathBuf) -> CommandResult<()> {
        // A file that cannot be written is often why another one is chosen: it is
        // not tried again, which a disk that does not answer makes slow.
        let _ = self.writer.saving().outcome();
        write_project_file(self.session.project(), &new_path).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileNotSaved, error).about_file(&new_path)
        })?;
        self.writer.follow_file(new_path.clone());
        self.writer.forget_failure();
        self.file_path = new_path;
        self.revision += 1;
        Ok(())
    }

    /// Writes the project to its file now, even if nothing changed since the
    /// last time (the file may have been deleted), and waits until it is done.
    ///
    /// # Errors
    ///
    /// Why the file could not be written, which the next views say too.
    pub fn save(&mut self) -> Result<(), String> {
        self.writer.write_soon(self.snapshot());
        self.writer.saving().outcome().map_or(Ok(()), Err)
    }

    /// Saves the project, which is about to be left, and refuses when changes the
    /// user made would be lost: their edits were answered before they were on the
    /// disk. A project whose every change is there can be left, even if its disk
    /// is gone since. Once this agrees, dropping the project writes nothing more.
    ///
    /// # Errors
    ///
    /// Why the last changes could not be saved. The project can go on being
    /// edited, or be left as the disk has it ([`Self::give_up_saving`]).
    pub fn save_before_leaving(&mut self) -> Result<(), String> {
        let has_changes_to_save = self.writer.saving().has_unsaved_changes();
        match self.save() {
            Err(reason) if has_changes_to_save => Err(reason),
            _ => {
                self.writer.forget_failure();
                Ok(())
            }
        }
    }

    /// Leaves the file as it is, when the last changes could not be saved and the
    /// user chose to lose them: dropping the project does not try again.
    pub fn give_up_saving(&mut self) {
        let _ = self.writer.saving().outcome();
        self.writer.forget_failure();
    }

    /// The saving of the project, to wait for once the project is let go:
    /// whoever waits while holding it holds back the user's next change.
    pub fn saving(&self) -> ProjectSaving {
        self.writer.saving().clone()
    }

    /// The clips Claude's last change added or changed (once: the list empties).
    pub fn take_clips_changed_by_claude(&mut self) -> Vec<ClipId> {
        std::mem::take(&mut self.clips_changed_by_claude)
    }

    fn after_change(&mut self) {
        self.revision += 1;
        self.snapshot = Arc::new(self.session.project().clone());
        self.writer.write_soon(Arc::clone(&self.snapshot));
    }
}

#[cfg(feature = "claude")]
/// The tools Claude calls through the app work on the open project
/// (decision record 0030). Its steps share the window's undo history, labelled
/// `"Claude: …"`; Claude may only undo and redo its own steps.
impl EditableProject for OpenProject {
    fn project(&self) -> &Project {
        self.session.project()
    }

    fn file_path(&self) -> &Path {
        &self.file_path
    }

    fn opening_identity(&self) -> u64 {
        self.identity
    }

    fn undo_history_labels(&self) -> Vec<String> {
        self.session
            .undo_history_labels()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    fn next_undo_label(&self) -> Option<String> {
        self.session.next_undo_label().map(str::to_string)
    }

    fn next_redo_label(&self) -> Option<String> {
        self.session.next_redo_label().map(str::to_string)
    }

    fn change_in_one_step(
        &mut self,
        label: &str,
        steps: &mut ToolSteps<'_>,
    ) -> Result<(), ToolError> {
        let before = Arc::clone(&self.snapshot);
        run_tool_steps(&mut self.session, label, steps)?;
        if self.session.project() != before.as_ref() {
            self.clips_changed_by_claude = changed_clip_ids(&before, self.session.project());
            self.after_change();
        }
        Ok(())
    }

    fn undo(&mut self) -> Result<String, ToolError> {
        require_claude_step(self.session.next_undo_label(), "undo", "Ctrl+Z")?;
        OpenProject::undo(self).map_err(|error| ToolError::new(error.details))
    }

    fn redo(&mut self) -> Result<String, ToolError> {
        require_claude_step(self.session.next_redo_label(), "redo", "Ctrl+Y")?;
        OpenProject::redo(self).map_err(|error| ToolError::new(error.details))
    }

    fn save(&mut self) -> Result<(), ToolError> {
        OpenProject::save(self)
            .map_err(|failure| ToolError::new(format!("the project could not be saved: {failure}")))
    }

    fn save_as(&mut self, file_path: PathBuf) -> Result<(), ToolError> {
        OpenProject::save_as(self, file_path).map_err(|error| ToolError::new(error.details))
    }
}

/// Refuses to undo or redo a step the user made in the app.
#[cfg(feature = "claude")]
fn require_claude_step(
    next_label: Option<&str>,
    action: &str,
    shortcut: &str,
) -> Result<(), ToolError> {
    match next_label {
        None => Err(ToolError::new(format!("there is nothing to {action}"))),
        Some(label) if label.starts_with(CLAUDE_UNDO_LABEL_PREFIX) => Ok(()),
        Some(label) => Err(ToolError::new(format!(
            "the next step to {action} in the Kadr app was made by the user, not by you \
             (\"{label}\"): you may only {action} your own changes. Ask the user to press \
             {shortcut} in the app if they want it"
        ))),
    }
}

/// The clips of `after` that are new or different from `before`.
#[cfg(feature = "claude")]
fn changed_clip_ids(before: &Project, after: &Project) -> Vec<ClipId> {
    after
        .timeline()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .filter(|clip| {
            before
                .timeline()
                .find_clip(clip.id)
                .is_none_or(|(_, previous)| previous != *clip)
        })
        .map(|clip| clip.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::{
        EditRequest, MediaPlacement, apply_edit_request, import_and_place_media,
        import_and_place_media_files, import_media_files,
    };
    use kadr_core::commands::{
        AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
    };
    use kadr_core::effect::{ColorLut, EffectKind};
    use kadr_core::ids::ClipId;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::time::Timestamp;
    use kadr_core::time::{FrameRate, TimeSpan};
    use kadr_core::timeline::TrackKind;
    use kadr_engine::project_files::load_project_file;

    #[test]
    fn every_change_is_saved_and_bumps_the_revision() {
        let directory = tempfile::tempdir().unwrap();
        let file_path = directory.path().join("Holiday.kadr");
        let mut open_project =
            OpenProject::create(file_path.clone(), ProjectSettings::landscape_1080p(), true)
                .unwrap();
        assert_eq!(open_project.view().name, "Holiday");

        open_project
            .edit(|session, _| session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top)))
            .unwrap();

        assert_eq!(open_project.revision(), 2);
        assert_eq!(open_project.snapshot().timeline().tracks().len(), 1);
        let reopened = OpenProject::open(file_path, &|_| None).unwrap();
        assert_eq!(reopened.project(), open_project.project());

        open_project.undo().unwrap();
        assert_eq!(open_project.revision(), 3);
        assert!(open_project.snapshot().timeline().tracks().is_empty());
    }

    /// A new project, `First.kadr` in `folder`.
    fn first_project(folder: &Path) -> OpenProject {
        let file_path = folder.join("First.kadr");
        OpenProject::create(file_path, ProjectSettings::landscape_1080p(), false).unwrap()
    }

    fn add_track(open_project: &mut OpenProject) {
        open_project
            .edit(|session, _| session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top)))
            .unwrap();
    }

    /// How many tracks the project file `file_name` of `folder` has.
    fn tracks_saved_in(folder: &Path, file_name: &str) -> usize {
        let project = load_project_file(&folder.join(file_name)).unwrap();
        project.timeline().tracks().len()
    }

    /// Whether the view says that the project's only media file is missing, and
    /// the LUT of its only clip.
    fn missing_marks(open_project: &OpenProject) -> (bool, bool) {
        let view = open_project.view();
        let clip = view.tracks.iter().flat_map(|track| &track.clips).next();
        let color_lut = clip.unwrap().color_lut.as_ref().unwrap();
        (view.media[0].is_missing, color_lut.is_missing)
    }

    #[test]
    fn the_first_view_of_a_project_says_which_files_are_missing() {
        let folder = tempfile::tempdir().unwrap();
        let video = folder.path().join("video.mp4");
        let look = folder.path().join("look.cube");
        for file in [&video, &look] {
            fs::write(file, b"content").unwrap();
        }
        let mut open_project = first_project(folder.path());
        add_track(&mut open_project);
        let track_id = open_project.project().timeline().tracks()[0].id;
        let second = Timestamp::from_whole_seconds(1);
        open_project
            .edit(|session, _| {
                let created = session.execute(ImportMedia::new(MediaAssetDescription {
                    file_path: video.clone(),
                    display_name: "video.mp4".to_string(),
                    kind: MediaKind::Video,
                    duration: Some(TimeSpan::from_whole_seconds(4)),
                    picture_size: Some(PictureSize {
                        width_in_pixels: 1920,
                        height_in_pixels: 1080,
                    }),
                    frame_rate: Some(FrameRate::FPS_30),
                    audio_format: None,
                }))?;
                let media_id = created.first_media_asset_id().unwrap();
                let clip =
                    AddClip::media(track_id, media_id, Timestamp::ZERO, second, Timestamp::ZERO);
                let clip_id = session.execute(clip)?.first_clip_id().unwrap();
                let color_lut = EffectKind::ColorLut(ColorLut::at_full_strength(&look));
                session.execute(AddEffect::new(clip_id, color_lut))
            })
            .unwrap();
        assert_eq!(missing_marks(&open_project), (false, false));
        let marks = open_project.missing_file_marks();
        assert!(!marks.changed_since_the_last_view(std::time::Duration::MAX));
        drop(open_project);

        let reopen = || OpenProject::open(folder.path().join("First.kadr"), &|_| None).unwrap();
        fs::remove_file(&video).unwrap();
        fs::remove_file(&look).unwrap();
        assert_eq!(missing_marks(&reopen()), (true, true));
        // A folder is something, but no LUT.
        fs::create_dir(&video).unwrap();
        fs::create_dir(&look).unwrap();
        assert_eq!(missing_marks(&reopen()), (false, true));
    }

    #[test]
    fn a_project_renamed_just_after_a_change_takes_it_along() {
        let folder = tempfile::tempdir().unwrap();
        let mut open_project = first_project(folder.path());
        for round in 0..10 {
            add_track(&mut open_project);
            open_project.rename(&format!("Name {round}")).unwrap();
            let file_name = format!("Name {round}.kadr");
            assert_eq!(tracks_saved_in(folder.path(), &file_name), round + 1);
        }
        add_track(&mut open_project);
        drop(open_project);
        assert_eq!(tracks_saved_in(folder.path(), "Name 9.kadr"), 11);
        // No earlier name came back, nor any half-written file.
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_project_saved_elsewhere_leaves_its_file_as_it_was_then() {
        let folder = tempfile::tempdir().unwrap();
        let mut open_project = first_project(folder.path());
        add_track(&mut open_project);
        open_project
            .save_as(folder.path().join("Copy.kadr"))
            .unwrap();
        assert_eq!(tracks_saved_in(folder.path(), "First.kadr"), 1);
        assert_eq!(tracks_saved_in(folder.path(), "Copy.kadr"), 1);

        add_track(&mut open_project);
        drop(open_project);
        assert_eq!(tracks_saved_in(folder.path(), "First.kadr"), 1);
        assert_eq!(tracks_saved_in(folder.path(), "Copy.kadr"), 2);
    }

    #[test]
    fn a_failed_save_is_told_and_the_next_change_saves_everything() {
        let folder = tempfile::tempdir().unwrap();
        let mut open_project = first_project(folder.path());
        // A folder where the temporary file goes: nothing can be written.
        let obstacle = folder.path().join("First.kadr.saving");
        fs::create_dir(&obstacle).unwrap();
        add_track(&mut open_project);
        let failure = open_project.saving().outcome();
        assert!(failure.is_some());
        assert_eq!(open_project.view().save_failure, failure);
        assert_eq!(tracks_saved_in(folder.path(), "First.kadr"), 0);
        assert_eq!(open_project.save(), Err(failure.unwrap()));

        // "Save as" gets the work out of there.
        open_project
            .save_as(folder.path().join("Copy.kadr"))
            .unwrap();
        assert_eq!(open_project.view().save_failure, None);
        assert_eq!(tracks_saved_in(folder.path(), "Copy.kadr"), 1);

        fs::remove_dir(&obstacle).unwrap();
        add_track(&mut open_project);
        assert_eq!(open_project.saving().outcome(), None);
        assert_eq!(open_project.view().save_failure, None);
        assert_eq!(tracks_saved_in(folder.path(), "Copy.kadr"), 2);
    }

    #[test]
    fn a_project_is_left_only_once_its_changes_are_on_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let mut open_project = first_project(folder.path());
        let obstacle = folder.path().join("First.kadr.saving");
        fs::create_dir(&obstacle).unwrap();
        // Nothing would be lost: the file already has everything.
        assert_eq!(open_project.save_before_leaving(), Ok(()));
        assert_eq!(open_project.view().save_failure, None);

        add_track(&mut open_project);
        assert!(open_project.save_before_leaving().is_err());
        assert!(open_project.view().save_failure.is_some());
        assert!(open_project.save_before_leaving().is_err(), "still not");
        fs::remove_dir(&obstacle).unwrap();
        assert_eq!(open_project.save_before_leaving(), Ok(()));
        assert_eq!(tracks_saved_in(folder.path(), "First.kadr"), 1);
    }

    #[test]
    fn changes_given_up_are_not_written_when_the_project_is_left() {
        let folder = tempfile::tempdir().unwrap();
        let mut open_project = first_project(folder.path());
        let obstacle = folder.path().join("First.kadr.saving");
        fs::create_dir(&obstacle).unwrap();
        add_track(&mut open_project);
        open_project.give_up_saving();
        fs::remove_dir(&obstacle).unwrap();
        drop(open_project);
        assert_eq!(tracks_saved_in(folder.path(), "First.kadr"), 0);
    }

    #[test]
    fn a_file_deleted_meanwhile_is_made_again_by_saving() {
        let folder = tempfile::tempdir().unwrap();
        let mut open_project = first_project(folder.path());
        fs::remove_file(folder.path().join("First.kadr")).unwrap();
        open_project.save().unwrap();
        assert_eq!(tracks_saved_in(folder.path(), "First.kadr"), 0);
    }

    #[test]
    fn a_project_made_beforehand_opens_with_an_empty_history() {
        let directory = tempfile::tempdir().unwrap();
        let file_path = directory.path().join("Made.kadr");
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap();
        let made = session.project().clone();

        let mut open_project =
            OpenProject::create_with_project(file_path.clone(), made.clone(), false).unwrap();
        assert_eq!(open_project.project(), &made);
        assert_eq!(
            open_project.undo().unwrap_err().code,
            ErrorCode::NothingToUndo
        );
        let reopened = OpenProject::open(file_path.clone(), &|_| None).unwrap();
        assert_eq!(reopened.project(), &made);

        let taken = OpenProject::create_with_project(file_path, made, false);
        assert_eq!(
            taken.err().map(|error| error.code),
            Some(ErrorCode::ProjectNameTaken)
        );
    }

    #[test]
    fn undoing_the_first_video_makes_the_format_automatic_again() {
        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("Auto.kadr"),
            ProjectSettings::landscape_1080p(),
            true,
        )
        .unwrap();
        let video = MediaAssetDescription {
            file_path: PathBuf::from("C:/videos/phone.mp4"),
            display_name: "phone.mp4".to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(4)),
            picture_size: Some(PictureSize {
                width_in_pixels: 1080,
                height_in_pixels: 1920,
            }),
            frame_rate: Some(FrameRate::FPS_25),
            audio_format: None,
        };
        let media_ids = open_project
            .edit(|session, _| import_media_files(session, vec![video]))
            .unwrap();
        let place_video = EditRequest::AddMediaAtEnd {
            media_id: media_ids[0],
        };
        open_project
            .edit(|session, adopts| apply_edit_request(session, adopts, &place_video))
            .unwrap();
        assert!(!open_project.view().adopts_first_video_format);

        open_project.undo().unwrap();
        assert!(open_project.view().adopts_first_video_format);
        assert_eq!(
            open_project.project().settings(),
            &ProjectSettings::landscape_1080p()
        );

        open_project.redo().unwrap();
        assert!(!open_project.view().adopts_first_video_format);
        assert_eq!(
            open_project
                .project()
                .settings()
                .canvas_size
                .height_in_pixels,
            1920
        );

        // Undoing the import does not touch the flag; the next video decides again.
        open_project.undo().unwrap();
        open_project.undo().unwrap();
        assert!(open_project.view().adopts_first_video_format);
    }

    #[test]
    fn several_files_go_one_after_the_other_in_one_undo_step() {
        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("Several.kadr"),
            ProjectSettings::landscape_1080p(),
            true,
        )
        .unwrap();
        let file = |name: &str, kind: MediaKind, seconds: Option<u64>| MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/videos/{name}")),
            display_name: name.to_string(),
            kind,
            duration: seconds.map(TimeSpan::from_whole_seconds),
            picture_size: Some(PictureSize {
                width_in_pixels: 1080,
                height_in_pixels: 1920,
            }),
            frame_rate: (kind == MediaKind::Video).then_some(FrameRate::FPS_25),
            audio_format: None,
        };
        let names = |open_project: &OpenProject| -> Vec<String> {
            let project = open_project.snapshot();
            let mut clips: Vec<_> = project.timeline().tracks()[0].clips().iter().collect();
            clips.sort_by_key(|clip| clip.timeline_start);
            let mut end = Timestamp::ZERO;
            clips
                .into_iter()
                .map(|clip| {
                    assert_eq!(clip.timeline_start, end, "a gap or an overlap");
                    end = clip.timeline_end();
                    let media_id = clip.media_asset_id().unwrap();
                    project
                        .media_asset(media_id)
                        .unwrap()
                        .description
                        .display_name
                        .clone()
                })
                .collect()
        };

        // A photo chosen first does not keep the first video from setting the
        // project's format.
        let first_ones = open_project
            .edit(|session, adopts| {
                import_and_place_media_files(
                    session,
                    adopts,
                    vec![
                        file("photo.jpg", MediaKind::Image, None),
                        file("a.mp4", MediaKind::Video, Some(4)),
                        file("b.mp4", MediaKind::Video, Some(2)),
                    ],
                    MediaPlacement::AtEndOfFirstTrack,
                )
            })
            .unwrap()
            .created_clip_ids;
        assert_eq!(names(&open_project), ["photo.jpg", "a.mp4", "b.mp4"]);
        assert_eq!(
            open_project
                .snapshot()
                .settings()
                .canvas_size
                .height_in_pixels,
            1920
        );

        // Between two clips, in the order chosen; the same file twice is one media.
        open_project
            .edit(|session, adopts| {
                import_and_place_media_files(
                    session,
                    adopts,
                    vec![
                        file("c.mp4", MediaKind::Video, Some(1)),
                        file("a.mp4", MediaKind::Video, Some(4)),
                    ],
                    MediaPlacement::InsertedBefore {
                        clip_id: Some(first_ones[1]),
                    },
                )
            })
            .unwrap();
        assert_eq!(
            names(&open_project),
            ["photo.jpg", "c.mp4", "a.mp4", "a.mp4", "b.mp4"]
        );
        assert_eq!(open_project.snapshot().media_assets().len(), 4);
        assert_eq!(open_project.view().undo_label.as_deref(), Some("addClips"));

        // One undo takes them all back.
        open_project.undo().unwrap();
        assert_eq!(names(&open_project), ["photo.jpg", "a.mp4", "b.mp4"]);
        assert_eq!(open_project.snapshot().media_assets().len(), 3);

        // At a moment of a track, each starts where the one before it ends.
        let track_id = open_project.snapshot().timeline().tracks()[0].id;
        open_project
            .edit(|session, adopts| {
                import_and_place_media_files(
                    session,
                    adopts,
                    vec![
                        file("d.mp4", MediaKind::Video, Some(1)),
                        file("e.mp4", MediaKind::Video, Some(1)),
                    ],
                    MediaPlacement::At {
                        track_id: Some(track_id),
                        start_ticks: Timestamp::from_whole_seconds(11).ticks(),
                    },
                )
            })
            .unwrap();
        assert_eq!(
            names(&open_project),
            ["photo.jpg", "a.mp4", "b.mp4", "d.mp4", "e.mp4"]
        );
    }

    #[test]
    fn a_file_inserted_before_a_clip_is_one_undo_step_and_clips_reorder() {
        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("Phone.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let video = |name: &str, seconds: u64| MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/videos/{name}")),
            display_name: name.to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(seconds)),
            picture_size: Some(PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            }),
            frame_rate: Some(FrameRate::FPS_25),
            audio_format: None,
        };
        let first = open_project
            .edit(|session, adopts| {
                import_and_place_media(
                    session,
                    adopts,
                    video("first.mp4", 4),
                    MediaPlacement::AtEndOfFirstTrack,
                )
            })
            .unwrap()
            .created_clip_ids[0];
        let inserted = open_project
            .edit(|session, adopts| {
                import_and_place_media(
                    session,
                    adopts,
                    video("second.mp4", 3),
                    MediaPlacement::InsertedBefore {
                        clip_id: Some(first),
                    },
                )
            })
            .unwrap()
            .created_clip_ids[0];
        let starts = |open_project: &OpenProject| -> Vec<(ClipId, u64)> {
            let mut clips: Vec<(ClipId, u64)> = open_project.snapshot().timeline().tracks()[0]
                .clips()
                .iter()
                .map(|clip| {
                    (
                        clip.id,
                        clip.timeline_start.ticks() / Timestamp::from_whole_seconds(1).ticks(),
                    )
                })
                .collect();
            clips.sort_by_key(|(_, start)| *start);
            clips
        };
        assert_eq!(starts(&open_project), vec![(inserted, 0), (first, 3)]);
        assert_eq!(open_project.snapshot().media_assets().len(), 2);

        let move_first_back = EditRequest::MoveClipInTrackOrder {
            clip_id: first,
            new_place: 0,
        };
        open_project
            .edit(|session, adopts| apply_edit_request(session, adopts, &move_first_back))
            .unwrap();
        assert_eq!(starts(&open_project), vec![(first, 0), (inserted, 4)]);

        open_project.undo().unwrap();
        open_project.undo().unwrap();
        assert_eq!(starts(&open_project), vec![(first, 0)]);
        assert_eq!(
            open_project.snapshot().media_assets().len(),
            1,
            "the import is undone with the insertion"
        );
    }

    #[test]
    fn a_request_made_on_another_opening_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let file_path = directory.path().join("Holiday.kadr");
        let first =
            OpenProject::create(file_path.clone(), ProjectSettings::landscape_1080p(), false)
                .unwrap();
        let shown_opening = first.view().opening_identity;
        assert_eq!(first.check_shown_opening(Some(shown_opening)), Ok(()));
        assert_eq!(first.check_shown_opening(None), Ok(()));

        // Another project is opened (here, the same file again) before the
        // request arrives.
        let second = OpenProject::open(file_path, &|_| None).unwrap();
        let error = second.check_shown_opening(Some(shown_opening)).unwrap_err();
        assert_eq!(error.code, ErrorCode::ProjectChanged);
    }

    #[test]
    fn background_work_asked_on_another_opening_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let file_path = directory.path().join("Holiday.kadr");
        let first =
            OpenProject::create(file_path.clone(), ProjectSettings::landscape_1080p(), false)
                .unwrap();
        let shown_opening = first.view().opening_identity;
        let (snapshot, opening) = first
            .snapshot_of_shown_opening(Some(shown_opening))
            .unwrap();
        assert_eq!(opening, shown_opening);
        assert!(Arc::ptr_eq(&snapshot, &first.snapshot()));

        // A Stabilise click waits for the project while Claude opens another
        // one (here, the same file again): it must not start on that one's
        // clip of the same id.
        let second = OpenProject::open(file_path, &|_| None).unwrap();
        let error = second
            .snapshot_of_shown_opening(Some(shown_opening))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::ProjectChanged);
        let (_, opening) = second.snapshot_of_shown_opening(None).unwrap();
        assert_eq!(opening, second.identity());
    }

    #[test]
    fn a_step_is_undone_by_revision_only_while_it_is_the_last() {
        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("p.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let add_track = |open_project: &mut OpenProject| {
            open_project
                .edit(|session, _| {
                    session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                })
                .unwrap();
        };
        add_track(&mut open_project);
        let shown_revision = open_project.revision();
        assert_eq!(
            open_project.check_last_step_shown_at(Some(shown_revision)),
            Ok(())
        );

        // Another step comes on top.
        add_track(&mut open_project);
        let error = open_project
            .check_last_step_shown_at(Some(shown_revision))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::UndoStepNotLast);
        assert_eq!(open_project.check_last_step_shown_at(None), Ok(()));
    }

    #[test]
    fn a_refused_change_changes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("p.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let error = open_project.undo().unwrap_err();
        assert_eq!(error.code, ErrorCode::NothingToUndo);
        assert_eq!(open_project.revision(), 1);
    }

    #[test]
    fn renaming_moves_the_file_and_refuses_taken_names() {
        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("First.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        fs::write(directory.path().join("Taken.kadr"), "{}").unwrap();

        open_project.rename("Second").unwrap();
        assert!(directory.path().join("Second.kadr").exists());
        assert!(!directory.path().join("First.kadr").exists());
        assert_eq!(open_project.view().name, "Second");

        let error = open_project.rename("Taken").unwrap_err();
        assert_eq!(error.code, ErrorCode::ProjectNameTaken);
        assert!(open_project.rename("a/b").is_err());
    }

    #[cfg(feature = "claude")]
    #[test]
    fn claude_changes_share_the_history_and_only_undo_claudes_own_steps() {
        use kadr_core::commands::{AddTrack, TrackPosition};

        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("Shared.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        EditableProject::change_in_one_step(&mut open_project, "Add a track", &mut |transaction| {
            transaction.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))?;
            Ok(())
        })
        .unwrap();
        assert_eq!(open_project.revision(), 2);
        assert_eq!(
            open_project.view().undo_label.as_deref(),
            Some("Claude: Add a track")
        );
        // Saved like any change.
        let reopened =
            OpenProject::open(open_project.file_path().to_path_buf(), &|_| None).unwrap();
        assert_eq!(reopened.project().timeline().tracks().len(), 1);

        // The user's step on top: Claude may not undo it.
        open_project
            .edit(|session, _| session.execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top)))
            .unwrap();
        let refusal = EditableProject::undo(&mut open_project).unwrap_err();
        assert!(
            refusal.to_string().contains("made by the user"),
            "{refusal}"
        );
        OpenProject::undo(&mut open_project).unwrap();
        assert_eq!(
            EditableProject::undo(&mut open_project).unwrap(),
            "Claude: Add a track"
        );
        assert!(open_project.project().timeline().tracks().is_empty());
    }

    #[cfg(feature = "claude")]
    #[test]
    fn a_failing_claude_step_changes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let mut open_project = OpenProject::create(
            directory.path().join("Refused.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let error = EditableProject::change_in_one_step(&mut open_project, "Fail", &mut |_| {
            Err(ToolError::new("clip 9 does not exist"))
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "clip 9 does not exist");
        assert_eq!(open_project.revision(), 1);
        assert!(open_project.view().undo_label.is_none());
    }

    #[test]
    fn creating_over_an_existing_project_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let file_path = directory.path().join("Same.kadr");
        OpenProject::create(file_path.clone(), ProjectSettings::square_1080(), false).unwrap();
        let error = OpenProject::create(file_path, ProjectSettings::square_1080(), false)
            .err()
            .unwrap();
        assert_eq!(error.code, ErrorCode::ProjectNameTaken);
    }
}
