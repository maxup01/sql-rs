use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

// Counts directories created by this test binary, so two directories never share a path,
// even when tests running in parallel pass the same name
static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

// Temporary directory removed when dropped, so a failing test doesn't leave files behind.
// The name only makes the path readable, e.g. "sql-rs-1234-7-open_empty"
pub struct TestDir(PathBuf);

impl TestDir {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sql-rs-{}-{}-{name}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();

        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    // Creates an empty file for reading and writing, or empties it if it exists
    pub fn create_file(&self, name: &str) -> File {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(self.0.join(name))
            .unwrap()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_creates_empty_directory() {
        let dir = TestDir::new("creates");

        assert!(dir.path().is_dir());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn same_name_gives_different_directories() {
        let first = TestDir::new("same");
        let second = TestDir::new("same");

        assert_ne!(first.path(), second.path());
    }

    #[test]
    fn drop_removes_directory_with_its_files() {
        let dir = TestDir::new("drop");
        let path = dir.path().to_path_buf();
        dir.create_file("file");
        std::fs::create_dir(path.join("nested")).unwrap();

        drop(dir);

        assert!(!path.exists());
    }

    #[test]
    fn create_file_empties_existing_file() {
        let dir = TestDir::new("create_file");
        std::fs::write(dir.path().join("file"), b"old").unwrap();

        let file = dir.create_file("file");

        assert_eq!(file.metadata().unwrap().len(), 0);
    }
}
