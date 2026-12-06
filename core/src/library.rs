use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{error::Result, model::Track};

const MAX_RECENTS: usize = 50;

/// Bibliothèque locale : récemment écoutés, favoris, titres téléchargés (JSON).
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Library {
    pub recents: Vec<Track>,
    pub liked: Vec<Track>,
    pub downloads: Vec<Track>,
    #[serde(skip)]
    path: PathBuf,
}

impl Library {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut lib: Library = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Library::default(),
        };
        lib.path = path;
        Ok(lib)
    }

    pub fn save(&self) -> Result<()> {
        if let Some(p) = self.path.parent() { std::fs::create_dir_all(p)?; }
        std::fs::write(&self.path, serde_json::to_vec(self)?)?;
        Ok(())
    }

    pub fn push_recent(&mut self, t: Track) {
        self.recents.retain(|x| x.id != t.id);
        self.recents.insert(0, t);
        self.recents.truncate(MAX_RECENTS);
    }

    pub fn toggle_like(&mut self, t: &Track) -> bool {
        if let Some(i) = self.liked.iter().position(|x| x.id == t.id) {
            self.liked.remove(i);
            false
        } else {
            self.liked.insert(0, t.clone());
            true
        }
    }

    pub fn is_liked(&self, id: &str) -> bool { self.liked.iter().any(|x| x.id == id) }
    pub fn is_downloaded(&self, id: &str) -> bool { self.downloads.iter().any(|x| x.id == id) }

    pub fn add_download(&mut self, t: Track) {
        if !self.is_downloaded(&t.id) { self.downloads.insert(0, t); }
    }
}
