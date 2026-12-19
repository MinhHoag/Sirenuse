//! `%LOCALAPPDATA%\Sirenuse` paths and atomic JSON persistence.

use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `%LOCALAPPDATA%\Sirenuse`, falling back to the temp dir when unset.
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Sirenuse")
}

/// Reads and parses a JSON file. Missing or malformed files yield `None`.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes JSON to a sibling temp file, then renames it over `path` so readers
/// never observe a half-written file.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
pub(crate) fn test_path(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!(
        "sirenuse-test-{}-{}-{name}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_roundtrip_creates_dirs_and_replaces() {
        let path = test_path("dir").join("nested").join("v.json");
        write_json_atomic(&path, &vec![1, 2, 3]).unwrap();
        write_json_atomic(&path, &vec![4]).unwrap();
        assert_eq!(read_json::<Vec<i32>>(&path), Some(vec![4]));
        assert!(!path.with_extension("json.tmp").exists());
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn missing_or_malformed_reads_none() {
        let path = test_path("bad.json");
        assert_eq!(read_json::<Vec<i32>>(&path), None);
        fs::write(&path, b"{not json").unwrap();
        assert_eq!(read_json::<Vec<i32>>(&path), None);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn data_dir_ends_with_app_name() {
        assert!(data_dir().ends_with("Sirenuse"));
    }
}
