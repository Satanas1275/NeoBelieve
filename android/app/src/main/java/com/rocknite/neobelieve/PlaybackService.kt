package com.rocknite.neobelieve

import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import java.io.File
import uniffi.neobelieve_ffi.NeoCore

private const val UA =
    "Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36 Chrome/124 Mobile Safari/537.36"
private const val REFILL_THRESHOLD = 3

/**
 * Lecture en arrière-plan : ExoPlayer + MediaSession (notif de lecture, écran de verrouillage,
 * boutons casque, et API média lisible par les autres apps).
 */
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var refilling = false

    @OptIn(UnstableApi::class)
    override fun onCreate() {
        super.onCreate()
        val core = (application as NeoApp).core

        val upstream = DefaultDataSource.Factory(
            this,
            DefaultHttpDataSource.Factory().setUserAgent(UA).setAllowCrossProtocolRedirects(true),
        )
        // appelé sur le thread de chargement d'ExoPlayer (pas le thread principal)
        val resolving = ResolvingDataSource.Factory(upstream) { spec -> resolve(core, spec) }

        val player = ExoPlayer.Builder(this)
            .setMediaSourceFactory(DefaultMediaSourceFactory(this).setDataSourceFactory(resolving))
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(C.USAGE_MEDIA)
                    .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                    .build(),
                true,
            )
            .setHandleAudioBecomingNoisy(true)
            .build()

        player.addListener(object : Player.Listener {
            override fun onMediaItemTransition(item: MediaItem?, reason: Int) {
                item ?: return
                scope.launch(Dispatchers.IO) { runCatching { core.pushRecent(item.toTrackDto()) } }
                refillIfNeeded(player, core)
            }
        })

        session = MediaSession.Builder(this, player)
            .setCallback(object : MediaSession.Callback {
                // les contrôleurs n'envoient que mediaId + métadonnées : on pose l'URI neo:<id>
                override fun onAddMediaItems(
                    mediaSession: MediaSession,
                    controller: MediaSession.ControllerInfo,
                    mediaItems: MutableList<MediaItem>,
                ): ListenableFuture<MutableList<MediaItem>> = Futures.immediateFuture(
                    mediaItems.map { it.buildUpon().setUri("neo:${it.mediaId}").build() }.toMutableList()
                )
            })
            .build()
    }

    /** neo:<id> -> fichier offline s'il existe, sinon URL de flux fraîche. */
    @OptIn(UnstableApi::class)
    private fun resolve(core: NeoCore, spec: DataSpec): DataSpec {
        if (spec.uri.scheme != "neo") return spec
        val id = spec.uri.schemeSpecificPart
        core.localPath(id)?.let { return spec.withUri(Uri.fromFile(File(it))) }
        // téléchargement en cache via le downloader officiel, puis lecture du fichier (évite les 403)
        runCatching { runBlocking { core.ensureLocal(id) } }.getOrNull()?.let {
            return spec.withUri(Uri.fromFile(File(it)))
        }
        val stream = runBlocking { core.stream(id, false) }
        // YouTube refuse (403) si le User-Agent n'est pas celui du client qui a produit l'URL
        return spec.withUri(Uri.parse(stream.url)).withAdditionalHeaders(
            mapOf(
                "User-Agent" to stream.userAgent,
                "Origin" to "https://www.youtube.com",
                "Referer" to "https://www.youtube.com/",
            )
        )
    }

    /** File auto façon YT Music : quand il reste peu de titres, on ajoute la radio du dernier. */
    private fun refillIfNeeded(player: ExoPlayer, core: NeoCore) {
        val count = player.mediaItemCount
        if (refilling || count == 0) return
        if (count - player.currentMediaItemIndex - 1 >= REFILL_THRESHOLD) return
        refilling = true
        val lastId = player.getMediaItemAt(count - 1).mediaId
        scope.launch {
            try {
                val more = runCatching { core.radio(lastId) }.getOrNull().orEmpty()
                val known = (0 until player.mediaItemCount).map { player.getMediaItemAt(it).mediaId }.toSet()
                player.addMediaItems(
                    more.filter { it.id !in known }
                        .map { it.toMediaItem() }
                        .map { it.buildUpon().setUri("neo:${it.mediaId}").build() }
                )
            } finally {
                refilling = false
            }
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    override fun onDestroy() {
        scope.cancel()
        session?.run {
            player.release()
            release()
        }
        session = null
        super.onDestroy()
    }
}
