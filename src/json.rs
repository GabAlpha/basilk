use std::{error::Error, fs, hash::DefaultHasher, hash::Hash, hash::Hasher, io, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{from_str, to_string};

use crate::{
    migration::{Migration, JSON_VERSIONS},
    note::Note,
    project::Project,
};

pub struct Json;

static DIR_CONFIG_NAME: &str = env!("CARGO_PKG_NAME");
static DATA_FILE_NAME: &str = "basilk_data.json";

#[derive(Serialize, Deserialize)]
struct DataWrapper {
    version: String,
    data: Vec<Project>,
    /// Global notes; `default` keeps pre-notes data files loadable.
    #[serde(default)]
    notes: Vec<Note>,
}

/// Borrowed view of `DataWrapper` for serialization, so the write paths
/// do not deep-copy projects and notes.
#[derive(Serialize)]
struct DataWrapperRef<'a> {
    version: &'a str,
    data: &'a [Project],
    notes: &'a [Note],
}

impl Json {
    pub fn get_dir_path() -> PathBuf {
        if let Ok(dir) = std::env::var("BASILK_CONFIG_DIR") {
            return PathBuf::from(dir);
        }

        let mut path = dirs::config_dir().unwrap();
        path.push(DIR_CONFIG_NAME);

        path
    }

    pub(crate) fn get_data_path() -> PathBuf {
        let mut path = PathBuf::new();
        path.push(Json::get_dir_path().as_path());
        path.push(DATA_FILE_NAME);

        path
    }

    /// Content fingerprint of the on-disk data file. The TUI polls this in
    /// its event loop to notice writes made by another process (the agent
    /// CLI); hashing the bytes avoids relying on filesystem timestamp
    /// resolution. `None` means the file does not exist or cannot be read.
    pub(crate) fn data_revision() -> Option<u64> {
        let bytes = fs::read(Json::get_data_path()).ok()?;
        Some(hash_bytes(&bytes))
    }

    fn get_json_path(version: String) -> PathBuf {
        let mut path = PathBuf::new();
        path.push(Json::get_dir_path().as_path());
        path.push(format!("{version}.json"));

        path
    }

    /// Bring the data file up to date: migrate the current file in place,
    /// or bootstrap it from the legacy versioned files.
    pub fn check() -> Result<bool, Box<dyn Error>> {
        fs::create_dir_all(Json::get_dir_path())?;
        let data_path = Json::get_data_path();

        if data_path.is_file() {
            Json::check_data_file(&data_path)
        } else {
            Json::check_legacy_files(&data_path)
        }
    }

    /// The current data file exists. An empty file is reset to the latest
    /// version; otherwise any pending migrations are applied one by one.
    fn check_data_file(data_path: &PathBuf) -> Result<bool, Box<dyn Error>> {
        let json_raw = fs::read_to_string(data_path)?;

        if json_raw.trim().is_empty() {
            Json::write_internal(data_path, JSON_VERSIONS.last().unwrap(), &[], &[])?;
            return Ok(false);
        }

        let wrapper: DataWrapper = from_str(&json_raw)?;
        let migrations = Migration::get_migrations(&wrapper.version, wrapper.data);

        if migrations.is_empty() {
            return Ok(false);
        }

        for (version, migration_data) in migrations {
            Json::write_internal(data_path, version, &migration_data, &wrapper.notes)?;
        }

        Ok(true)
    }

