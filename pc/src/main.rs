//! NeoBelieve PC : egui + rodio, tout le réseau passe par neobelieve-core.
use std::{
    io::Cursor,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

use eframe::egui::{self, Color32, RichText, Theme, ThemePreference};
use neobelieve_core::{download, AudioPref, Library, Music, Queue, Track};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};

const TEAL_LIGHT: Color32 = Color32::from_rgb(0x1C, 0x7C, 0x7B);
const TEAL_DARK: Color32 = Color32::from_rgb(0x3F, 0xC8, 0xC4);
const REFILL_THRESHOLD: usize = 3;

enum Ev {
    Results(Vec<Track>),
    Audio { gen: u64, track: Track, bytes: Vec<u8>, loudness_db: Option<f32> },
    Radio(Vec<Track>),
    Lyrics(String, Option<String>),
    Downloaded(Track),
    Error(String),
}

#[derive(PartialEq, Clone, Copy)]
enum Tab { Search, Library, Queue }

struct App {
    rt: Arc<tokio::runtime::Runtime>,
    music: Arc<Music>,
    http: reqwest::Client,
    tx: mpsc::Sender<Ev>,
    rx: mpsc::Receiver<Ev>,
    data_dir: PathBuf,
    lib: Arc<Mutex<Library>>,

    _sink: Option<MixerDeviceSink>,
    player: Option<Player>,

