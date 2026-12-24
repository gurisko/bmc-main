//! The packages the user removed from a profile, which
//! [`add_missing_packages`](crate::add_missing::add_missing_packages) does not add back.
//!
//! The record is `<profile_dir>/.removed-by-user.json`, beside the profile lock,
//! so it outlives reboots and activations, which replace only generations.
//! Every change to it is made under that lock.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::profile::ProfileLock;

const FILE_NAME: &str = ".removed-by-user.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    packages: BTreeSet<String>,
}

fn record_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(FILE_NAME)
}

/// The recorded names; a missing record holds none.
///
/// # Errors
///
/// A record that cannot be read or parsed: taking it for an empty one
/// would add back every package the user removed.
pub fn removed_by_user(profile_dir: &Path) -> io::Result<BTreeSet<String>> {
    let bytes = match std::fs::read(record_path(profile_dir)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error),
    };
    serde_json::from_slice::<Record>(&bytes)
        .map(|record| record.packages)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Adds `packages` to the record.
///
/// # Errors
///
/// A record that cannot be read stays as it is: rewritten with `packages` alone,
/// it would let the auto-install add back every package removed before.
pub fn record_removed(
    _lock: &ProfileLock,
    profile_dir: &Path,
    packages: &[String],
) -> io::Result<()> {
    let mut removed = removed_by_user(profile_dir)?;
    removed.extend(packages.iter().cloned());
    write(profile_dir, removed)
}

/// Drops `packages` from the record, leaving it untouched when it holds none of them.
///
/// # Errors
///
/// A record that cannot be read stays as it is, so nothing removed is added back.
pub fn forget_removed(
    _lock: &ProfileLock,
    profile_dir: &Path,
    packages: &[String],
) -> io::Result<()> {
    let mut removed = removed_by_user(profile_dir)?;
    let before = removed.len();
    removed.retain(|name| !packages.contains(name));
    if removed.len() == before {
        return Ok(());
    }
    write(profile_dir, removed)
}

fn write(profile_dir: &Path, packages: BTreeSet<String>) -> io::Result<()> {
    let json =
        serde_json::to_vec_pretty(&Record { packages }).expect("BUG: a set of names serializes");
    let path = record_path(profile_dir);
    crate::fs_sync::write_atomically(&path, &path.with_extension("json.tmp"), &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn locked(profile_dir: &Path) -> ProfileLock {
        crate::profile::lock_profile(profile_dir)
            .await
            .expect("BUG: a fresh profile dir locks")
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[tokio::test]
    async fn a_recorded_removal_is_read_back() {
        let dir = tempfile::tempdir().expect("BUG: tempdir");
        let lock = locked(dir.path()).await;

        record_removed(&lock, dir.path(), &names(&["widget-a"])).expect("BUG: record");
        record_removed(&lock, dir.path(), &names(&["widget-b"])).expect("BUG: record");

        assert_eq!(
            removed_by_user(dir.path()).expect("BUG: the record reads"),
            BTreeSet::from(["widget-a".to_owned(), "widget-b".to_owned()])
        );
    }

    #[tokio::test]
    async fn a_forgotten_name_is_no_longer_recorded() {
        let dir = tempfile::tempdir().expect("BUG: tempdir");
        let lock = locked(dir.path()).await;
        record_removed(&lock, dir.path(), &names(&["widget-a", "widget-b"])).expect("BUG: record");

        forget_removed(&lock, dir.path(), &names(&["widget-a"])).expect("BUG: forget");

        assert_eq!(
            removed_by_user(dir.path()).expect("BUG: the record reads"),
            BTreeSet::from(["widget-b".to_owned()])
        );
    }

    #[test]
    fn a_missing_record_holds_nothing() {
        let dir = tempfile::tempdir().expect("BUG: tempdir");

        assert!(
            removed_by_user(dir.path())
                .expect("BUG: the record reads")
                .is_empty()
        );
    }

    #[test]
    fn an_unreadable_record_is_an_error() {
        let dir = tempfile::tempdir().expect("BUG: tempdir");
        std::fs::write(record_path(dir.path()), "not json").expect("BUG: write");

        assert!(removed_by_user(dir.path()).is_err());
    }

    #[tokio::test]
    async fn an_unreadable_record_is_kept_by_a_removal() {
        let dir = tempfile::tempdir().expect("BUG: tempdir");
        std::fs::write(record_path(dir.path()), "not json").expect("BUG: write");
        let lock = locked(dir.path()).await;

        let recorded = record_removed(&lock, dir.path(), &names(&["widget-a"]));

        assert_eq!(
            (
                recorded.is_err(),
                std::fs::read_to_string(record_path(dir.path())).expect("BUG: read"),
            ),
            (true, "not json".to_owned()),
            "the auto-install must keep refusing to read the record"
        );
    }
}
