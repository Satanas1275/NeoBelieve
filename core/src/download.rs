use std::path::Path;

use tokio::io::AsyncWriteExt;

use crate::{error::{Error, Result}, model::Stream};

/// Morceaux de ~9 Mo comme le downloader officiel de RustyPipe (évite le bridage).
const CHUNK: u64 = 9_000_000;

pub fn http_client() -> Result<reqwest::Client> {
    // pas d'UA par défaut : chaque requête met celui du client YouTube de l'URL
    Ok(reqwest::Client::builder().build()?)
}

/// Les URLs googlevideo acceptent `&range=a-b` (robuste) ; sinon header Range classique.
pub(crate) async fn get_range(c: &reqwest::Client, s: &Stream, from: u64, to: u64) -> Result<Vec<u8>> {
    let mut url = reqwest::Url::parse(&s.url).map_err(|e| Error::Net(e.to_string()))?;
    let gvideo = url.host_str().map_or(false, |h| h.ends_with(".googlevideo.com"))
        && url.path().ends_with("/videoplayback");
    let mut req;
    if gvideo {
        url.query_pairs_mut().append_pair("range", &format!("{from}-{to}"));
        req = c.get(url);
    } else {
        req = c.get(url).header("Range", format!("bytes={from}-{to}"));
    }
    req = req
        .header("User-Agent", &s.user_agent)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/");
    let r = req.send().await?;
    if !r.status().is_success() {
        let host = r.url().host_str().unwrap_or("?").to_owned();
        let ua: String = s.user_agent.chars().take(40).collect();
        eprintln!("[neobelieve] HTTP {} sur {host} (range {from}-{to}, UA \"{ua}…\")", r.status());
        return Err(Error::Net(format!("HTTP {} sur {host} (UA {ua}…)", r.status())));
    }
    Ok(r.bytes().await?.to_vec())
}

/// Télécharge par morceaux dans `dest` (écrit dans `dest.part` puis renomme).
pub async fn download_to(
    c: &reqwest::Client,
    s: &Stream,
    dest: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<()> {
    if let Some(p) = dest.parent() { tokio::fs::create_dir_all(p).await?; }
    let part = dest.with_extension("part");
    let mut f = tokio::fs::File::create(&part).await?;
    let mut pos = 0u64;
    while pos < s.size {
        let end = (pos + CHUNK - 1).min(s.size - 1);
        let data = get_range(c, s, pos, end).await?;
        f.write_all(&data).await?;
        pos = end + 1;
        on_progress(pos, s.size);
    }
    f.flush().await?;
    drop(f);
    tokio::fs::rename(&part, dest).await?;
    Ok(())
}

/// Télécharge tout en mémoire (lecture PC : le décodeur a besoin d'une source seekable).
pub async fn fetch_all(c: &reqwest::Client, s: &Stream) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(s.size as usize);
    let mut pos = 0u64;
    while pos < s.size {
        let end = (pos + CHUNK - 1).min(s.size - 1);
        out.extend(get_range(c, s, pos, end).await?);
        pos = end + 1;
    }
    Ok(out)
}

/// Vide les plus anciens fichiers du cache audio au-delà de `max_bytes`.
pub fn prune_cache(dir: &Path, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().ok(), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= max_bytes { break; }
        if std::fs::remove_file(&path).is_ok() { total -= len; }
    }
}