    tab: Tab,
    query: String,
    results: Vec<Track>,
    queue: Queue,
    gen: u64,
    loading: bool,
    playing: bool,
    volume: f32,
    status: String,
    lyrics: Option<(String, String)>,
    show_lyrics: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        for (theme, accent) in [(Theme::Light, TEAL_LIGHT), (Theme::Dark, TEAL_DARK)] {
            cc.egui_ctx.style_mut_of(theme, |s| {
                s.visuals.selection.bg_fill = accent;
                s.visuals.hyperlink_color = accent;
            });
        }
        let rt = Arc::new(tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap());
        let data_dir = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("neobelieve");
        let music = {
            let _g = rt.enter();
            Arc::new(Music::new(Some(data_dir.join("rustypipe"))).expect("init YT Music"))
        };
        let (tx, rx) = mpsc::channel();
        let (sink, player) = match DeviceSinkBuilder::open_default_sink() {
            Ok(s) => {
                let p = Player::connect_new(s.mixer());
                (Some(s), Some(p))
            }
            Err(_) => (None, None),
        };
        let status = if player.is_none() { "Aucune sortie audio détectée".into() } else { String::new() };
        Self {
            rt,
            music,
            http: download::http_client().expect("client http"),
            tx,
            rx,
            lib: Arc::new(Mutex::new(Library::load(data_dir.join("library.json")).unwrap_or_default())),
            data_dir,
            _sink: sink,
            player,
            tab: Tab::Search,
            query: String::new(),
            results: vec![],
            queue: Queue::new(),
            gen: 0,
            loading: false,
            playing: false,
            volume: 0.8,
            status,
            lyrics: None,
            show_lyrics: false,
        }
    }

    fn track_path(&self, id: &str) -> PathBuf { self.data_dir.join("downloads").join(format!("{id}.m4a")) }

    fn search(&mut self, ctx: &egui::Context) {
        let q = self.query.trim().to_owned();
        if q.is_empty() { return; }
        self.loading = true;
        let (m, tx, ctx) = (self.music.clone(), self.tx.clone(), ctx.clone());
        self.rt.spawn(async move {
            let ev = match m.search(&q).await { Ok(r) => Ev::Results(r), Err(e) => Ev::Error(e.to_string()) };
            let _ = tx.send(ev);
            ctx.request_repaint();
        });
    }

    fn play_current(&mut self, ctx: &egui::Context) {
        let Some(track) = self.queue.current().cloned() else { return };
        if let Some(p) = &self.player { p.clear(); }
        self.playing = false;
        self.loading = true;
        self.gen += 1;
        self.lyrics = None;
        self.status = format!("Chargement : {}", track.title);

        let gen = self.gen;
        let local = self.track_path(&track.id);
        let (m, http, tx, ctx2) = (self.music.clone(), self.http.clone(), self.tx.clone(), ctx.clone());
        self.rt.spawn(async move {
            let res: neobelieve_core::Result<(Vec<u8>, Option<f32>)> = async {
                if let Ok(b) = tokio::fs::read(&local).await {
                    return Ok((b, None));
                }
                let s = m.stream(&track.id, AudioPref::M4a).await?;
                Ok((download::fetch_all(&http, &s).await?, s.loudness_db))
            }
            .await;
            let ev = match res {
                Ok((bytes, loudness_db)) => Ev::Audio { gen, track, bytes, loudness_db },
                Err(e) => Ev::Error(e.to_string()),
            };
            let _ = tx.send(ev);
            ctx2.request_repaint();
        });

        // file auto : si presque fini, on va chercher la radio du dernier titre
        if self.queue.needs_refill(REFILL_THRESHOLD) {
            if let Some(last) = self.queue.tracks().last().cloned() {
                let (m, tx, ctx3) = (self.music.clone(), self.tx.clone(), ctx.clone());
                self.rt.spawn(async move {
                    if let Ok(r) = m.radio(&last.id).await { let _ = tx.send(Ev::Radio(r)); ctx3.request_repaint(); }
                });
            }
        }
    }

    fn play_list(&mut self, list: Vec<Track>, start: usize, ctx: &egui::Context) {
        self.queue.set(list, start);
        self.play_current(ctx);
    }

    fn next(&mut self, ctx: &egui::Context) {
        if self.queue.next().is_some() { self.play_current(ctx); } else { self.playing = false; }
    }

    fn prev(&mut self, ctx: &egui::Context) {
        // > 3 s : on revient au début du titre, sinon titre précédent
        if let Some(p) = &self.player {
            if p.get_pos() > Duration::from_secs(3) { let _ = p.try_seek(Duration::ZERO); return; }
        }
        if self.queue.prev().is_some() { self.play_current(ctx); }
    }

    fn download(&mut self, t: Track, ctx: &egui::Context) {
        self.status = format!("Téléchargement : {}", t.title);
        let dest = self.track_path(&t.id);
        let (m, http, tx, ctx) = (self.music.clone(), self.http.clone(), self.tx.clone(), ctx.clone());
        self.rt.spawn(async move {
            let res: neobelieve_core::Result<()> = async {
                let s = m.stream(&t.id, AudioPref::M4a).await?;
                download::download_to(&http, &s, &dest, |_, _| {}).await
            }
            .await;
            let _ = tx.send(match res { Ok(()) => Ev::Downloaded(t), Err(e) => Ev::Error(e.to_string()) });
            ctx.request_repaint();
        });
    }

    fn fetch_lyrics(&mut self, id: String, ctx: &egui::Context) {
        let (m, tx, ctx) = (self.music.clone(), self.tx.clone(), ctx.clone());
        self.rt.spawn(async move {
            let l = m.lyrics(&id).await.ok().flatten();
            let _ = tx.send(Ev::Lyrics(id, l));
            ctx.request_repaint();
        });
    }

    fn save_lib(&self) { let _ = self.lib.lock().unwrap().save(); }

    fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Ev::Results(r) => { self.results = r; self.loading = false; self.status.clear(); }
                Ev::Radio(r) => self.queue.extend(r),
                Ev::Lyrics(id, l) => {
                    if self.queue.current().map(|t| t.id == id).unwrap_or(false) {
                        self.lyrics = Some((id, l.unwrap_or_else(|| "Pas de paroles pour ce titre.".into())));
                    }
                }
                Ev::Downloaded(t) => {
                    self.status = format!("Téléchargé : {}", t.title);
                    self.lib.lock().unwrap().add_download(t);
                    self.save_lib();
                }
                Ev::Error(e) => { self.loading = false; self.status = format!("Erreur : {e}"); }
                Ev::Audio { gen, track, bytes, loudness_db } => {
                    if gen != self.gen { continue; } // titre périmé
                    self.loading = false;
                    let Some(p) = &self.player else { continue };
                    match Decoder::new(Cursor::new(bytes)) {
                        Ok(dec) => {
                            let gain = loudness_db.map_or(1.0, |db| 10f32.powf(-db / 20.0)).min(1.0);
                            p.set_volume(self.volume * gain);
                            p.append(dec);
                            p.play();
                            self.playing = true;
                            self.status.clear();
                            self.lib.lock().unwrap().push_recent(track.clone());
                            self.save_lib();
                            if self.show_lyrics { self.fetch_lyrics(track.id, ctx); }
                        }
                        Err(e) => self.status = format!("Décodage impossible : {e}"),
                    }
                }
            }
        }
        // fin de titre -> suivant
        if self.playing && self.player.as_ref().map_or(false, |p| p.empty()) {
            self.next(ctx);
        }
    }

    fn track_row(&mut self, ui: &mut egui::Ui, list: &[Track], i: usize, ctx: &egui::Context) {
        let t = &list[i];
        ui.horizontal(|ui| {
            if ui.button("▶").clicked() { self.play_list(list.to_vec(), i, ctx); }
            ui.vertical(|ui| {
                ui.label(RichText::new(&t.title).strong());
                ui.small(format!("{}{}", t.artist_line(), t.duration_secs.map(|d| format!(" · {}:{:02}", d / 60, d % 60)).unwrap_or_default()));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (liked, dl) = { let l = self.lib.lock().unwrap(); (l.is_liked(&t.id), l.is_downloaded(&t.id)) };
                if ui.button(if liked { "♥" } else { "♡" }).clicked() {
                    self.lib.lock().unwrap().toggle_like(t);
                    self.save_lib();
                }
                if dl { ui.label("⬇✓"); } else if ui.button("⬇").clicked() { self.download(t.clone(), ctx); }
                if ui.button("+").on_hover_text("Lire ensuite").clicked() {
                    self.queue.play_next(t.clone());
                }
            });
        });
        ui.separator();
    }

    fn player_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let cur = self.queue.current().cloned();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("⏮").clicked() { self.prev(ctx); }
            let label = if self.playing && self.player.as_ref().map_or(false, |p| !p.is_paused()) { "⏸" } else { "▶" };
            if ui.button(label).clicked() {
                if let Some(p) = &self.player {
                    if p.is_paused() { p.play(); } else { p.pause(); }
                }
            }
            if ui.button("⏭").clicked() { self.next(ctx); }
            match &cur {
                Some(t) => { ui.label(RichText::new(&t.title).strong()); ui.label(t.artist_line()); }
                None => { ui.label("Rien en lecture"); }
            }
            if self.loading { ui.spinner(); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("🎤").clicked() {
                    self.show_lyrics = !self.show_lyrics;
                    if self.show_lyrics {
                        if let Some(t) = &cur { self.fetch_lyrics(t.id.clone(), ctx); }
                    }
                }
                let mut v = self.volume;
                if ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false)).changed() {
                    self.volume = v;
                    if let Some(p) = &self.player { p.set_volume(v); }
                }
                ui.label("🔊");
            });
        });
        if let (Some(p), Some(t)) = (&self.player, &cur) {
            let total = t.duration_secs.unwrap_or(0) as f32;
            if total > 0.0 {
                let mut pos = p.get_pos().as_secs_f32().min(total);
                ui.horizontal(|ui| {
                    ui.small(format!("{}:{:02}", pos as u32 / 60, pos as u32 % 60));
                    let w = (ui.available_width() - 60.0).max(80.0);
                    if ui.add_sized([w, 18.0], egui::Slider::new(&mut pos, 0.0..=total).show_value(false)).changed() {
                        let _ = p.try_seek(Duration::from_secs_f32(pos));
                    }
                    ui.small(format!("{}:{:02}", total as u32 / 60, total as u32 % 60));
                });
            }
        }
        if !self.status.is_empty() { ui.small(&self.status); }
        ui.add_space(4.0);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_events(&ctx);
        if self.playing { ctx.request_repaint_after(Duration::from_millis(250)); }

        egui::Panel::bottom("player").show(ui, |ui| self.player_bar(ui, &ctx));

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("NeoBelieve");
                ui.selectable_value(&mut self.tab, Tab::Search, "Recherche");
                ui.selectable_value(&mut self.tab, Tab::Library, "Bibliothèque");
                ui.selectable_value(&mut self.tab, Tab::Queue, "File");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("🌓").clicked() {
                        let next = match ctx.options(|o| o.theme_preference) {
                            ThemePreference::Light => ThemePreference::Dark,
                            _ => ThemePreference::Light,
                        };
                        ctx.set_theme(next);
                    }
                });
            });
            ui.separator();

            if self.show_lyrics {
                egui::ScrollArea::vertical().show(ui, |ui| match &self.lyrics {
                    Some((_, l)) => { ui.label(l); }
                    None => { ui.spinner(); }
                });
                return;
            }

            match self.tab {
                Tab::Search => {
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Titre, artiste…").desired_width(360.0));
                        let go = ui.button("Rechercher").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                        if go { self.search(&ctx); }
                    });
                    let list = self.results.clone();
                    egui::ScrollArea::vertical().show(ui, |ui| for i in 0..list.len() { self.track_row(ui, &list, i, &ctx); });
                }
                Tab::Library => {
                    let (recents, liked, dls) = {
                        let l = self.lib.lock().unwrap();
                        (l.recents.clone(), l.liked.clone(), l.downloads.clone())
                    };
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (title, list) in [("Récemment écoutés".to_string(), recents), (format!("Favoris ({})", liked.len()), liked), (format!("Téléchargés ({})", dls.len()), dls)] {
                            ui.collapsing(title, |ui| for i in 0..list.len() { self.track_row(ui, &list, i, &ctx); });
                        }
                    });
                }
                Tab::Queue => {
                    let list = self.queue.tracks().to_vec();
                    let cur = self.queue.index();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for i in 0..list.len() {
                            if Some(i) == cur { ui.label(RichText::new("▶ en cours").small()); }
                            self.track_row(ui, &list, i, &ctx);
                        }
                    });
                }
            }
        });
    }
}

fn main() -> eframe::Result {
    // logs via RUST_LOG, ex. RUST_LOG=neobelieve_core=debug,rustypipe=debug
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    eframe::run_native(
        "NeoBelieve",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([820.0, 620.0]).with_title("NeoBelieve"),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
