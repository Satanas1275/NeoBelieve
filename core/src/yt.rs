use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use rustypipe::{
    client::{ClientType, RustyPipe},
    model::AudioFormat,
    param::StreamFilter,
};
use rustypipe_downloader::Downloader;

use crate::{
    error::{Error, Result},
    model::{AudioPref, Stream, Track},
};

/// Client YouTube Music sans clé API (API interne InnerTube via RustyPipe).
pub struct Music {
    rp: RustyPipe,
    cache: Mutex<HashMap<(String, AudioPref), (Stream, Instant)>>,
    http: reqwest::Client,
    dl: Downloader,
}

impl Music {
    /// `storage_dir` : dossier où RustyPipe garde son cache (visitorData, JS déchiffrement…).
    pub fn new(storage_dir: Option<PathBuf>) -> Result<Self> {
        let b = RustyPipe::builder();
        let b = match storage_dir {
            Some(d) => {
                let _ = std::fs::create_dir_all(&d); // sinon RustyPipe ne peut pas écrire son cache
                b.storage_dir(d)
            }
            None => b.no_storage(),
        };
        let rp = b.build()?;
        // téléchargeur officiel de RustyPipe : bon client, bon User-Agent, chunking, retries
        let dl = Downloader::builder()
            .rustypipe(&rp)
            .stream_filter(StreamFilter::new().no_video().audio_formats(vec![AudioFormat::M4a]))
            .build();
        Ok(Self { rp, cache: Mutex::new(HashMap::new()), http: crate::download::http_client()?, dl })
    }

    pub async fn search(&self, query: &str) -> Result<Vec<Track>> {
        let res = self.rp.query().music_search_tracks(query).await?;
        Ok(res.items.items.iter().map(Track::from).collect())
    }

    /// Radio façon YT Music à partir d'un titre (sert à la file auto).
    pub async fn radio(&self, video_id: &str) -> Result<Vec<Track>> {
        let r = self.rp.query().music_radio_track(video_id).await?;
        Ok(r.items.iter().map(Track::from).collect())
    }

    pub async fn lyrics(&self, video_id: &str) -> Result<Option<String>> {
        let q = self.rp.query();
        let details = q.music_details(video_id).await?;
        match details.lyrics_id {
            Some(id) => Ok(Some(q.music_lyrics(id).await?.body)),
            None => Ok(None),
        }
    }

    /// Télécharge l'audio (m4a) d'un titre dans `dest`. Ne fait rien si le fichier existe déjà.
    ///
    /// 1. `yt-dlp` s'il est installé (le plus à jour face aux changements de YouTube ;
    ///    binaire personnalisable via `NEOBELIEVE_YTDLP`),
    /// 2. sinon / en cas d'échec, le downloader de RustyPipe.
    pub async fn download_audio(&self, video_id: &str, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Ok(());
        }
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }

        let ytdlp_err = match ytdlp_download(video_id, dest).await {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        tracing::warn!("yt-dlp : {ytdlp_err} ; repli sur RustyPipe");

        match self.dl.id(video_id).to_file(dest).download().await {
            Ok(_) => Ok(()),
            Err(e) => Err(Error::Net(format!("yt-dlp : {ytdlp_err} | rustypipe : {e}"))),
        }
    }

    /// URL audio directe, vérifiée (requête de 2 octets) et mise en cache jusqu'à expiration.
    /// Si YouTube refuse l'URL d'un client (403, PO token exigé…), on essaie le client suivant.
    pub async fn stream(&self, video_id: &str, pref: AudioPref) -> Result<Stream> {
        let key = (video_id.to_owned(), pref);
        if let Some((s, until)) = self.cache.lock().unwrap().get(&key) {
            if Instant::now() < *until {
                return Ok(s.clone());
            }
        }

        let mut last: Option<Error> = None;
        let order: Vec<ClientType> = self.rp.query().player_client_order().to_vec();
        for ct in order {
            let stream = match self.stream_from(video_id, pref, ct).await {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("client {ct:?} : {e}");
                    last = Some(e);
                    continue;
                }
            };
            match crate::download::get_range(&self.http, &stream, 0, 1).await {
                Ok(_) => {
                    let ttl = Duration::from_secs(u64::from(stream.expires_in_secs).saturating_sub(120));
                    self.cache.lock().unwrap().insert(key, (stream.clone(), Instant::now() + ttl));
                    return Ok(stream);
                }
                Err(e) => {
                    tracing::warn!("flux {ct:?} refusé ({e}), client suivant");
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| Error::Yt("aucun client YouTube disponible".into())))
    }

    async fn stream_from(&self, video_id: &str, pref: AudioPref, ct: ClientType) -> Result<Stream> {
        let q = self.rp.query();
        let player = q.player_from_client(video_id, ct).await?;
        let user_agent = q.user_agent(player.client_type).into_owned();
        let expires = player.expires_in_seconds;
        let mut streams = player.audio_streams;
        if pref == AudioPref::M4a && streams.iter().any(|s| s.format == AudioFormat::M4a) {
            streams.retain(|s| s.format == AudioFormat::M4a);
        }
        let best = streams
            .into_iter()
            .max_by_key(|s| s.bitrate)
            .ok_or_else(|| Error::Yt("aucun flux audio disponible".into()))?;
        Ok(Stream {
            is_m4a: best.format == AudioFormat::M4a,
            url: best.url,
            mime: best.mime,
            bitrate: best.bitrate,
            size: best.size,
            loudness_db: best.loudness_db,
            expires_in_secs: expires,
            user_agent,
        })
    }
}

/// Télécharge l'audio m4a avec yt-dlp (écrit dans un fichier temporaire puis renomme).
async fn ytdlp_download(video_id: &str, dest: &Path) -> Result<()> {
    let bin = std::env::var("NEOBELIEVE_YTDLP").unwrap_or_else(|_| "yt-dlp".into());
    let tmp = dest.with_extension("dl");
    let _ = std::fs::remove_file(&tmp);

    let out = tokio::process::Command::new(&bin)
        .args(["-f", "ba[ext=m4a]/ba[acodec^=mp4a]", "--no-playlist", "--no-warnings", "--no-part", "-q", "-o"])
        .arg(&tmp)
        .arg(format!("https://music.youtube.com/watch?v={video_id}"))
        .output()
        .await
        .map_err(|e| Error::Other(format!("{bin} introuvable ou impossible à lancer ({e})")))?;

    if !out.status.success() || !tmp.exists() {
        let _ = std::fs::remove_file(&tmp);
        let err = String::from_utf8_lossy(&out.stderr);
        let last: Vec<&str> = err.lines().rev().take(3).collect();
        let msg = last.into_iter().rev().collect::<Vec<_>>().join(" / ");
        return Err(Error::Other(format!("{bin} a échoué : {msg}")));
    }
    std::fs::rename(&tmp, dest)?;
    Ok(())
}
