use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use rustypipe::{
    client::{ClientType, RustyPipe},
    model::AudioFormat,
};

use crate::{
    error::{Error, Result},
    model::{AudioPref, Stream, Track},
};

/// Client YouTube Music sans clé API (API interne InnerTube via RustyPipe).
pub struct Music {
    rp: RustyPipe,
    cache: Mutex<HashMap<(String, AudioPref), (Stream, Instant)>>,
    http: reqwest::Client,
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
        Ok(Self { rp: b.build()?, cache: Mutex::new(HashMap::new()), http: crate::download::http_client()? })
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
