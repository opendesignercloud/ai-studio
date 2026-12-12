// Hide the console window on Windows release builds.
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod api;
mod player;
mod store;

use api::{Kind, Reference, Request, Target, VideoRequest, AUDIO_MODELS, GEMINI_MODELS, VIDEO_MODELS, VOICES};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke, Vec2};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver},
    time::Instant,
};
use store::{Info, Media, Settings};

const BG: Color32 = Color32::from_rgb(5, 5, 5);
const CARD: Color32 = Color32::from_rgb(16, 16, 16);
const PILL: Color32 = Color32::from_rgb(28, 28, 28);
const LINE: Color32 = Color32::from_rgb(40, 40, 40);
const ACCENT: Color32 = Color32::from_rgb(225, 255, 79);
const DIM: Color32 = Color32::from_rgb(130, 130, 135);

const ASPECTS: &[&str] = &["1:1", "3:4", "4:3", "9:16", "16:9", "3:2", "2:3", "5:4", "4:5"];
const VIDEO_ASPECTS: &[&str] = &["16:9", "9:16"];
const VIDEO_RESOLUTIONS: &[&str] = &["360p", "720p", "1080p", "4k"];
const STYLES: &[&str] = &[
    "None", "Photorealistic", "Anime", "Cinematic", "Oil Painting", "Watercolor",
    "Digital Art", "Concept Art", "Cyberpunk",
];

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Image,
    Video,
    Audio,
}

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::Image => "Image",
            Tab::Video => "Video",
            Tab::Audio => "Audio",
        }
    }

    fn media(self) -> Media {
        match self {
            Tab::Image => Media::Image,
            Tab::Video => Media::Video,
            Tab::Audio => Media::Audio,
        }
    }
}

struct Advanced {
    style: usize,
    negative: String,
    guidance: f32,
    steps: u32,
    seed: String,
    batch: u32,
    width: String,
    height: String,
    strength: u32,
    lora: String,
    lora_weight: String,
    /// Audio: how speech should be delivered.
    delivery: String,
    /// Audio: music without vocals.
    instrumental: bool,
}

impl Default for Advanced {
    fn default() -> Self {
        Self {
            style: 0,
            negative: String::new(),
            guidance: 7.5,
            steps: 25,
            seed: "-1".into(),
            batch: 1,
            width: String::new(),
            height: String::new(),
            strength: 50,
            lora: String::new(),
            lora_weight: "1.0".into(),
            delivery: String::new(),
            instrumental: false,
        }
    }
}

/// Everything that belongs to one tab.
#[derive(Default)]
struct Pane {
    prompt: String,
    /// Image tab: a reference. Video tab: the start image.
    reference: Option<Reference>,
    /// Video tab: a clip to edit or extend.
    clip: Option<Reference>,
    history: Vec<PathBuf>,
    selected: Option<(PathBuf, Info)>,
}

enum Event {
    Saved(PathBuf),
    Failed(String),
    Done,
}

struct Job {
    rx: Receiver<Event>,
    started: Instant,
    media: Media,
}

struct App {
    settings: Settings,
    draft: Option<Settings>, // open Settings window
    tab: Tab,
    image: Pane,
    video: Pane,
    audio: Pane,
    advanced: Advanced,
    show_advanced: bool,
    local_models: Vec<String>,
    local_rx: Option<Receiver<Result<Vec<String>, String>>>,
    job: Option<Job>,
    error: String,
    notice: String,
    server: Option<player::Server>,
    player: Option<player::Player>,
    #[cfg(target_os = "macos")]
    _menu: muda::Menu,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");
const SITE: &str = "https://opendesignercloud.com";
const STOCK: &str = "https://opendesignercloud.com/stock/";
const LINKS: &[(&str, &str, &str)] = &[
    ("help-ai-studio", "AI Studio", "https://opendesignercloud.com/ai-studio"),
    ("help-odc", "Open Designer Cloud", SITE),
    ("help-youtube", "YouTube Channel", "https://www.youtube.com/@OpenDesignerCloud"),
];

fn open_url(url: &str) {
    open_default(url);
}

/// Opens a file or URL with the system default.
fn open_default(target: impl AsRef<std::ffi::OsStr>) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(target).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd").args(["/C", "start", ""]).arg(target).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(target).spawn();
}

/// Shows a file in Finder, Explorer or the file manager.
fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(dir) = path.parent() {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

/// Opens `path` in a named Mac app.
#[cfg(target_os = "macos")]
fn open_in_app(app: &str, path: &Path) {
    let _ = std::process::Command::new("open").args(["-a", app]).arg(path).spawn();
}

/// FilmCraft cannot be handed a movie, so launch it and show the file to drag in.
fn send_to_filmcraft(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").args(["-a", "FilmCraft"]).spawn();
        reveal(path);
    }
    #[cfg(not(target_os = "macos"))]
    reveal(path);
}

fn file_uri(path: &Path) -> String {
    // Windows wants file:///C:/dir/file. Without the third slash and with backslashes,
    // the drive letter is read as a server name and the load fails as a network path.
    #[cfg(windows)]
    {
        let p = path.display().to_string().replace('\\', "/");
        let p = p.strip_prefix("//?/").unwrap_or(&p);
        format!("file:///{p}")
    }
    #[cfg(not(windows))]
    format!("file://{}", path.display())
}

