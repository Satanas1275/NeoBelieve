package com.rocknite.neobelieve

import android.app.Application
import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.util.UnstableApi
import uniffi.neobelieve_ffi.NeoCore
import uniffi.neobelieve_ffi.TrackDto

class NeoApp : Application() {
    /** Coeur Rust partagé (recherche, flux YT Music, bibliothèque, offline). */
    lateinit var core: NeoCore
        private set

    override fun onCreate() {
        super.onCreate()
        core = NeoCore(filesDir.absolutePath)
    }
}

/** L'URI `neo:<id>` est résolue en vraie URL au moment de la lecture (voir PlaybackService). */
@OptIn(UnstableApi::class)
fun TrackDto.toMediaItem(): MediaItem =
    MediaItem.Builder()
        .setMediaId(id)
        .setUri("neo:$id")
        .setMediaMetadata(
            MediaMetadata.Builder()
                .setTitle(title)
                .setArtist(artists.joinToString(", "))
                .setAlbumTitle(album)
                .setArtworkUri(coverUrl?.let(Uri::parse))
                .setDurationMs(durationSecs?.let { it.toLong() * 1000L })
                .build()
        )
        .build()

@OptIn(UnstableApi::class)
fun MediaItem.toTrackDto(): TrackDto =
    TrackDto(
        id = mediaId,
        title = mediaMetadata.title?.toString().orEmpty(),
        artists = mediaMetadata.artist?.toString()?.split(", ") ?: emptyList(),
        album = mediaMetadata.albumTitle?.toString(),
        durationSecs = mediaMetadata.durationMs?.let { (it / 1000).toUInt() },
        coverUrl = mediaMetadata.artworkUri?.toString(),
    )
