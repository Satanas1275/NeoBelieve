//! Bindings UniFFI (Kotlin) vers neobelieve-core.
//! Kotlin garde la file dans ExoPlayer ; Rust fournit recherche, URLs de flux,
//! radio (file auto), paroles, téléchargement offline et bibliothèque.
use std::{path::PathBuf, sync::{Arc, Mutex}};

use neobelieve_core::{download, AudioPref, Library, Music, Track};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum NeoError {
    #[error("{msg}")]
    Failed { msg: String },
}

impl From<neobelieve_core::Error> for NeoError {
    fn from(e: neobelieve_core::Error) -> Self { NeoError::Failed { msg: e.to_string() } }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TrackDto {
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    pub cover_url: Option<String>,
}

impl From<Track> for TrackDto {
    fn from(t: Track) -> Self {
        Self { id: t.id, title: t.title, artists: t.artists, album: t.album, duration_secs: t.duration_secs, cover_url: t.cover_url }
    }
}
impl From<TrackDto> for Track {
    fn from(t: TrackDto) -> Self {
        Self { id: t.id, title: t.title, artists: t.artists, album: t.album, duration_secs: t.duration_secs, cover_url: t.cover_url }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct StreamDto {
    pub url: String,
    pub mime: String,
    pub bitrate: u32,
    pub size: u64,
    /// Gain 0-1 de normalisation de volume (à passer à `player.volume`).
    pub gain: f32,
    pub expires_in_secs: u32,
    /// À envoyer en header User-Agent avec l'URL, sinon YouTube répond 403.
    pub user_agent: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct LibrarySummary {
    pub recents: Vec<TrackDto>,
    pub liked: Vec<TrackDto>,
    pub downloads: Vec<TrackDto>,
}

#[derive(uniffi::Object)]
pub struct NeoCore {
    music: Music,
    lib: Mutex<Library>,
    data_dir: PathBuf,
}

#[uniffi::export]
impl NeoCore {
    /// `data_dir` = `context.filesDir` côté Android.
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Result<Arc<Self>, NeoError> {
        let data_dir = PathBuf::from(data_dir);
        let music = Music::new(Some(data_dir.join("rustypipe")))?;
        let lib = Library::load(data_dir.join("library.json"))?;
        Ok(Arc::new(Self { music, lib: Mutex::new(lib), data_dir }))
    }

    pub fn library(&self) -> LibrarySummary {
        let l = self.lib.lock().unwrap();
        let conv = |v: &Vec<Track>| v.iter().cloned().map(TrackDto::from).collect();
        LibrarySummary { recents: conv(&l.recents), liked: conv(&l.liked), downloads: conv(&l.downloads) }
    }

    pub fn push_recent(&self, t: TrackDto) -> Result<(), NeoError> {
        let mut l = self.lib.lock().unwrap();
        l.push_recent(t.into());
        Ok(l.save()?)
    }

    /// Renvoie `true` si le titre est maintenant aimé.
    pub fn toggle_like(&self, t: TrackDto) -> Result<bool, NeoError> {
        let mut l = self.lib.lock().unwrap();
        let liked = l.toggle_like(&t.into());
        l.save()?;
        Ok(liked)
    }

    pub fn is_liked(&self, id: String) -> bool { self.lib.lock().unwrap().is_liked(&id) }

    /// Chemin du fichier offline s'il existe (à donner à ExoPlayer à la place de l'URL).
    pub fn local_path(&self, id: String) -> Option<String> {
        let p = self.track_path(&id);
        p.exists().then(|| p.to_string_lossy().into_owned())
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl NeoCore {
    pub async fn search(&self, query: String) -> Result<Vec<TrackDto>, NeoError> {
        Ok(self.music.search(&query).await?.into_iter().map(Into::into).collect())
    }

    /// Radio à partir d'un titre : à appeler quand il reste peu de titres dans la file.
    pub async fn radio(&self, id: String) -> Result<Vec<TrackDto>, NeoError> {
        Ok(self.music.radio(&id).await?.into_iter().map(Into::into).collect())
    }

    pub async fn lyrics(&self, id: String) -> Result<Option<String>, NeoError> {
        Ok(self.music.lyrics(&id).await?)
    }

    /// URL directe pour ExoPlayer. `prefer_m4a = false` => meilleur bitrate (Opus), ExoPlayer le lit.
    pub async fn stream(&self, id: String, prefer_m4a: bool) -> Result<StreamDto, NeoError> {
        let pref = if prefer_m4a { AudioPref::M4a } else { AudioPref::Best };
        let s = self.music.stream(&id, pref).await?;
        let gain = s.loudness_db.map_or(1.0, |db| 10f32.powf(-db / 20.0)).min(1.0);
        Ok(StreamDto { url: s.url, mime: s.mime, bitrate: s.bitrate, size: s.size, gain, expires_in_secs: s.expires_in_secs, user_agent: s.user_agent })
    }

    /// Télécharge pour l'écoute offline, puis l'ajoute à la bibliothèque.
    pub async fn download(&self, t: TrackDto) -> Result<String, NeoError> {
        let dest = self.track_path(&t.id);
        self.music.download_audio(&t.id, &dest).await?;
        let mut l = self.lib.lock().unwrap();
        l.add_download(t.into());
        l.save()?;
        Ok(dest.to_string_lossy().into_owned())
    }

    /// Télécharge le titre dans le cache (si besoin) et renvoie le chemin du fichier à lire.
    /// Plus fiable que l'URL directe : YouTube refuse souvent (403) les requêtes d'ExoPlayer.
    pub async fn ensure_local(&self, id: String) -> Result<String, NeoError> {
        if let Some(p) = self.local_path(id.clone()) {
            return Ok(p);
        }
        let dir = self.data_dir.join("cache");
        download::prune_cache(&dir, 500_000_000);
        let dest = dir.join(format!("{id}.m4a"));
        self.music.download_audio(&id, &dest).await?;
        Ok(dest.to_string_lossy().into_owned())
    }
}

impl NeoCore {
    fn track_path(&self, id: &str) -> PathBuf { self.data_dir.join("downloads").join(format!("{id}.m4a")) }
}
