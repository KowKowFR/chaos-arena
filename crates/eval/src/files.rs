//! The output directory: the lock that keeps a second runner out, the
//! atomic write of the state file, and the atomic publication of a folder
//! of exports.
//!
//! Every file is first written under a temporary name in the same folder,
//! flushed to the disk, then renamed: a reader, or the runner after a crash
//! or a power cut, sees the old content or the new one, never half of it.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Name of the lock file of an output directory.
pub const LOCK_FILE: &str = ".lock";

/// A failure on the output directory.
#[derive(Debug, Error)]
pub enum FilesError {
    /// A file system operation failed.
    #[error("{action} {}: {source}", path.display())]
    Io {
        /// What was being done, e.g. "cannot write".
        action: &'static str,
        /// The file or folder.
        path: PathBuf,
        /// What the system answered.
        source: io::Error,
    },
    /// Another process holds the lock of the directory.
    #[error(
        "another runner is using {}: it is probably still waiting in another terminal or tmux \
         window. Stop it first (ctrl-c), or wait for it to end",
        path.display()
    )]
    Locked {
        /// The directory.
        path: PathBuf,
    },
    /// A folder of exports is already there and is not the one this run
    /// would write.
    #[error(
        "{} already exists and holds other results: the runner never overwrites an export. \
         Move it away, or choose another output directory",
        path.display()
    )]
    InTheWay {
        /// The folder.
        path: PathBuf,
    },
}

fn io_error<'a>(action: &'static str, path: &'a Path) -> impl FnOnce(io::Error) -> FilesError + 'a {
    move |source| FilesError::Io {
        action,
        path: path.to_owned(),
        source,
    }
}

/// An output directory, locked for this process.
///
/// The lock is an advisory lock of the operating system on [`LOCK_FILE`]: it
/// is released when the process ends, however it ends, so a crash never
/// leaves a stale lock behind.
#[derive(Debug)]
pub struct OutputDir {
    path: PathBuf,
    _lock: File,
}

impl OutputDir {
    /// Creates the directory if needed and locks it.
    ///
    /// # Errors
    ///
    /// [`FilesError::Locked`] when another process holds the lock,
    /// [`FilesError::Io`] when the directory or the lock file cannot be
    /// created.
    pub fn open(path: &Path) -> Result<Self, FilesError> {
        fs::create_dir_all(path).map_err(io_error("cannot create", path))?;
        let lock_path = path.join(LOCK_FILE);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(io_error("cannot open", &lock_path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(FilesError::Locked {
                    path: path.to_owned(),
                })
            }
            Err(TryLockError::Error(source)) => {
                return Err(FilesError::Io {
                    action: "cannot lock",
                    path: lock_path,
                    source,
                })
            }
        }

        Ok(Self {
            path: path.to_owned(),
            _lock: lock,
        })
    }

    /// The directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Writes `content` to `path` atomically, replacing the file if it exists.
///
/// # Errors
///
/// [`FilesError::Io`].
pub fn write_atomic(path: &Path, content: &[u8]) -> Result<(), FilesError> {
    let temporary = temporary_name(path);
    write_new(&temporary, content)?;
    fs::rename(&temporary, path).map_err(io_error("cannot write", path))?;
    sync_parent(path);
    Ok(())
}

/// Publishes `files` as the folder `name` of `parent`, all at once: they are
/// written to a hidden folder, flushed, then the folder is renamed.
///
/// # Errors
///
/// [`FilesError::InTheWay`] when `parent/name` already exists: it is never
/// replaced. [`FilesError::Io`] otherwise.
pub fn publish_folder(
    parent: &Path,
    name: &str,
    files: &[(&str, Vec<u8>)],
) -> Result<PathBuf, FilesError> {
    let target = parent.join(name);
    if target.exists() {
        return Err(FilesError::InTheWay { path: target });
    }

    // A folder left by a run that died while writing it.
    let staging = parent.join(format!(".{name}.partial"));
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(io_error("cannot remove", &staging))?;
    }
    fs::create_dir(&staging).map_err(io_error("cannot create", &staging))?;
    for (file, content) in files {
        write_new(&staging.join(file), content)?;
    }
    sync_dir(&staging);

    // On the systems the runner targets, renaming a folder onto an existing
    // folder that is not empty fails, so a folder that appeared meanwhile is
    // not replaced either.
    if target.exists() {
        return Err(FilesError::InTheWay { path: target });
    }
    fs::rename(&staging, &target).map_err(io_error("cannot write", &target))?;
    sync_dir(parent);
    Ok(target)
}

