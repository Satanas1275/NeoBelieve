package com.rocknite.neobelieve

import android.Manifest
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.neobelieve_ffi.TrackDto

private val TealLight = lightColorScheme(primary = Color(0xFF1C7C7B), onPrimary = Color.White)
private val TealDark = darkColorScheme(primary = Color(0xFF3FC8C4), onPrimary = Color(0xFF00201F))

class MainActivity : ComponentActivity() {
    private val vm: PlayerVm by viewModels()

    private val notifPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= 33) notifPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        setContent {
            MaterialTheme(colorScheme = if (isSystemInDarkTheme()) TealDark else TealLight) {
                Surface(Modifier.fillMaxSize()) { NeoUi(vm) }
            }
        }
    }
}

private enum class Screen(val label: String) { Search("Recherche"), Library("Bibliothèque"), Queue("File") }

@Composable
private fun NeoUi(vm: PlayerVm) {
    var screen by remember { mutableStateOf(Screen.Search) }
    var showLyrics by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().systemBarsPadding()) {
        TabRow(selectedTabIndex = screen.ordinal) {
            Screen.entries.forEach { s ->
                Tab(selected = screen == s, onClick = { screen = s; showLyrics = false }, text = { Text(s.label) })
            }
        }
        vm.message?.let { Text(it, Modifier.padding(8.dp), style = MaterialTheme.typography.bodySmall) }

        Box(Modifier.weight(1f)) {
            if (showLyrics) {
                Lyrics(vm)
            } else when (screen) {
                Screen.Search -> SearchTab(vm)
                Screen.Library -> LibraryTab(vm)
                Screen.Queue -> QueueTab(vm)
            }
        }
        PlayerBar(vm, onLyrics = {
            showLyrics = !showLyrics
            if (showLyrics) vm.current?.let { vm.loadLyrics(it.mediaId) }
        })
    }
}

@Composable
private fun TrackRow(vm: PlayerVm, list: List<TrackDto>, i: Int) {
    val t = list[i]
    Row(
        Modifier.fillMaxWidth().clickable { vm.play(list, i) }.padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(t.title, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(t.artists.joinToString(", "), style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        TextButton(onClick = { vm.playNext(t) }) { Text("+") }
        TextButton(onClick = { vm.toggleLike(t) }) { Text(if (vm.isLiked(t.id)) "♥" else "♡") }
        if (vm.isDownloaded(t.id)) Text("✓", Modifier.padding(horizontal = 12.dp))
        else TextButton(onClick = { vm.download(t) }) { Text("⬇") }
    }
}

@Composable
private fun TrackList(vm: PlayerVm, list: List<TrackDto>) {
    LazyColumn(Modifier.fillMaxSize()) {
        itemsIndexed(list, key = { i, t -> "${t.id}#$i" }) { i, _ -> TrackRow(vm, list, i) }
    }
}

@Composable
private fun SearchTab(vm: PlayerVm) {
    var q by remember { mutableStateOf("") }
    Column {
        OutlinedTextField(
            value = q, onValueChange = { q = it }, singleLine = true,
            placeholder = { Text("Titre, artiste…") },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { vm.search(q) }),
            modifier = Modifier.fillMaxWidth().padding(8.dp),
        )
        if (vm.loading) LinearProgressIndicator(Modifier.fillMaxWidth())
        TrackList(vm, vm.results)
    }
}

@Composable
private fun LibraryTab(vm: PlayerVm) {
    val lib = vm.library
    var section by remember { mutableStateOf(0) }
    val sections = listOf(
        "Récents" to lib.recents,
        "Favoris (${lib.liked.size})" to lib.liked,
        "Téléchargés (${lib.downloads.size})" to lib.downloads,
    )
    Column {
        Row(Modifier.padding(8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            sections.forEachIndexed { i, (name, _) ->
                FilterChip(selected = section == i, onClick = { section = i }, label = { Text(name) })
            }
        }
        TrackList(vm, sections[section].second)
    }
}

@Composable
private fun QueueTab(vm: PlayerVm) {
    LazyColumn(Modifier.fillMaxSize()) {
        itemsIndexed(vm.queue) { i, item ->
            Row(Modifier.fillMaxWidth().clickable { vm.jump(i) }.padding(12.dp)) {
                Text(if (i == vm.queueIndex) "▶ " else "   ")
                Column {
                    Text(
                        item.mediaMetadata.title?.toString().orEmpty(), maxLines = 1, overflow = TextOverflow.Ellipsis,
                        fontWeight = if (i == vm.queueIndex) FontWeight.Bold else FontWeight.Normal,
                    )
                    Text(item.mediaMetadata.artist?.toString().orEmpty(), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
private fun Lyrics(vm: PlayerVm) {
    Column(Modifier.fillMaxSize().padding(16.dp).verticalScroll(rememberScrollState())) {
        val l = vm.lyrics
        if (l == null) CircularProgressIndicator() else Text(l)
    }
}

@Composable
private fun PlayerBar(vm: PlayerVm, onLyrics: () -> Unit) {
    val cur = vm.current ?: return
    var pos by remember { mutableStateOf(0L) }
    var dur by remember { mutableStateOf(0L) }
    var dragging by remember { mutableStateOf(false) }
    LaunchedEffect(vm.isPlaying, cur) {
        while (true) {
            if (!dragging) { pos = vm.position(); dur = vm.duration() }
            delay(500)
        }
    }
    Surface(tonalElevation = 3.dp) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(cur.mediaMetadata.title?.toString().orEmpty(), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(cur.mediaMetadata.artist?.toString().orEmpty(), style = MaterialTheme.typography.bodySmall, maxLines = 1)
                }
                TextButton(onClick = onLyrics) { Text("🎤") }
                TextButton(onClick = { vm.prev() }) { Text("⏮") }
                TextButton(onClick = { vm.togglePlay() }) { Text(if (vm.isPlaying) "⏸" else "▶") }
                TextButton(onClick = { vm.next() }) { Text("⏭") }
            }
            if (dur > 0) Slider(
                value = pos.toFloat().coerceAtMost(dur.toFloat()), valueRange = 0f..dur.toFloat(),
                onValueChange = { dragging = true; pos = it.toLong() },
                onValueChangeFinished = { vm.seek(pos); dragging = false },
            )
        }
    }
}
