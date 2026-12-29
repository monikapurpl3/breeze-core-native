//! For tests: a folder that goes away again.

use std::path::{Path, PathBuf};

pub struct Folder(PathBuf);

impl Default for Folder {
    fn default() -> Folder {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).unwrap();
        let p = std::env::temp_dir().join(format!("breeze-core-test-{}", breeze_login::hex(&b)));
        std::fs::create_dir(&p).unwrap();
        Folder(p)
    }
}

impl Folder {
    pub fn new() -> Folder {
        Folder::default()
    }
}

impl std::ops::Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
