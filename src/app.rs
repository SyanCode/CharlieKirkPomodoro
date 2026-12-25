//! État de l'application et logique à chaque image (minuteur, caméra, flood), sans dessin.

use crate::attention::Verdict;
use crate::audio::Audio;
use crate::flood::{Flood, Sources};
use crate::guard::AwayGuard;
use crate::memes::Memes;
use crate::settings::Settings;
use crate::stats::{self, Stats};
use crate::timer::{Phase, Pomodoro};
use crate::vision::{self, CamStatus, Vision};
use crate::{defaults, deps, store, update};
use eframe::egui;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Au-delà, l'ordinateur était en veille : ce temps ne compte pas comme du travail.
const SLEEP_GAP: Duration = Duration::from_secs(120);
const TEST_LENGTH: Duration = Duration::from_secs(5);
const SAVE_STATS_EVERY: Duration = Duration::from_secs(60);
/// Attend la fin d'un glissement de curseur avant d'écrire les réglages.
const SAVE_SETTINGS_AFTER: Duration = Duration::from_millis(500);

pub struct App {
    pub settings: Settings,
    saved_settings: Settings,
    settings_changed_at: Option<Instant>,
    settings_path: PathBuf,
    pub stats: Stats,
    stats_path: PathBuf,
    stats_saved_at: Instant,

    pub audio: Option<Audio>,
    pub ffmpeg: bool,
    pub deps: deps::Shared,
    pub update: update::Shared,
    pub ask_defaults: bool,
    pub defaults: defaults::SharedProgress,
    pub memes: Memes,

    pub pomodoro: Pomodoro,
    guard: AwayGuard,
    flood: Flood,
    test_until: Option<Instant>,

    pub vision: Option<Vision>,
    /// Session caméra précédente, le temps qu'elle libère le périphérique.
    camera_thread: Option<JoinHandle<()>>,
    pub cameras: vision::CameraList,
    pub cameras_listed: bool,
    pub preview: Option<egui::TextureHandle>,

    /// Message ponctuel (pause automatique, erreur d'écriture…), effacé au prochain démarrage.
    pub notice: Option<String>,
    title: String,
    last_tick: Instant,
    was_focused: bool,
    started: bool,
}

impl App {
    pub fn new() -> Self {
        let dirs = directories::ProjectDirs::from("com", "SyanCode", "CharlieKirkPomodoro");
        let path = |dir: Option<PathBuf>, name: &str| dir.unwrap_or_default().join(name);
        let settings_path = path(dirs.as_ref().map(|d| d.config_dir().to_path_buf()), "settings.json");
        let stats_path = path(dirs.as_ref().map(|d| d.data_dir().to_path_buf()), "stats.json");
        let settings = Settings::load(&settings_path);
        let now = Instant::now();
        Self {
            saved_settings: settings.clone(),
            settings_changed_at: None,
            settings_path,
            stats: store::load(&stats_path).unwrap_or_default(),
            stats_path,
            stats_saved_at: now,
            audio: Audio::open(),
            ffmpeg: false, // renseigné par la vérification des outils (en arrière-plan)
            deps: Default::default(),
            update: Default::default(),
            ask_defaults: false,
            defaults: Default::default(),
            memes: Memes::load(),
            pomodoro: Pomodoro::new(settings.durations()),
            guard: AwayGuard::default(),
            flood: Flood::default(),
            test_until: None,
            vision: None,
            camera_thread: None,
            cameras: Default::default(),
            cameras_listed: false,
            preview: None,
            notice: None,
            title: String::new(),
            last_tick: now,
            was_focused: true,
            started: false,
            settings,
        }
    }

    /// Le minuteur tourne et c'est l'heure de travailler.
    fn working(&self) -> bool {
        self.pomodoro.running && self.pomodoro.phase() == Phase::Work
    }

    pub fn testing(&self) -> bool {
        self.test_until.is_some()
    }

    pub fn toggle(&mut self) {
        self.pomodoro.toggle();
        self.last_tick = Instant::now();
        self.notice = None;
    }

    pub fn reset(&mut self) {
        self.pomodoro.reset();
        self.notice = None;
    }

    pub fn skip(&mut self) {
        self.pomodoro.skip();
        self.notice = None;
    }