fn pill(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).strong())
        .fill(PILL)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(18))
        .min_size(Vec2::new(0.0, 36.0))
}

fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(24))
        .inner_margin(Margin::same(20))
}

fn label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).size(11.0).strong().color(DIM));
}

fn mime_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("mp4") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        _ => "image/png",
    }
}

fn read_reference(path: &Path) -> Result<Reference, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read the file: {e}"))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(Reference { name, mime: mime_for(path), bytes })
}

/// The Help menu, in the macOS menu bar.
#[cfg(target_os = "macos")]
fn build_menu() -> muda::Menu {
    use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
    let menu = Menu::new();
    let app = Submenu::with_items(
        "AI Studio",
        true,
        &[
            &PredefinedMenuItem::about(
                None,
                Some(AboutMetadata {
                    name: Some("AI Studio".into()),
                    version: Some(VERSION.into()),
                    copyright: Some("Copyright 2026 Open Designer Cloud".into()),
                    license: Some("MIT OR Apache-2.0".into()),
                    website: Some(SITE.into()),
                    ..Default::default()
                }),
            ),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(None),
        ],
    )
    .expect("app menu");
    let window = Submenu::with_items(
        "Window",
        true,
        &[&PredefinedMenuItem::minimize(None), &PredefinedMenuItem::maximize(None)],
    )
    .expect("window menu");
    let help = Submenu::new("Help", true);
    for (id, title, _) in LINKS {
        let _ = help.append(&MenuItem::with_id(*id, *title, true, None));
    }
    let _ = help.append(&PredefinedMenuItem::separator());
    let _ = help.append(&MenuItem::new(format!("Version {VERSION}"), false, None));
    let _ = menu.append_items(&[&app, &window, &help]);
    menu.init_for_nsapp();
    window.set_as_windows_menu_for_nsapp();
    help.set_as_help_menu_for_nsapp();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        if let Some((_, _, url)) = LINKS.iter().find(|(id, _, _)| event.id.0 == *id) {
            open_url(url);
        }
    })));
    menu
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        cc.egui_ctx.all_styles_mut(|s| {
            s.visuals.panel_fill = BG;
            s.visuals.window_fill = CARD;
            s.visuals.extreme_bg_color = PILL; // text fields
            s.visuals.selection.bg_fill = Color32::from_rgb(90, 104, 30);
            s.visuals.selection.stroke = Stroke::new(1.0, ACCENT);
            s.spacing.button_padding = Vec2::new(14.0, 7.0);
            s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        });
        let mut app = Self {
            settings: Settings::load(),
            draft: None,
            tab: Tab::Image,
            image: Pane { history: store::history(Media::Image), ..Pane::default() },
            video: Pane { history: store::history(Media::Video), ..Pane::default() },
            audio: Pane { history: store::history(Media::Audio), ..Pane::default() },
            advanced: Advanced::default(),
            show_advanced: false,
            local_models: Vec::new(),
            local_rx: None,
            job: None,
            error: String::new(),
            notice: String::new(),
            server: None,
            player: None,
            #[cfg(target_os = "macos")]
            _menu: build_menu(),
        };
        if app.settings.use_local {
            app.refresh_local_models(&cc.egui_ctx);
        }
        app
    }

    fn pane(&mut self) -> &mut Pane {
        match self.tab {
            Tab::Image => &mut self.image,
            Tab::Video => &mut self.video,
            Tab::Audio => &mut self.audio,
        }
    }

    fn pane_for(&mut self, media: Media) -> &mut Pane {
        match media {
            Media::Image => &mut self.image,
            Media::Video => &mut self.video,
            Media::Audio => &mut self.audio,
        }
    }

    /// Starts playing a clip inside the window, or in the system player if that isn't possible.
    fn play(&mut self, frame: &eframe::Frame, path: &Path, rect: egui::Rect) {
        if self.server.is_none() {
            self.server = player::Server::start().ok();
        }
        let opened = match &self.server {
            Some(server) => player::Player::open(frame, &server.serve(path), path, rect),
            None => Err("Could not start the video server.".to_owned()),
        };
        match opened {
            Ok(p) => self.player = Some(p),
            Err(_) => open_default(path),
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.error = format!("Could not save settings: {e}");
        }
    }

    fn refresh_local_models(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (host, key, ctx) = (self.settings.local_host.clone(), self.settings.local_key.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(api::local_models(&host, &key));
            ctx.request_repaint();
        });
        self.local_rx = Some(rx);
    }

    fn poll(&mut self) {
        if let Some(Ok(result)) = self.local_rx.as_ref().map(|rx| rx.try_recv()) {
            self.local_rx = None;
            match result {
                Ok(models) => {
                    if !models.contains(&self.settings.local_model) {
                        self.settings.local_model = models.first().cloned().unwrap_or_default();
                    }
                    self.local_models = models;
                }
                Err(e) => {
                    self.local_models.clear();
                    if self.tab == Tab::Image {
                        self.error = e;
                    }
                }
            }
        }
        let events: Vec<Event> = self.job.iter().flat_map(|j| j.rx.try_iter()).collect();
        for event in events {
            match event {
                Event::Saved(path) => {
                    self.image.history = store::history(Media::Image);
                    self.video.history = store::history(Media::Video);
                    self.audio.history = store::history(Media::Audio);
                    self.select(path);
                }
                Event::Failed(e) => self.error = e,
                Event::Done => self.job = None,
            }
        }
    }

    /// Shows a file in the pane it belongs to.
    fn select(&mut self, path: PathBuf) {
        let info = store::info(&path);
        let media = Media::of(&path);
        self.pane_for(media).selected = Some((path, info));
    }

    fn generate(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        self.error.clear();
        let video = self.tab == Tab::Video;
        let audio = self.tab == Tab::Audio;
        let typed = self.pane().prompt.trim().to_owned();
        if typed.is_empty() {
            self.error = "Enter a prompt.".into();
            return;
        }
        let s = self.settings.clone();
        let local = s.use_local && !video && !audio;
        if !local && s.gemini_key.trim().is_empty() {
            self.error = "Add your Google Gemini API key in Settings.".into();
            self.draft = Some(s);
            return;
        }
        if local && s.local_model.is_empty() {
            self.error = "No local model selected. Check the local server in Settings.".into();
            return;
        }

        let a = &self.advanced;
        let mut prompt = typed.clone();
        if a.style > 0 {
            prompt += &format!("\n\nStyle: {}", STYLES[a.style]);
        }
        if !a.negative.trim().is_empty() {
            prompt += &format!("\n\nDo not include: {}", a.negative.trim());
        }
        let count = a.batch;
        let seed = a.seed.trim().parse::<i64>().ok().filter(|n| *n >= 0);
        let size = match (a.width.trim().parse(), a.height.trim().parse()) {
            (Ok(w), Ok(h)) if w > 0 && h > 0 => Some((w, h)),
            _ => None,
        };

        // One closure per picture or clip, so a batch just repeats it.
        type Make = Box<dyn Fn(i64) -> Result<api::Picture, String> + Send>;
        let (make, info): (Make, Info) = if audio {
            let model = &AUDIO_MODELS[s.audio_model.min(AUDIO_MODELS.len() - 1)];
            let mut text = typed.clone();
            if model.music && a.instrumental {
                text += "\n\nInstrumental only, no vocals.";
            }
            let voice = s.audio_voice.clone();
            let request = api::AudioRequest {
                key: s.gemini_key.trim().to_owned(),
                model,
                prompt: text,
                voice: voice.clone(),
                style: a.delivery.trim().to_owned(),
                image: if model.music { self.audio.reference.clone() } else { None },
            };
            let info = Info {
                prompt: typed,
                model: model.label.to_owned(),
                aspect: if model.music { String::new() } else { voice },
                notes: String::new(),
            };
            (Box::new(move |_| api::generate_audio(&request)), info)
        } else if video {
            let model = VIDEO_MODELS[0];
            let (image, clip) = (self.video.reference.clone(), self.video.clip.clone());
            let request = VideoRequest {
                key: s.gemini_key.trim().to_owned(),
                model: model.1.to_owned(),
                prompt,
                aspect: s.video_aspect.clone(),
                resolution: s.video_resolution.clone(),
                seconds: s.video_seconds,
                image,
                video: clip,
            };
            let info = Info {
                prompt: typed,
                model: model.0.to_owned(),
                aspect: format!("{} · {}s · {}", s.video_aspect, s.video_seconds, s.video_resolution),
                notes: String::new(),
            };
            (Box::new(move |_| api::generate_video(&request)), info)
        } else {
            let (target, model_name) = if local {
                let t = Target::Local { host: s.local_host.clone(), key: s.local_key.clone(), model: s.local_model.clone() };
                (t, s.local_model.clone())
            } else {
                let m = &GEMINI_MODELS[s.gemini_model.min(GEMINI_MODELS.len() - 1)];
                let t = Target::Gemini { key: s.gemini_key.trim().to_owned(), model: m.id.to_owned(), kind: m.kind };
                (t, m.label.to_owned())
            };
            let request = Request { target, prompt, aspect: s.aspect.clone(), reference: self.image.reference.clone(), seed, size };
            let info = Info { prompt: typed, model: model_name, aspect: s.aspect.clone(), notes: String::new() };
            (
                Box::new(move |offset| {
                    let mut req = request.clone();
                    req.seed = req.seed.map(|n| n + offset); // vary a fixed seed across a batch
                    api::generate(&req)
                }),
                info,
            )
        };

        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for i in 0..count {
                let result = make(i64::from(i)).and_then(|p| {
                    let mut info = info.clone();
                    info.notes = p.notes.clone();
                    let path = store::save_picture(p.ext, &p.bytes, &info).map_err(|e| format!("Could not save: {e}"))?;
                    if p.ext == "mp4" {
                        store::make_thumb(&path);
                    }
                    Ok(path)
                });
                let failed = result.is_err();
                let _ = tx.send(match result {
                    Ok(path) => Event::Saved(path),
                    Err(e) => Event::Failed(e),
                });
                ctx.request_repaint();
                if failed {
                    break;
                }
            }
            let _ = tx.send(Event::Done);
            ctx.request_repaint();
        });
        self.job = Some(Job { rx, started: Instant::now(), media: self.tab.media() });
    }

    /// `clip` picks a video file for the Video tab, otherwise an image.
    fn attach(&mut self, clip: bool) {
        let dialog = if clip {
            rfd::FileDialog::new().add_filter("Video", &["mp4", "mov", "webm"])
        } else {
            rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "webp"])
        };
        let Some(path) = dialog.pick_file() else { return };
        match read_reference(&path) {
            Ok(r) if clip => self.video.clip = Some(r),
            Ok(r) => self.pane().reference = Some(r),
            Err(e) => self.error = e,
        }
    }

    fn history_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(14.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("HISTORY").size(10.0).strong().color(DIM)));
        ui.add_space(8.0);
        let tab = self.tab;
        let (mut open, mut remove) = (None, None);
        let pane = self.pane();
        egui::ScrollArea::vertical().show_rows(ui, 76.0, pane.history.len(), |ui, rows| {
            for path in &pane.history[rows] {
                ui.vertical_centered(|ui| {
                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(76.0), egui::Sense::click());
                    ui.painter().rect_filled(rect, 12, if tab == Tab::Image { Color32::WHITE } else { Color32::BLACK });
                    match store::preview(path) {
                        Some(p) => egui::Image::new(file_uri(&p)).corner_radius(12).paint_at(ui, rect.shrink(1.0)),
                        None if tab == Tab::Audio => audio_bars(ui, rect),
                        None => {
                            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "▶", egui::FontId::proportional(24.0), DIM);
                        }
                    }
                    if pane.selected.as_ref().is_some_and(|(p, _)| p == path) {
                        ui.painter().rect_stroke(rect, 12, Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
                    }
                    if response.clicked() {
                        open = Some(path.clone());
                    }
                    response.context_menu(|ui| {
                        if ui.button("Move to Trash").clicked() {
                            remove = Some(path.clone());
                            ui.close();
                        }
                    });
                });
            }
        });
        if let Some(path) = open {
            self.select(path);
        }
        if let Some(path) = remove {
            match trash::delete(&path) {
                Ok(()) => {
                    store::remove(&path);
                    let media = Media::of(&path);
                    let pane = self.pane_for(media);
                    if pane.selected.as_ref().is_some_and(|(p, _)| *p == path) {
                        pane.selected = None;
                    }
                    pane.history = store::history(media);
                }
                Err(e) => self.error = format!("Could not delete: {e}"),
            }
        }
    }

    fn result_view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let tab = self.tab;
        let Some((path, info)) = self.pane().selected.clone() else {
            ui.add_space(70.0);
            ui.label(RichText::new(format!("AI Studio {}", tab.name())).size(60.0).strong().color(Color32::WHITE));
            ui.label(RichText::new(match tab {
                Tab::Image => "Create artwork with AI: SVG and images from a prompt",
                Tab::Video => "Animate images into AI videos from a prompt",
                Tab::Audio => "Turn text into speech, or describe music to compose",
            }).color(DIM));
            ui.add_space(50.0);
            return;
        };
        let media = Media::of(&path);
        let video = media == Media::Video;
        let audio = media == Media::Audio;
        let max = Vec2::new(ui.available_width(), (ui.ctx().content_rect().height() - 360.0).max(260.0));
        let mut video_rect = None;
        let mut start_play = false;
        match store::preview(&path) {
            Some(shown) => {
                let image = egui::Image::new(file_uri(&shown)).max_size(max).corner_radius(8);
                match image.load_for_size(ui.ctx(), max) {
                    Ok(egui::load::TexturePoll::Ready { texture }) => {
                        let scale = (max.x / texture.size.x).min(max.y / texture.size.y);
                        let sense = if video { egui::Sense::click() } else { egui::Sense::hover() };
                        let (rect, response) = ui.allocate_exact_size(texture.size * scale, sense);
                        ui.painter().rect_filled(rect, 8, Color32::WHITE); // transparent art stays visible
                        image.paint_at(ui, rect);
                        if video {
                            video_rect = Some(rect);
                            if self.player.is_none() {
                                play_badge(ui, rect);
                                start_play = response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                            }
                        }
                    }
                    Ok(_) => {
                        ui.add(egui::Spinner::new().size(32.0));
                    }
                    Err(e) => {
                        ui.colored_label(Color32::LIGHT_RED, format!("Cannot display this file: {e}"));
                    }
                }
            }
            None => {
                let height = if audio { 150.0 } else { 360.0 };
                let (rect, response) = ui.allocate_exact_size(Vec2::new(max.x.min(640.0), height), egui::Sense::click());
                ui.painter().rect_filled(rect, 8, Color32::BLACK);
                if audio {
                    audio_bars(ui, rect);
                }
                video_rect = Some(rect);
                if self.player.is_none() {
                    play_badge(ui, rect);
                    start_play = response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                }
            }
        }
        let playing = self.player.is_some();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_owned();
        let line = [ext.to_uppercase(), info.model.clone(), info.aspect.clone()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
        ui.label(RichText::new(line).color(DIM));
        if !info.notes.trim().is_empty() {
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("notes").max_height(130.0).show(ui, |ui| {
                ui.label(RichText::new(info.notes.trim()).color(Color32::from_gray(200)));
            });
        }
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() - 520.0).max(0.0) / 2.0);
            if (video || audio) && ui.add(pill(if playing { "Stop" } else { "Play" })).clicked() {
                if playing {
                    self.player = None;
                } else {
                    start_play = true;
                }
            }
            if ui.add(pill("Save As…")).clicked() {
                if let Some(dest) = rfd::FileDialog::new().set_file_name(format!("artwork.{ext}")).save_file() {
                    if let Err(e) = std::fs::copy(&path, dest) {
                        self.error = format!("Could not save: {e}");
                    }
                }
            }
            #[cfg(target_os = "macos")]
            {
                if video {
                    // FilmCraft only opens its own projects, so it gets the file by drag and drop.
                    if ui.add(pill("Send to FilmCraft")).on_hover_text("Opens FilmCraft and shows the file in Finder to drag into the Project bin").clicked() {
                        send_to_filmcraft(&path);
                        self.notice = "FilmCraft is opening. Drag the selected file from Finder into its Project bin.".into();
                    }
                } else if audio {
                    if ui.add(pill("Open in SoundCraft")).clicked() {
                        open_in_app("SoundCraft", &path);
                    }
                } else {
                    let editor = if ext == "svg" { "VectorCraft" } else { "PhotoCraft" };
                    if ui.add(pill(format!("Open in {editor}"))).clicked() {
                        open_in_app(editor, &path);
                    }
                }
            }
            if ui.add(pill(if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in Folder" })).clicked() {
                reveal(&path);
            }
            if ui.add(pill("Reuse Prompt")).clicked() {
                self.pane().prompt = info.prompt.clone();
            }
            if ui.add(pill("×")).on_hover_text("Close this picture").clicked() {
                self.pane().selected = None;
            }
        });
        if let Some(rect) = video_rect {
            if start_play && self.player.is_none() {
                self.play(frame, &path, rect);
            }
            if let Some(p) = &self.player {
                let visible = ui.clip_rect().contains_rect(rect);
                p.place(rect.intersect(ui.clip_rect()), visible);
            }
        }
        ui.add_space(14.0);
    }

    fn prompt_card(&mut self, ui: &mut egui::Ui) {
        let video = self.tab == Tab::Video;
        let audio = self.tab == Tab::Audio;
        let amodel = &AUDIO_MODELS[self.settings.audio_model.min(AUDIO_MODELS.len() - 1)];
        let music = audio && amodel.music;
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let tip = if video { "Attach a start image" } else if audio { "Attach an image to inspire the music" } else { "Attach a reference image" };
                if (!audio || music) && ui.add(pill("⬆")).on_hover_text(tip).clicked() {
                    self.attach(false);
                }
                if video && ui.add(pill("▶")).on_hover_text("Attach a video to edit or extend (15 seconds or less)").clicked() {
                    self.attach(true);
                }
                let hint = if video {
                    "Describe the video you want to create"
                } else if music {
                    "Describe the music you want to create (genre, mood, instruments, lyrics)"
                } else if audio {
                    "Type the words to be spoken"
                } else {
                    "Describe the image you want to create"
                };
                ui.add(
                    egui::TextEdit::multiline(&mut self.pane().prompt)
                        .hint_text(hint)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .font(egui::FontId::proportional(18.0))
                        .frame(egui::Frame::NONE),
                );
            });
            ui.horizontal_wrapped(|ui| {
                let mut remove = (false, false);
                if let Some(r) = &self.pane().reference {
                    remove.0 = ui.add(pill(format!("{}  ×", r.name))).on_hover_text("Remove the image").clicked();
                }
                if let Some(r) = &self.video.clip.as_ref().filter(|_| video) {
                    remove.1 = ui.add(pill(format!("{}  ×", r.name))).on_hover_text("Remove the video").clicked();
                }
                if remove.0 {
                    self.pane().reference = None;
                }
                if remove.1 {
                    self.video.clip = None;
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                let before = self.settings.clone();
                let online_only = video || audio;
                let api_button = ui.add_enabled(!online_only, pill(if self.settings.use_local && !online_only { "💻 Local" } else { "☁ API" }));
                if online_only {
                    api_button.on_disabled_hover_text("Video and audio use the Google Gemini API. There are no local models for them yet.");
                } else if api_button.on_hover_text("Switch between online and local models").clicked() {
                    self.settings.use_local = !self.settings.use_local;
                    self.error.clear();
                    if self.settings.use_local {
                        self.refresh_local_models(ui.ctx());
                    }
                }
                if audio {
                    egui::ComboBox::from_id_salt("audio-model").selected_text(amodel.label).width(190.0).show_ui(ui, |ui| {
                        for (i, m) in AUDIO_MODELS.iter().enumerate() {
                            ui.selectable_value(&mut self.settings.audio_model, i, m.label);
                        }
                    });
                    if !music {
                        let shown = VOICES.iter().find(|v| v.0 == self.settings.audio_voice).map_or(self.settings.audio_voice.clone(), |v| format!("{} ({})", v.0, v.1));
                        egui::ComboBox::from_id_salt("audio-voice").selected_text(shown).width(170.0).show_ui(ui, |ui| {
                            for (name, tone) in VOICES {
                                ui.selectable_value(&mut self.settings.audio_voice, (*name).to_owned(), format!("{name} ({tone})"));
                            }
                        });
                    }
                } else if video {
                    egui::ComboBox::from_id_salt("video-model").selected_text(VIDEO_MODELS[0].0).width(190.0).show_ui(ui, |ui| {
                        for (label, _) in VIDEO_MODELS {
                            let _ = ui.selectable_label(true, *label);
                        }
                    });
                    egui::ComboBox::from_id_salt("video-aspect").selected_text(&self.settings.video_aspect).width(60.0).show_ui(ui, |ui| {
                        for a in VIDEO_ASPECTS {
                            ui.selectable_value(&mut self.settings.video_aspect, (*a).to_owned(), *a);
                        }
                    });
                    egui::ComboBox::from_id_salt("video-seconds").selected_text(format!("{}s", self.settings.video_seconds)).width(50.0).show_ui(ui, |ui| {
                        for n in 3..=15u32 {
                            ui.selectable_value(&mut self.settings.video_seconds, n, format!("{n}s"));
                        }
                    });
                    egui::ComboBox::from_id_salt("video-resolution").selected_text(&self.settings.video_resolution).width(60.0).show_ui(ui, |ui| {
                        for r in VIDEO_RESOLUTIONS {
                            ui.selectable_value(&mut self.settings.video_resolution, (*r).to_owned(), *r);
                        }
                    });
                } else if self.settings.use_local {
                    let shown = if self.settings.local_model.is_empty() { "No local models" } else { &self.settings.local_model };
                    egui::ComboBox::from_id_salt("local-model").selected_text(shown).width(190.0).show_ui(ui, |ui| {
                        for m in &self.local_models {
                            ui.selectable_value(&mut self.settings.local_model, m.clone(), m);
                        }
                    });
                } else {
                    let current = self.settings.gemini_model.min(GEMINI_MODELS.len() - 1);
                    egui::ComboBox::from_id_salt("gemini-model").selected_text(GEMINI_MODELS[current].label).width(190.0).show_ui(ui, |ui| {
                        for (i, m) in GEMINI_MODELS.iter().enumerate() {
                            ui.selectable_value(&mut self.settings.gemini_model, i, m.label);
                        }
                    });
                }
                if !video && !audio {
                    egui::ComboBox::from_id_salt("aspect").selected_text(&self.settings.aspect).width(60.0).show_ui(ui, |ui| {
                        for a in ASPECTS {
                            ui.selectable_value(&mut self.settings.aspect, (*a).to_owned(), *a);
                        }
                    });
                }
                if ui.add(pill(if self.show_advanced { "⚙ Less" } else { "⚙ Advanced" })).clicked() {
                    self.show_advanced = !self.show_advanced;
                }
                let s = &self.settings;
                let changed = (s.use_local, s.gemini_model, &s.local_model, &s.aspect, &s.video_aspect, &s.video_resolution, s.video_seconds, s.audio_model, &s.audio_voice)
                    != (before.use_local, before.gemini_model, &before.local_model, &before.aspect, &before.video_aspect, &before.video_resolution, before.video_seconds, before.audio_model, &before.audio_voice);
                if changed {
                    self.save_settings();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = egui::Button::new(RichText::new("Generate ✨").size(16.0).strong().color(Color32::BLACK))
                        .fill(ACCENT)
                        .corner_radius(CornerRadius::same(22))
                        .min_size(Vec2::new(140.0, 44.0));
                    if ui.add_enabled(self.job.is_none(), button).clicked() {
                        self.generate(ui.ctx());
                    }
                });
            });
        });
    }

    fn advanced_card(&mut self, ui: &mut egui::Ui) {
        let audio = self.tab == Tab::Audio;
        if audio {
            return self.audio_advanced(ui);
        }
        let video = self.tab == Tab::Video;
        let local = self.settings.use_local && !video;
        let svg = !local && !video && GEMINI_MODELS[self.settings.gemini_model.min(GEMINI_MODELS.len() - 1)].kind == Kind::GeminiSvg;
        let unused = "The selected model does not use this setting.";
        let a = &mut self.advanced;
        let mut close = false;
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Advanced Options").strong().size(15.0).color(Color32::WHITE));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = ui.button("×").clicked());
                });
                ui.separator();
                label(ui, "STYLE PRESET");
                ui.horizontal_wrapped(|ui| {
                    for (i, s) in STYLES.iter().enumerate() {
                        ui.selectable_value(&mut a.style, i, *s);
                    }
                });
                label(ui, "NEGATIVE PROMPT");
                ui.add(egui::TextEdit::singleline(&mut a.negative).hint_text("What to exclude (e.g., blurry, distorted, watermark)").desired_width(f32::INFINITY).margin(Margin::same(10)));
                if !video {
                    ui.columns(2, |c| {
                        label(&mut c[0], "GUIDANCE SCALE");
                        c[0].add_enabled(false, egui::Slider::new(&mut a.guidance, 1.0..=20.0)).on_disabled_hover_text(unused);
                        label(&mut c[1], "STEPS");
                        c[1].add_enabled(false, egui::Slider::new(&mut a.steps, 1..=50)).on_disabled_hover_text(unused);
                    });
                    label(ui, "SEED (-1 is random)");
                    ui.add_enabled(local, egui::TextEdit::singleline(&mut a.seed).desired_width(f32::INFINITY).margin(Margin::same(10))).on_disabled_hover_text(unused);
                }
                label(ui, "BATCH COUNT");
                ui.add(egui::Slider::new(&mut a.batch, 1..=4));
                if !video {
                    ui.columns(2, |c| {
                        label(&mut c[0], "WIDTH");
                        c[0].add_enabled(local, egui::TextEdit::singleline(&mut a.width).hint_text("Auto").desired_width(f32::INFINITY)).on_disabled_hover_text(unused);
                        label(&mut c[1], "HEIGHT");
                        c[1].add_enabled(local, egui::TextEdit::singleline(&mut a.height).hint_text("Auto").desired_width(f32::INFINITY)).on_disabled_hover_text(unused);
                    });
                    label(ui, "REFERENCE STRENGTH");
                    ui.add_enabled(false, egui::Slider::new(&mut a.strength, 0..=100).suffix("%")).on_disabled_hover_text(unused);
                    label(ui, "LORA MODEL (OPTIONAL)");
                    ui.add_enabled(false, egui::TextEdit::singleline(&mut a.lora).hint_text("e.g., civitai:1642876@1864626").desired_width(f32::INFINITY)).on_disabled_hover_text(unused);
                    ui.horizontal(|ui| {
                        ui.label("LoRA Weight:");
                        ui.add_enabled(false, egui::TextEdit::singleline(&mut a.lora_weight).desired_width(60.0));
                    });
                }
                ui.add_space(6.0);
                let note = if video {
                    "Videos are billed by the second and can take a few minutes. Gemini has no negative prompt setting, so it is added to your prompt."
                } else if local {
                    "Greyed settings are not used by local text models."
                } else if svg {
                    "Greyed settings are not used by Gemini. SVG output from a reference image is experimental."
                } else {
                    "Greyed settings are not used by Gemini models."
                };
                ui.label(RichText::new(note).size(11.0).color(DIM));
            });
        });
        if close {
            self.show_advanced = false;
        }
    }

    fn audio_advanced(&mut self, ui: &mut egui::Ui) {
        let music = AUDIO_MODELS[self.settings.audio_model.min(AUDIO_MODELS.len() - 1)].music;
        let a = &mut self.advanced;
        let mut close = false;
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Advanced Options").strong().size(15.0).color(Color32::WHITE));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = ui.button("×").clicked());
                });
                ui.separator();
                if music {
                    ui.checkbox(&mut a.instrumental, "Instrumental only (no vocals)");
                } else {
                    label(ui, "DELIVERY STYLE");
                    ui.add(egui::TextEdit::singleline(&mut a.delivery).hint_text("e.g., cheerful, whispering, calm news anchor").desired_width(f32::INFINITY).margin(Margin::same(10)));
                }
                label(ui, "BATCH COUNT");
                ui.add(egui::Slider::new(&mut a.batch, 1..=4));
                ui.add_space(6.0);
                let note = if music {
                    "Length, tempo and lyrics are controlled by your prompt. Lyria 3.5 makes a full song, Lyria 3 Clip makes 30 seconds."
                } else {
                    "Up to two speakers: write the dialogue as \"Name: line\" lines. Delivery style is applied to the whole text."
                };
                ui.label(RichText::new(note).size(11.0).color(DIM));
            });
        });
        if close {
            self.show_advanced = false;
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.draft.take() else { return };
        let (mut save, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("Settings");
            label(ui, "GOOGLE GEMINI API KEY");
            ui.add(egui::TextEdit::singleline(&mut draft.gemini_key).password(true).hint_text("AIza...").desired_width(f32::INFINITY));
            label(ui, "LOCAL SERVER URL (OLLAMA)");
            ui.add(egui::TextEdit::singleline(&mut draft.local_host).desired_width(f32::INFINITY));
            label(ui, "LOCAL API KEY (OPTIONAL)");
            ui.add(egui::TextEdit::singleline(&mut draft.local_key).password(true).desired_width(f32::INFINITY));
            label(ui, "OUTPUT FOLDERS");
            ui.label(format!("Images: {}", store::output_dir().display()));
            ui.label(format!("Videos: {}", store::video_dir().display()));
            ui.label(format!("Audio: {}", store::audio_dir().display()));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                save = ui.add(pill("Save")).clicked();
                cancel = ui.add(pill("Cancel")).clicked();
            });
        });
        if save {
            self.settings = draft;
            self.error.clear();
            self.save_settings();
            if self.settings.use_local {
                self.refresh_local_models(ctx);
            }
        } else if !cancel && !modal.should_close() {
            self.draft = Some(draft);
        }
    }
}