    /// No current data file: migrate the oldest legacy versioned file into
    /// the new format, or seed a fresh empty data file when none exists.
    /// After a legacy migration the whole check re-runs to verify the new
    /// file and apply any further migrations on top; the legacy file is
    /// removed only once that verification passed.
    fn check_legacy_files(data_path: &PathBuf) -> Result<bool, Box<dyn Error>> {
        let old_version = JSON_VERSIONS
            .into_iter()
            .find(|version| Json::get_json_path(version.to_string()).is_file());

        let Some(old_version) = old_version else {
            Json::write_internal(data_path, JSON_VERSIONS.last().unwrap(), &[], &[])?;
            return Ok(false);
        };

        let old_path = Json::get_json_path(old_version.to_string());
        let json_raw = fs::read_to_string(&old_path)?;
        let data = from_str::<Vec<Project>>(&json_raw)?;

        Json::write_internal(data_path, old_version, &data, &[])?;

        // Verify the rewritten file (and apply further migrations) before
        // removing the legacy copy.
        let migrated = Json::check()?;

        // Best-effort cleanup; a leftover legacy file is harmless.
        let _ = fs::remove_file(old_path);

        Ok(migrated)
    }

    /// Strict read of the on-disk wrapper: a missing file yields `None`,
    /// while an unreadable or unparseable file is an error, so the write
    /// paths never clobber corrupt data with an empty counterpart.
    fn read_wrapper() -> Result<Option<DataWrapper>, Box<dyn Error>> {
        let path = Json::get_data_path();
        match fs::read_to_string(&path) {
            Ok(json) => Ok(Some(from_str(&json)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Box::new(e)),
        }
    }

    /// Read projects and notes from the same snapshot of the file.
    pub fn read_all() -> Result<(Vec<Project>, Vec<Note>), Box<dyn Error>> {
        Ok(Json::read_wrapper()?
            .map(|wrapper| (wrapper.data, wrapper.notes))
            .unwrap_or_default())
    }

    #[cfg(test)]
    pub fn read() -> Result<Vec<Project>, Box<dyn Error>> {
        Ok(Json::read_all()?.0)
    }

    /// Schema version stored in the data file, if it exists and parses.
    pub fn read_version() -> Option<String> {
        Json::read_wrapper()
            .ok()
            .flatten()
            .map(|wrapper| wrapper.version)
    }

    /// Write the project list, keeping the notes already on disk. Fails
    /// without writing when the on-disk data cannot be parsed.
    /// Write the project list, returning the content revision of the bytes
    /// that were written. TUI callers pass it to `App::after_write` so their
    /// own write is not mistaken for an external one.
    pub fn write(projects: &[Project]) -> Result<u64, Box<dyn Error>> {
        let path = Json::get_data_path();
        let wrapper = Json::read_wrapper()?;
        // A missing file is seeded at the latest version; an existing one
        // keeps its version even when newer than this binary knows about.
        let version = wrapper
            .as_ref()
            .map(|w| w.version.clone())
            .unwrap_or_else(|| JSON_VERSIONS.last().unwrap().to_string());
        let notes = wrapper.map(|w| w.notes).unwrap_or_default();

        Json::write_internal(&path, &version, projects, &notes)
    }

    /// Lenient startup read: a missing or unparseable file yields no notes.
    pub fn read_notes() -> Vec<Note> {
        Json::read_wrapper()
            .ok()
            .flatten()
            .map(|wrapper| wrapper.notes)
            .unwrap_or_default()
    }

    /// Write the note list, keeping the projects already on disk. Returns the
    /// content revision of the bytes that were written. Fails without writing
    /// when the on-disk data cannot be parsed.
    pub fn write_notes(notes: &[Note]) -> Result<u64, Box<dyn Error>> {
        let path = Json::get_data_path();
        let wrapper = Json::read_wrapper()?;
        // A missing file is seeded at the latest version; an existing one
        // keeps its version even when newer than this binary knows about.
        let version = wrapper
            .as_ref()
            .map(|w| w.version.clone())
            .unwrap_or_else(|| JSON_VERSIONS.last().unwrap().to_string());
        let projects = wrapper.map(|w| w.data).unwrap_or_default();

        Json::write_internal(&path, &version, &projects, notes)
    }

    fn write_internal(
        path: &PathBuf,
        version: &str,
        data: &[Project],
        notes: &[Note],
    ) -> Result<u64, Box<dyn Error>> {
        let json = to_string(&DataWrapperRef {
            version,
            data,
            notes,
        })
        .unwrap();
        let revision = hash_bytes(json.as_bytes());

        // Write to a temp file in the same directory and rename it over the
        // target, so an interrupted write never leaves a truncated data file
        // behind (the rename is atomic only within one filesystem).
        let mut tmp_name = path.file_name().unwrap().to_os_string();
        tmp_name.push(".tmp");
        let tmp_path = path.with_file_name(tmp_name);

        if let Err(e) = fs::write(&tmp_path, &json).and_then(|()| fs::rename(&tmp_path, path)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("failed to write {}: {e}", path.display()).into());
        }

        Ok(revision)
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::Note;
    use crate::task::{TASK_PRIORITY_NONE, TASK_STATUS_DONE};
    use crate::test_utils::{make_task, ENV_LOCK};

    #[test]
    fn check_creates_empty_data_file_and_read_returns_empty() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        let migrated = Json::check().unwrap();
        assert!(!migrated);
        assert!(Json::get_data_path().is_file());
        assert_eq!(Json::read().unwrap(), vec![]);
    }