    pub fn test_flood(&mut self) {
        self.memes.refresh();
        self.test_until = Some(Instant::now() + TEST_LENGTH);
    }

    pub fn stop_test(&mut self) {
        self.test_until = None;
    }

    pub fn install_defaults(&mut self, ctx: &egui::Context) {
        defaults::install(self.memes.dir.clone(), ctx.clone(), self.defaults.clone());
    }

    /// Coupe la caméra ; `sync_camera` la rallume si elle est encore nécessaire.
    pub fn restart_camera(&mut self) {
        if let Some(v) = self.vision.take() {
            self.camera_thread = v.stop();
        }
        self.preview = None;
    }

    /// La caméra n'est allumée que pendant une session de travail surveillée.
    fn sync_camera(&mut self, ctx: &egui::Context) {
        let wanted = self.settings.watch && self.working();
        if wanted && self.vision.is_none() {
            self.vision = Some(Vision::start(ctx.clone(), self.settings.camera, self.camera_thread.take()));
        } else if !wanted && self.vision.is_some() {
            self.restart_camera();
        }
    }

    pub fn camera_error(&self) -> Option<String> {
        match &self.vision.as_ref()?.shared.lock().unwrap().status {
            CamStatus::Error(e) => Some(e.clone()),
            _ => None,
        }
    }

    pub fn status_line(&self) -> String {
        if let Some(v) = &self.vision {
            let s = v.shared.lock().unwrap();
            return match &s.status {
                CamStatus::Starting => "Démarrage de la caméra…".into(),
                CamStatus::Running => match s.verdict(Instant::now()) {
                    Verdict::Calibrating => "Regarde l'écran : je repère ta position…",
                    Verdict::Looking => "Tout va bien, continue comme ça.",
                    Verdict::Aside => "Tu regardes sur le côté : reviens à l'écran !",
                    Verdict::Down => "Tu regardes en bas : reviens à l'écran !",
                    Verdict::Up => "Tu regardes en l'air : reviens à l'écran !",
                    Verdict::NoFace => "Je ne vois plus ton visage : reviens devant l'écran !",
                }
                .into(),
                CamStatus::Error(e) => format!("{e}\nLe minuteur continue sans surveillance."),
            };
        }
        match (self.pomodoro.running, self.pomodoro.phase().is_break()) {
            (true, true) => "Souffle un peu : la caméra est éteinte.",
            (true, false) => "Surveillance désactivée.",
            (false, true) => "Appuie sur Démarrer pour lancer la pause.",
            (false, false) if self.pomodoro.started() => "En pause. La caméra est éteinte.",
            (false, false) => "Appuie sur Démarrer quand tu es prêt.",
        }
        .into()
    }

