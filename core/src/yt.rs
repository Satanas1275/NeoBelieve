use std::{
    collections::HashMap,
    path::{Path, PathBuf},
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

/// Clients de secours dont les URLs sont *censées* être en clair. En pratique Android
/// renvoie maintenant un `signatureCipher` (déobfuscateur HS) et iOS limite le
/// téléchargement à 1 Mo sans PO token ; ils ne servent que si VisionOS échoue.
const PLAIN_CLIENTS: [ClientType; 2] = [ClientType::Android, ClientType::Ios];

/// Client VisionOS : flux audio en clair, URL complète, ni `signatureCipher` ni `pot`.
/// C'est le client « sans JS » de yt-dlp, et le seul qui télécharge les pistes
/// entières sans PO token.
const VISIONOS_CLIENT: &str = "VISIONOS";
const VISIONOS_VERSION: &str = "1.02";
const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
/// Clé publique de l'API InnerTube (la même que le player web / yt-dlp).
const INNERTUBE_KEY: &str = "AIzaSyAO_FJ2SlqU8Q4STEHLGCilw_Y9_11qcW8";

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
        let rp = b.build()?;
        Ok(Self { rp, cache: Mutex::new(HashMap::new()), http: crate::download::http_client()? })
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
    /// Utilise l'URL de flux vérifiée par [`Music::stream`] puis un téléchargement par
    /// morceaux. On n'utilise pas `rustypipe-downloader` : il refait sa propre requête
    /// player et retombe sur le déobfuscateur JS, qui casse dès que YouTube change son
    /// player.
    pub async fn download_audio(&self, video_id: &str, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Ok(());
        }
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        let s = self.stream(video_id, AudioPref::M4a).await?;
        if s.size < 2 {
            return Err(Error::Yt("flux en direct : téléchargement impossible".into()));
        }
        crate::download::download_to(&self.http, &s, dest, |_, _| {}).await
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

        // VisionOS d'abord : c'est le seul client qui sert le fichier entier sans PO token.
        let mut last = match self.visionos_stream(video_id, pref).await {
            Ok(s) => match crate::download::get_range(&self.http, &s, 0, 1).await {
                Ok(_) => {
                    let ttl = Duration::from_secs(u64::from(s.expires_in_secs).saturating_sub(120));
                    self.cache.lock().unwrap().insert(key, (s.clone(), Instant::now() + ttl));
                    return Ok(s);
                }
                Err(e) => {
                    tracing::warn!("flux VisionOS refusé ({e}), clients de secours");
                    e
                }
            },
            Err(e) => {
                tracing::warn!("VisionOS : {e}");
                e
            }
        };
        // Secours : Android/iOS puis l'ordre par défaut de RustyPipe.
        let mut order = PLAIN_CLIENTS.to_vec();
        for ct in self.rp.query().player_client_order() {
            if !order.contains(ct) {
                order.push(*ct);
            }
        }
        for ct in order {
            let stream = match self.stream_from(video_id, pref, ct).await {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("client {ct:?} : {e}");
                    last = e;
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
                    last = e;
                }
            }
        }
        Err(last)
    }

    /// Interroge le client VisionOS et renvoie l'URL audio à télécharger.
    async fn visionos_stream(&self, video_id: &str, pref: AudioPref) -> Result<Stream> {
        let visitor_data = self.rp.query().get_visitor_data(false).await.unwrap_or_default();
        let body = serde_json::json!({
            "context": {"client": {
                "clientName": VISIONOS_CLIENT,
                "clientVersion": VISIONOS_VERSION,
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice17,1",
                "userAgent": VISIONOS_UA,
                "osName": "visionOS",
                "osVersion": "26.5.23O471",
                "hl": "en",
                "gl": "US",
                "visitorData": visitor_data,
            }},
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let text = self
            .http
            .post(format!(
                "https://www.youtube.com/youtubei/v1/player?key={INNERTUBE_KEY}&prettyPrint=false"
            ))
            .header("Content-Type", "application/json")
            .header("User-Agent", VISIONOS_UA)
            .header("X-YouTube-Client-Name", "101")
            .header("X-YouTube-Client-Version", VISIONOS_VERSION)
            .header("Origin", "https://www.youtube.com")
            .body(serde_json::to_string(&body)?)
            .send()
            .await?
            .text()
            .await?;
        let j: serde_json::Value = serde_json::from_str(&text)?;

        let status = j["playabilityStatus"]["status"].as_str().unwrap_or("");
        if status != "OK" {
            let reason = j["playabilityStatus"]["reason"].as_str().unwrap_or(status);
            return Err(Error::Yt(format!("VisionOS : {reason}")));
        }

        // Formats audio avec URL directe (pas de signatureCipher).
        let formats: Vec<(String, String, u32, Option<u64>)> = j["streamingData"]["adaptiveFormats"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| {
                let mime = f["mimeType"].as_str()?;
                if !mime.starts_with("audio/") {
                    return None;
                }
                let url = f["url"].as_str()?;
                let size = f["contentLength"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| f["contentLength"].as_u64());
                let bitrate = f["bitrate"].as_u64().unwrap_or(0) as u32;
                Some((url.to_owned(), mime.to_owned(), bitrate, size))
            })
            .collect();

        let m4a = pref == AudioPref::M4a && formats.iter().any(|f| f.1.starts_with("audio/mp4"));
        let best = formats
            .iter()
            .filter(|f| !m4a || f.1.starts_with("audio/mp4"))
            .max_by_key(|f| f.2)
            .ok_or_else(|| Error::Yt("aucun flux audio disponible".into()))?;

        // Certaines vidéos n'ont pas de `contentLength` : on récupère la taille via `clen`
        // ou une requête de 1 octet (l'en-tête `Content-Range` donne le total).
        let mut size = best.3.unwrap_or(0);
        if size < 2 {
            // Direct : taille inconnue (`Content-Range: .../*`), la lecture reste possible.
            size = self.audio_size(&best.0).await.unwrap_or(0);
        }

        // `expire` (epoch) est dans l'URL : on garde une marge de sécurité.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let expires_in_secs = reqwest::Url::parse(&best.0)
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "expire")
                    .and_then(|(_, v)| v.parse::<i64>().ok())
            })
            .map(|exp| (exp - now).clamp(60, 6 * 3600) as u32)
            .unwrap_or(3600);

        Ok(Stream {
            is_m4a: best.1.starts_with("audio/mp4"),
            url: best.0.clone(),
            mime: best.1.clone(),
            bitrate: best.2,
            size,
            loudness_db: j["playerConfig"]["audioConfig"]["loudnessDb"]
                .as_f64()
                .map(|v| v as f32),
            expires_in_secs,
            user_agent: VISIONOS_UA.to_owned(),
        })
    }

    /// Taille d'un flux : paramètre `clen` de l'URL, sinon `Content-Range` d'une requête 1 octet.
    async fn audio_size(&self, url: &str) -> Option<u64> {
        if let Ok(u) = reqwest::Url::parse(url) {
            if let Some((_, v)) = u.query_pairs().find(|(k, _)| k == "clen") {
                if let Ok(n) = v.parse::<u64>() {
                    if n > 1 {
                        return Some(n);
                    }
                }
            }
        }
        let r = self
            .http
            .get(url)
            .header("User-Agent", VISIONOS_UA)
            .header("Range", "bytes=0-0")
            .send()
            .await
            .ok()?;
        let range = r.headers().get("content-range")?.to_str().ok()?;
        range.rsplit('/').next()?.parse::<u64>().ok().filter(|n| *n > 1)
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
