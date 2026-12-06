package com.rocknite.neobelieve

import android.app.Application
import android.content.ComponentName
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import kotlinx.coroutines.launch
import uniffi.neobelieve_ffi.TrackDto

class PlayerVm(app: Application) : AndroidViewModel(app) {
    private val core = (app as NeoApp).core
    private var controller: MediaController? = null

    var results by mutableStateOf<List<TrackDto>>(emptyList())
        private set
    var library by mutableStateOf(core.library())
        private set
    var queue by mutableStateOf<List<MediaItem>>(emptyList())
        private set
    var queueIndex by mutableStateOf(0)
        private set
    var loading by mutableStateOf(false)
        private set
    var message by mutableStateOf<String?>(null)
        private set
    var isPlaying by mutableStateOf(false)
        private set
    var current by mutableStateOf<MediaItem?>(null)
        private set
    var lyrics by mutableStateOf<String?>(null)
        private set

    init {
        val token = SessionToken(app, ComponentName(app, PlaybackService::class.java))
        val future = MediaController.Builder(app, token).buildAsync()
        future.addListener({
            val c = future.get()
            controller = c
            c.addListener(object : Player.Listener {
                override fun onEvents(player: Player, events: Player.Events) {
                    isPlaying = player.isPlaying
                    current = player.currentMediaItem
                    queue = (0 until player.mediaItemCount).map { player.getMediaItemAt(it) }
                    queueIndex = player.currentMediaItemIndex
                    library = core.library()
                }
            })
        }, ContextCompat.getMainExecutor(app))
    }

    fun search(q: String) {
        if (q.isBlank()) return
        loading = true
        message = null
        viewModelScope.launch {
            try { results = core.search(q) } catch (e: Exception) { message = e.message }
            loading = false
        }
    }

    fun play(list: List<TrackDto>, index: Int) {
        val c = controller ?: return
        c.setMediaItems(list.map { it.toMediaItem() }, index, 0L)
        c.prepare()
        c.play()
    }

    fun playNext(t: TrackDto) {
        val c = controller ?: return
        c.addMediaItem(c.currentMediaItemIndex + 1, t.toMediaItem())
    }

    fun jump(i: Int) { controller?.seekTo(i, 0L); controller?.play() }
    fun togglePlay() { controller?.let { if (it.isPlaying) it.pause() else it.play() } }
    fun next() { controller?.seekToNextMediaItem() }
    fun prev() { controller?.seekToPrevious() }
    fun seek(ms: Long) { controller?.seekTo(ms) }
    fun position(): Long = controller?.currentPosition ?: 0L
    fun duration(): Long = controller?.duration?.takeIf { it > 0 } ?: 0L

    fun toggleLike(t: TrackDto) { core.toggleLike(t); library = core.library() }
    fun isLiked(id: String) = core.isLiked(id)
    fun isDownloaded(id: String) = library.downloads.any { it.id == id }

    fun download(t: TrackDto) {
        message = "Téléchargement : ${t.title}"
        viewModelScope.launch {
            message = try {
                core.download(t)
                library = core.library()
                "Téléchargé : ${t.title}"
            } catch (e: Exception) {
                e.message
            }
        }
    }

    fun loadLyrics(id: String) {
        lyrics = null
        viewModelScope.launch {
            lyrics = try { core.lyrics(id) ?: "Pas de paroles pour ce titre." } catch (e: Exception) { e.message }
        }
    }

    override fun onCleared() { controller?.release() }
}