    #[test]
    fn write_then_read_round_trips() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        Json::check().unwrap();

        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_DONE, TASK_PRIORITY_NONE)],
        }];

        Json::write(&projects).unwrap();
        assert_eq!(Json::read().unwrap(), projects);
    }

    #[test]
    fn check_resets_an_empty_data_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        fs::write(Json::get_data_path(), "  ").unwrap();
        let migrated = Json::check().unwrap();

        assert!(!migrated);
        assert_eq!(Json::read().unwrap(), vec![]);
    }

    #[test]
    fn notes_round_trip_and_projects_write_preserves_them() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        Json::check().unwrap();

        let notes = vec![Note {
            title: "n".to_string(),
            body: "# hi".to_string(),
            created_at: Some(1_700_000_000),
            updated_at: None,
        }];
        Json::write_notes(&notes).unwrap();
        assert_eq!(Json::read_notes(), notes);

        // A projects write (the common mutation path) must not drop notes
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_DONE, TASK_PRIORITY_NONE)],
        }];
        Json::write(&projects).unwrap();
        assert_eq!(Json::read().unwrap(), projects);
        assert_eq!(Json::read_notes(), notes);

        // ...and a notes write must not drop projects
        Json::write_notes(&[]).unwrap();
        assert_eq!(Json::read().unwrap(), projects);
    }

    #[test]
    fn write_does_not_leave_a_temp_file_behind() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        Json::check().unwrap();

        Json::write(&[]).unwrap();

        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name != DATA_FILE_NAME)
            .collect();
        assert!(leftovers.is_empty(), "leftover files: {leftovers:?}");
    }

    #[test]
    fn get_dir_path_honors_the_env_var() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        assert_eq!(Json::get_dir_path(), dir.path());
    }

    #[test]
    fn get_dir_path_falls_back_to_the_config_dir() {
        // Must not run in parallel with tests that set BASILK_CONFIG_DIR
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("BASILK_CONFIG_DIR");

        let path = Json::get_dir_path();

        assert!(path.ends_with(env!("CARGO_PKG_NAME")));
    }

    #[test]
    fn check_returns_false_when_the_data_file_is_already_current() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        Json::check().unwrap(); // creates the file at the current version

        // Second run reads the existing (current) file: no migrations
        let migrated = Json::check().unwrap();

        assert!(!migrated);
    }

    #[test]
    fn check_migrates_old_versioned_files() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        // Old format: a bare Vec<Project> stored in `<version>.json`
        let old_projects = vec![Project {
            title: "legacy".to_string(),
            tasks: vec![make_task("old task", TASK_STATUS_DONE, 3)],
        }];
        let old_path = Json::get_json_path(JSON_VERSIONS[0].to_string());
        fs::write(&old_path, to_string(&old_projects).unwrap()).unwrap();

        let migrated = Json::check().unwrap();

        assert!(migrated);
        assert!(!old_path.is_file(), "old versioned file is removed");

        let projects = Json::read().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].title, "legacy");
        // Migrations reset priority to NONE and clear the note
        assert_eq!(projects[0].tasks[0].priority, TASK_PRIORITY_NONE);
        assert_eq!(projects[0].tasks[0].note, "");
    }

    #[test]
    fn failed_legacy_migration_keeps_the_old_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        let old_path = Json::get_json_path(JSON_VERSIONS[0].to_string());
        fs::write(&old_path, to_string(&Vec::<Project>::new()).unwrap()).unwrap();

        // A directory where the data file should be makes the rename fail,
        // so the migration errors out before touching the legacy file.
        fs::create_dir(Json::get_data_path()).unwrap();

        assert!(Json::check().is_err());
        assert!(
            old_path.is_file(),
            "legacy file survives a failed migration"
        );
    }

    #[test]
    fn read_errors_on_a_corrupt_data_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        Json::check().unwrap();

        fs::write(Json::get_data_path(), "{ not json").unwrap();

        assert!(Json::read().is_err());
    }

    #[test]
    fn write_refuses_to_overwrite_a_corrupt_data_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        Json::check().unwrap();

        let corrupt = "{ not json";
        fs::write(Json::get_data_path(), corrupt).unwrap();

        assert!(Json::write(&[]).is_err());
        assert!(Json::write_notes(&[]).is_err());
        assert_eq!(
            fs::read_to_string(Json::get_data_path()).unwrap(),
            corrupt,
            "the corrupt file is left untouched"
        );
    }

    #[test]
    fn read_notes_returns_empty_for_a_missing_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        assert_eq!(Json::read_notes(), vec![]);
    }

    #[test]
    fn writes_seed_a_missing_file_at_the_latest_version() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        let last_version = *JSON_VERSIONS.last().unwrap();

        Json::write(&[]).unwrap();
        let wrapper: DataWrapper =
            from_str(&fs::read_to_string(Json::get_data_path()).unwrap()).unwrap();
        assert_eq!(wrapper.version, last_version);

        fs::remove_file(Json::get_data_path()).unwrap();
        Json::write_notes(&[]).unwrap();
        let wrapper: DataWrapper =
            from_str(&fs::read_to_string(Json::get_data_path()).unwrap()).unwrap();
        assert_eq!(wrapper.version, last_version);
    }

    #[test]
    fn data_revision_tracks_the_file_contents() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        assert_eq!(Json::data_revision(), None, "missing file");

        Json::check().unwrap();
        let first = Json::data_revision();
        assert!(first.is_some());

        Json::write(&[Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_DONE, TASK_PRIORITY_NONE)],
        }])
        .unwrap();
        let second = Json::data_revision();
        assert!(second.is_some());
        assert_ne!(first, second);

        fs::remove_file(Json::get_data_path()).unwrap();
        assert_eq!(Json::data_revision(), None);
    }

    #[test]
    fn read_version_returns_the_schema_version_or_none() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());

        assert_eq!(Json::read_version(), None);

        Json::check().unwrap();
        assert_eq!(
            Json::read_version().as_deref(),
            JSON_VERSIONS.last().copied()
        );
    }

    #[test]
    fn write_preserves_an_unknown_newer_version() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", dir.path());
        Json::check().unwrap();

        // Simulate a file written by a newer binary: the version must not
        // be downgraded by a write.
        fs::write(
            Json::get_data_path(),
            to_string(&DataWrapper {
                version: "zzz99".to_string(),
                data: vec![],
                notes: vec![],
            })
            .unwrap(),
        )
        .unwrap();

        Json::write(&[]).unwrap();

        let wrapper: DataWrapper =
            from_str(&fs::read_to_string(Json::get_data_path()).unwrap()).unwrap();
        assert_eq!(wrapper.version, "zzz99");
    }
}