    fn phase_ended(&mut self, ctx: &egui::Context, ended: Phase) {
        if ended == Phase::Work {
            self.stats.day_mut(stats::today()).sessions += 1;
            self.save_stats();
        } else {
            self.memes.refresh();
        }
        if let Some(audio) = self.audio.as_ref().filter(|_| self.settings.chime) {
            audio.chime(ended == Phase::Work, self.settings.volume);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
    }

    fn save_stats(&mut self) {
        self.stats_saved_at = Instant::now();
        if let Err(e) = store::save(&self.stats_path, &self.stats) {
            self.notice = Some(format!("Statistiques non enregistrées : {e}"));
        }
    }

    fn save_settings(&mut self) {
        self.settings_changed_at = None;
        self.saved_settings = self.settings.clone();
        if let Err(e) = store::save(&self.settings_path, &self.settings) {
            self.notice = Some(format!("Réglages non enregistrés : {e}"));
        }
    }

    /// À appeler quand l'interface a pu modifier `settings`.
    pub fn settings_edited(&mut self, before: &Settings) {
        if self.settings == *before {
            return;
        }
        self.settings_changed_at = Some(Instant::now());
        if self.settings.durations() != before.durations() {
            self.pomodoro.configure(self.settings.durations());
        }
        if self.settings.camera != before.camera {
            self.restart_camera();
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = if self.pomodoro.running || self.pomodoro.started() {
            let secs = self.pomodoro.remaining_secs();
            let state = if self.pomodoro.running { self.pomodoro.phase().label() } else { "EN PAUSE" };
            format!("{:02}:{:02} {state} - CharlieKirkPomodoro", secs / 60, secs % 60)
        } else {
            "CharlieKirkPomodoro".into()
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn first_run(&mut self, ctx: &egui::Context) {
        ctx.set_theme(egui::Theme::Light);
        deps::start(ctx.clone(), self.deps.clone());
        update::check(ctx.clone(), self.update.clone());
        self.ask_defaults = !defaults::already_installed(&self.memes.dir);
    }

    /// Avance le minuteur, en écartant le temps passé en veille.
    fn advance_clock(&mut self, ctx: &egui::Context, now: Instant) {
        let dt = now - self.last_tick;
        self.last_tick = now;
        if dt > SLEEP_GAP && self.pomodoro.running {
            self.pomodoro.running = false;
            self.notice = Some("L'ordinateur s'est mis en veille : le minuteur est en pause.".into());
            return;
        }
        if self.working() && !self.flood.is_active() {
            self.stats.day_mut(stats::today()).focus_secs += dt.as_secs_f64();
        }
        if let Some(ended) = self.pomodoro.advance(dt) {
            self.phase_ended(ctx, ended);
        }
    }

    /// Décide si le flood doit tourner, à partir de la caméra.
    fn watch(&mut self, now: Instant) -> bool {
        let Some(vision) = self.vision.as_ref().filter(|_| self.pomodoro.running) else {
            self.guard.reset();
            return false;
        };
        let looking = {
            let mut shared = vision.shared.lock().unwrap();
            shared.tolerance = self.settings.sensitivity.tolerance();
            shared.is_looking(now)
        };
        let flooding = self.guard.update(looking, now, self.settings.away_delay());
        if self.guard.away_for(now) >= self.settings.absence_limit() {
            self.pomodoro.running = false;
            self.guard.reset();
            self.notice = Some(format!(
                "Tu es parti plus de {} min : le minuteur est en pause.",
                self.settings.absence_min
            ));
            return false;
        }
        flooding
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        if !self.started {
            self.started = true;
            self.first_run(ctx);
        }
        let now = Instant::now();
        if let Some(tools) = self.deps.lock().unwrap().as_ref() {
            self.ffmpeg = deps::video_ready(tools);
        }
        let downloaded = std::mem::take(&mut self.defaults.lock().unwrap().changed);
        // De retour sur l'appli : des memes ont pu être ajoutés dans le dossier entre-temps.
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(false);
        if downloaded || (focused && !self.was_focused) {
            self.memes.refresh();
        }
        self.was_focused = focused;

        self.advance_clock(ctx, now);
        self.sync_camera(ctx);
        if let Some(v) = &self.vision {
            if let Some(p) = v.shared.lock().unwrap().preview.take() {
                let img = egui::ColorImage::from_rgba_unmultiplied(p.size, &p.rgba);
                match &mut self.preview {
                    Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                    None => self.preview = Some(ctx.load_texture("cam", img, egui::TextureOptions::LINEAR)),
                }
            }
        }

        let away = self.watch(now);
        if self.test_until.is_some_and(|t| now >= t) {
            self.test_until = None;
        }
        if away && !self.flood.is_active() {
            self.stats.day_mut(stats::today()).distractions += 1;
        }
        if away || self.testing() {
            let sources = Sources {
                memes: &mut self.memes,
                audio: self.audio.as_ref(),
                ffmpeg: self.ffmpeg,
                volume: self.settings.volume,
            };
            self.flood.update(ctx, sources, now);
        } else if self.flood.is_active() {
            self.flood.stop();
        }

        if self.settings_changed_at.is_some_and(|t| now - t >= SAVE_SETTINGS_AFTER) {
            self.save_settings();
        }
        if self.pomodoro.running && now - self.stats_saved_at >= SAVE_STATS_EVERY {
            self.save_stats();
        }
        self.update_title(ctx);
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
        let delay = if self.flood.is_active() { 16 } else { 100 };
        ctx.request_repaint_after(Duration::from_millis(delay));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.draw(ui, &ctx);
        self.flood.show(&ctx);
    }

    fn on_exit(&mut self) {
        self.save_stats();
        if self.settings != self.saved_settings {
            self.save_settings();
        }
    }
}