/// Decorative equaliser bars, standing in for a picture on audio files.
fn audio_bars(ui: &egui::Ui, rect: egui::Rect) {
    let n = ((rect.width() / 14.0) as usize).clamp(5, 40);
    let step = rect.width() * 0.7 / n as f32;
    let left = rect.center().x - step * n as f32 / 2.0;
    for i in 0..n {
        let t = i as f32 * 0.9;
        let h = rect.height() * (0.18 + 0.32 * ((t.sin() + (t * 0.43).cos()).abs() / 2.0));
        let x = left + step * (i as f32 + 0.5);
        let bar = egui::Rect::from_center_size(egui::pos2(x, rect.center().y), Vec2::new(step * 0.5, h));
        ui.painter().rect_filled(bar, 3, ACCENT.gamma_multiply(0.7));
    }
}

/// A play triangle in a circle, centred on `rect`.
fn play_badge(ui: &egui::Ui, rect: egui::Rect) {
    let c = rect.center();
    ui.painter().circle_filled(c, 34.0, Color32::from_black_alpha(170));
    ui.painter().add(egui::Shape::convex_polygon(
        vec![c + Vec2::new(-10.0, -16.0), c + Vec2::new(-10.0, 16.0), c + Vec2::new(18.0, 0.0)],
        Color32::WHITE,
        Stroke::NONE,
    ));
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        // The video is a native view floating over the window, so it must go whenever
        // something else should be on top, or the clip it shows is no longer selected.
        if let Some(p) = &self.player {
            let still_shown = self.draft.is_none()
                && Media::of(&p.path) == self.tab.media()
                && match self.tab {
                    Tab::Video => &self.video,
                    Tab::Audio => &self.audio,
                    Tab::Image => &self.image,
                }
                .selected
                .as_ref()
                .is_some_and(|(path, _)| *path == p.path);
            if !still_shown {
                self.player = None;
            }
        }
        if self.draft.is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)) {
            self.generate(&ctx);
        }

        egui::Panel::right("history").exact_size(104.0).resizable(false).show(ui, |ui| self.history_panel(ui));
        egui::Panel::top("nav").exact_size(60.0).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add_space(16.0);
                let logo = egui::Image::new(egui::include_image!("../assets/logo.png")).fit_to_exact_size(Vec2::splat(36.0));
                if ui.add(egui::Button::image(logo).frame(false)).on_hover_text("Open Designer Cloud").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open_url(SITE);
                }
                ui.add_space(14.0);
                for tab in [Tab::Image, Tab::Video, Tab::Audio] {
                    let active = self.tab == tab;
                    let text = RichText::new(tab.name()).strong().size(15.0).color(if active { Color32::WHITE } else { DIM });
                    let response = ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if active {
                        let dot = response.rect.center_bottom() + Vec2::new(0.0, 6.0);
                        ui.painter().circle_filled(dot, 2.5, ACCENT);
                    }
                    if response.clicked() && !active {
                        self.tab = tab;
                        self.error.clear();
                    }
                    ui.add_space(14.0);
                }
                let stock = ui.add(egui::Label::new(RichText::new("Stock").strong().size(15.0).color(DIM)).sense(egui::Sense::click()));
                if stock.on_hover_text("Open the Open Designer Cloud stock library in your browser").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open_url(STOCK);
                }
                // Help sits after Stock in the window on every platform (macOS also has it in the menu bar).
                ui.add_space(14.0);
                let help_label = egui::Button::new(RichText::new("Help").strong().size(15.0).color(DIM)).frame(false);
                egui::containers::menu::MenuButton::from_button(help_label).ui(ui, |ui| {
                    for (_, title, url) in LINKS {
                        if ui.button(*title).clicked() {
                            open_url(url);
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.add_enabled(false, egui::Button::new(format!("Version {VERSION}")));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    if ui.add(pill("⚙")).on_hover_text("Settings").clicked() {
                        self.draft = Some(self.settings.clone());
                    }
                });
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let width = (ui.available_width() - 40.0).min(900.0);
                ui.vertical_centered(|ui| {
                    ui.set_max_width(width);
                    ui.add_space(16.0);
                    self.result_view(ui, frame);
                    self.prompt_card(ui);
                    ui.add_space(12.0);
                    if let Some(job) = &self.job {
                        ui.horizontal(|ui| {
                            ui.add_space((ui.available_width() - 260.0).max(0.0) / 2.0);
                            ui.spinner();
                            let note = match job.media {
                                Media::Video => "  (videos can take a few minutes)",
                                Media::Audio => "  (songs can take a minute)",
                                Media::Image => "",
                            };
                            ui.label(format!("Generating… {}s{note}", job.started.elapsed().as_secs()));
                        });
                        ctx.request_repaint_after(std::time::Duration::from_millis(500));
                    } else if self.error.is_empty() {
                        ui.label(RichText::new("Enter a prompt above and click Generate (⌘Return).").color(DIM));
                    }
                    if !self.notice.is_empty() && self.error.is_empty() {
                        ui.label(RichText::new(&self.notice).color(DIM));
                    }
                    if !self.error.is_empty() {
                        ui.colored_label(Color32::from_rgb(255, 120, 110), &self.error);
                    }
                    if self.show_advanced {
                        ui.add_space(12.0);
                        self.advanced_card(ui);
                    }
                    ui.add_space(24.0);
                });
            });
        });
        self.settings_window(&ctx);
    }
}

fn main() -> eframe::Result {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 840.0])
            .with_min_inner_size([1000.0, 620.0])
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("icon")),
        ..Default::default()
    };
    eframe::run_native("AI Studio", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
