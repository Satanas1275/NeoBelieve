use std::path::Path;

use tokio::io::AsyncWriteExt;

use crate::{error::{Error, Result}, model::Stream};

/// Taille des morceaux : YouTube bride les téléchargements d'un seul bloc.
const CHUNK: u64 = 1 << 20;

pub fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36 Chrome/124 Mobile Safari/537.36")
        .build()?)
}

async fn get_range(c: &reqwest::Client, url: &str, from: u64, to: u64) -> Result<Vec<u8>> {
    let r = c.get(url).header("Range", format!("bytes={from}-{to}")).send().await?;
    if !r.status().is_success() {
        return Err(Error::Net(format!("HTTP {}", r.status())));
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
        let data = get_range(c, &s.url, pos, end).await?;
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
        out.extend(get_range(c, &s.url, pos, end).await?);
        pos = end + 1;
    }
    Ok(out)
}
