# NeoBelieve

Appli de musique en streaming **gratuite, sans pub, sans clé API**, via YouTube Music.
Un seul cœur en **Rust** partagé entre le **PC** et **Android**.

```
core/      Rust pur : recherche, flux audio, radio (file auto), paroles, offline, bibliothèque
pc/        Appli PC : egui + rodio (lecture AAC/m4a via symphonia)
ffi/       Bindings UniFFI -> Kotlin (cdylib pour Android)
android/   Appli Android : Jetpack Compose + Media3 (ExoPlayer, MediaSession, notif de lecture)
```

## Fonctionnalités

- Recherche de titres YT Music, lecture en streaming (aucun fichier local requis)
- File de lecture automatique façon YT Music (radio du dernier titre quand il reste < 3 titres)
- « Lire ensuite », favoris, récemment écoutés, téléchargement pour l'écoute offline
- Paroles quand YT Music en fournit
- Normalisation de volume (PC)
- Thème clair et sombre, couleurs turquoise
- Android : service de lecture en arrière-plan, notif média, boutons casque / écran de verrouillage

À venir : compte rocknite-studio, remote, bouton de partage, API simple pour les autres apps,
capsule Live Update Android 16.

## Lancer le PC

```bash
# Linux : sudo apt install libasound2-dev pkg-config
cargo run --release -p neobelieve-pc
```

## Compiler Android

Pré-requis : Android Studio (SDK + NDK), `rustup target add aarch64-linux-android armv7-linux-androideabi`,
`cargo install cargo-ndk`, variable `ANDROID_NDK_HOME`.

```bash
./scripts/build-android.sh   # .so Rust + bindings Kotlin (générés dans android/app/src/main/java/uniffi)
# puis ouvrir android/ dans Android Studio et lancer
```

## Comment ça marche

Il n'y a pas d'API officielle YT Music : le cœur utilise l'API interne (InnerTube) via la crate
[`rustypipe`](https://crates.io/crates/rustypipe) pour la recherche, les radios et les paroles, et
interroge directement le client **VisionOS** pour les flux audio. Ses URLs sont en clair : aucune
déobfuscation JavaScript ni PO token n'est nécessaire (les clients Android/iOS renvoient désormais
des signatures chiffrées ou des flux limités à 1 Mo).
Sur Android, les titres de la file sont des `MediaItem` d'URI `neo:<id>` ; ExoPlayer demande au cœur
Rust l'URL fraîche (ou le fichier offline) au moment de la lecture, donc les URLs expirées ne posent pas problème.

> ⚠️ Ça va à l'encontre des CGU de YouTube. Projet perso / éducatif ; YouTube change souvent ses
> internes, donc `cargo update -p rustypipe` régulièrement en cas de casse.

## État

Le cœur Rust, l'appli PC et les bindings compilent ; les tests de la file passent.
L'appli Android et le réseau réel YT Music n'ont pas encore été testés sur appareil.

## Licence

CC BY-NC-SA 4.0 — voir [LICENSE.md](LICENSE.md).