/// Whether the folder `parent/name` holds exactly `files`, byte for byte.
///
/// # Errors
///
/// [`FilesError::Io`] when a file of the folder cannot be read.
pub fn folder_holds(
    parent: &Path,
    name: &str,
    files: &[(&str, Vec<u8>)],
) -> Result<bool, FilesError> {
    let folder = parent.join(name);
    let entries = fs::read_dir(&folder).map_err(io_error("cannot read", &folder))?;
    let count = entries.count();
    if count != files.len() {
        return Ok(false);
    }
    for (file, content) in files {
        let path = folder.join(file);
        match fs::read(&path) {
            Ok(existing) if existing == *content => {}
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(source) => {
                return Err(FilesError::Io {
                    action: "cannot read",
                    path,
                    source,
                })
            }
        }
    }
    Ok(true)
}

fn temporary_name(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.tmp"))
}

/// Creates `path` (replacing a leftover), writes `content` and flushes it to
/// the disk.
fn write_new(path: &Path, content: &[u8]) -> Result<(), FilesError> {
    let mut file = File::create(path).map_err(io_error("cannot create", path))?;
    file.write_all(content)
        .and_then(|()| file.sync_all())
        .map_err(io_error("cannot write", path))
}

fn sync_parent(path: &Path) {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        sync_dir(parent);
    }
}

/// Flushes the entries of a folder: a rename is durable once its folder is.
/// Best effort: not every system lets a folder be opened for that, and the
/// file itself is already on the disk.
fn sync_dir(path: &Path) {
    let _ = File::open(path).and_then(|dir| dir.sync_all());
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{folder_holds, publish_folder, write_atomic, FilesError, OutputDir, LOCK_FILE};
    use crate::testing::TempDir;

    fn files() -> Vec<(&'static str, Vec<u8>)> {
        vec![("a.csv", b"x,y\n".to_vec()), ("b.json", b"{}\n".to_vec())]
    }

    #[test]
    fn a_directory_is_created_and_locked_once() {
        let temp = TempDir::new("files-lock");
        let path = temp.path().join("run");

        let first = OutputDir::open(&path).unwrap();
        assert_eq!(first.path(), path);
        assert!(path.join(LOCK_FILE).exists());
        assert!(matches!(
            OutputDir::open(&path),
            Err(FilesError::Locked { .. })
        ));

        drop(first);
        assert!(OutputDir::open(&path).is_ok());
    }

    #[test]
    fn an_atomic_write_replaces_the_file_and_leaves_nothing_else() {
        let temp = TempDir::new("files-atomic");
        let path = temp.path().join("state.json");

        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"two");
        let names: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["state.json"]);
    }

    #[test]
    fn a_folder_is_published_once_and_never_replaced() {
        let temp = TempDir::new("files-publish");

        let folder = publish_folder(temp.path(), "m1", &files()).unwrap();

        assert_eq!(folder, temp.path().join("m1"));
        assert_eq!(fs::read(folder.join("a.csv")).unwrap(), b"x,y\n");
        assert_eq!(fs::read(folder.join("b.json")).unwrap(), b"{}\n");
        assert!(!temp.path().join(".m1.partial").exists());

        let again = publish_folder(temp.path(), "m1", &[("a.csv", b"other".to_vec())]);
        assert!(matches!(again, Err(FilesError::InTheWay { .. })));
        assert_eq!(fs::read(folder.join("a.csv")).unwrap(), b"x,y\n");
    }

    #[test]
    fn a_folder_left_half_written_by_a_crash_is_written_again() {
        let temp = TempDir::new("files-partial");
        let staging = temp.path().join(".m1.partial");
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join("a.csv"), b"half").unwrap();

        publish_folder(temp.path(), "m1", &files()).unwrap();

        assert_eq!(fs::read(temp.path().join("m1/a.csv")).unwrap(), b"x,y\n");
        assert!(!staging.exists());
    }

    #[test]
    fn a_folder_is_compared_byte_for_byte() {
        let temp = TempDir::new("files-holds");
        publish_folder(temp.path(), "m1", &files()).unwrap();

        assert!(folder_holds(temp.path(), "m1", &files()).unwrap());
        assert!(!folder_holds(temp.path(), "m1", &files()[..1]).unwrap());
        let mut changed = files();
        changed[1].1 = b"{ }\n".to_vec();
        assert!(!folder_holds(temp.path(), "m1", &changed).unwrap());
        let mut renamed = files();
        renamed[1].0 = "c.json";
        assert!(!folder_holds(temp.path(), "m1", &renamed).unwrap());
        assert!(folder_holds(temp.path(), "missing", &files()).is_err());
    }
}
