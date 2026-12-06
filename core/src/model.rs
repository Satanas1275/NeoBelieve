use rustypipe::model::TrackItem;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    pub cover_url: Option<String>,
}

impl Track {
    pub fn artist_line(&self) -> String { self.artists.join(", ") }
}

impl From<&TrackItem> for Track {
    fn from(t: &TrackItem) -> Self {
        // plus grande vignette dispo
        let cover_url = t.cover.iter().max_by_key(|c| c.width).map(|c| c.url.clone());
        Track {
            id: t.id.clone(),
            title: t.name.clone(),
            artists: t.artists.iter().map(|a| a.name.clone()).collect(),
            album: t.album.as_ref().map(|a| a.name.clone()),
            duration_secs: t.duration,
            cover_url,
        }
    }
}

/// Format audio préféré.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioPref {
    /// AAC/m4a : lisible partout (symphonia sur PC, ExoPlayer sur Android).
    M4a,
    /// Meilleur bitrate, souvent Opus/webm (ExoPlayer le lit, pas symphonia).
    Best,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub url: String,
    pub mime: String,
    pub bitrate: u32,
    pub size: u64,
    pub is_m4a: bool,
    /// Pour normaliser le volume : gain = 10^(-loudness_db/20)
    pub loudness_db: Option<f32>,
    pub expires_in_secs: u32,
    /// User-Agent du client YouTube qui a généré l'URL : OBLIGATOIRE pour la télécharger (sinon 403).
    pub user_agent: String,
}

impl Stream {
    pub fn extension(&self) -> &'static str { if self.is_m4a { "m4a" } else { "webm" } }
}
