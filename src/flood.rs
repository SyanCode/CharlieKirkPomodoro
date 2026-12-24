//! Le flood : memes, vidéos et musique affichés par-dessus tout l'écran.

use crate::audio::Audio;
use crate::memes::{Meme, Memes, CARD_TEXTS};
use crate::video::VideoPlayer;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Vec2};
use rand::Rng;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_ITEMS: usize = 80;
const MAX_VIDEOS: usize = 3;
const SPAWN_EVERY: Duration = Duration::from_millis(110);
/// Marge autour de la fenêtre de l'appli : elle doit rester lisible pour pouvoir tout arrêter.
const WINDOW_MARGIN: f32 = 24.0;

struct Item {
    meme: Meme,
    rect: Rect,
    angle: f32,
    hue: f32,
}

struct Clip {
    id: u64,
    player: VideoPlayer,
    tex: Option<egui::TextureHandle>,
}

/// Un élément prêt à dessiner.
struct Sprite {
    rect: Rect,
    angle: f32,
    look: Look,
}

enum Look {
    Picture(egui::TextureHandle),
    Card { text: &'static str, color: Color32 },
}

#[derive(Default)]
pub struct Flood {
    active: bool,
    items: Vec<Item>,
    clips: Vec<Clip>,
    next_clip_id: u64,
    /// Ce flood-ci utilise les vidéos (sinon : musique de fond si disponible).
    video_mode: bool,
    background: Option<rodio::Player>,
    last_spawn: Option<Instant>,
    /// Partagé avec la fenêtre du flood, qui se dessine indépendamment de la fenêtre principale.
    scene: Arc<Mutex<Vec<Sprite>>>,
}

/// Ce dont le flood a besoin pour choisir et jouer les memes.
pub struct Sources<'a> {
    pub memes: &'a mut Memes,
    pub audio: Option<&'a Audio>,
    pub ffmpeg: bool,
    pub volume: f32,
}

fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("flood")
}

fn screen_size(ctx: &egui::Context) -> Vec2 {
    ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::new(1920.0, 1080.0))
}

/// Le meme (penché de `angle`) empiète-t-il sur la zone à laisser libre ?
fn overlaps(rect: Rect, angle: f32, keep_clear: Option<Rect>) -> bool {
    let (sin, cos) = (angle.sin().abs(), angle.cos().abs());
    let size = rect.size();
    let bounds = Vec2::new(size.x * cos + size.y * sin, size.x * sin + size.y * cos);
    keep_clear.is_some_and(|k| k.expand(WINDOW_MARGIN).intersects(Rect::from_center_size(rect.center(), bounds)))
}

impl Flood {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn stop(&mut self) {
        *self = Self { next_clip_id: self.next_clip_id, ..Self::default() }; // arrête aussi les sons
    }

    /// Choisit le mode du flood : vidéos (avec leur son) ou musique de fond.
    /// S'il y a les deux, on alterne au hasard pour ne pas superposer deux sons.
    fn start(&mut self, src: &Sources) {
        self.active = true;
        let videos = src.ffmpeg && !src.memes.videos.is_empty();
        let music = src.audio.is_some() && !src.memes.audios.is_empty();
        self.video_mode = videos && (!music || rand::rng().random_bool(0.5));
        if !self.video_mode {
            if let (Some(audio), Some(path)) = (src.audio, src.memes.background_audio()) {
                self.background = audio.play_loop(&path, src.volume);
            }
        }
    }

    /// Fait vivre le flood : nouvelles images, images des vidéos. Le démarre si besoin.
    pub fn update(&mut self, ctx: &egui::Context, mut src: Sources, now: Instant) {
        if !self.active {
            self.start(&src);
        }
        for clip in &mut self.clips {
            if let Some(f) = clip.player.take_frame() {
                let img = egui::ColorImage::from_rgba_unmultiplied(f.size, &f.rgba);
                match &mut clip.tex {
                    Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                    None => {
                        clip.tex = Some(ctx.load_texture(format!("clip{}", clip.id), img, egui::TextureOptions::LINEAR));
                    }
                }
            }
        }
        if self.last_spawn.is_none_or(|t| now - t >= SPAWN_EVERY) {
            self.last_spawn = Some(now);
            let screen = screen_size(ctx);
            let window = ctx.input(|i| i.viewport().outer_rect);
            for _ in 0..2 {
                self.spawn(ctx, &mut src, screen, window);
            }
        }
        *self.scene.lock().unwrap() = self.sprites(ctx.input(|i| i.viewport().outer_rect));
        if ctx.input(|i| i.raw.viewports.contains_key(&viewport_id())) {
            ctx.request_repaint_of(viewport_id());
        } else {
            // Fenêtre principale réduite ou masquée : egui n'afficherait rien, donc le flood ne
            // s'ouvrirait jamais. On force un passage de l'interface pour créer sa fenêtre.
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        }
    }

    fn sprites(&self, window: Option<Rect>) -> Vec<Sprite> {
        let look = |item: &Item| match &item.meme {
            Meme::Image(tex) => Some(Look::Picture(tex.clone())),
            Meme::Video(id) => self.clips.iter().find(|c| c.id == *id)?.tex.clone().map(Look::Picture),
            Meme::Card(i) => Some(Look::Card {
                text: CARD_TEXTS[*i],
                color: egui::ecolor::Hsva::new(item.hue, 0.7, 0.45, 1.0).into(),
            }),
        };
        self.items
            .iter()
            .filter(|i| !overlaps(i.rect, i.angle, window))
            .filter_map(|i| Some(Sprite { rect: i.rect, angle: i.angle, look: look(i)? }))
            .collect()
    }

    /// Renvoie l'id d'une vidéo en cours de lecture (en démarre une nouvelle si besoin).
    fn pick_clip(&mut self, ctx: &egui::Context, src: &Sources) -> Option<u64> {
        let mut rng = rand::rng();
        if self.clips.is_empty() || (self.clips.len() < MAX_VIDEOS && rng.random_bool(0.3)) {
            let path = src.memes.random_video()?;
            let id = self.next_clip_id;
            self.next_clip_id += 1;
            let player = VideoPlayer::start(path, src.audio.map(Audio::mixer), src.volume, ctx.clone());
            self.clips.push(Clip { id, player, tex: None });
            return Some(id);
        }
        Some(self.clips[rng.random_range(0..self.clips.len())].id)
    }

    fn spawn(&mut self, ctx: &egui::Context, src: &mut Sources, screen: Vec2, window: Option<Rect>) {
        let mut rng = rand::rng();
        let video = if self.video_mode && rng.random_bool(0.5) { self.pick_clip(ctx, src) } else { None };
        let meme = match video {
            Some(id) => Meme::Video(id),
            None => src.memes.pick(ctx),
        };
        let aspect = match &meme {
            Meme::Image(t) => t.size_vec2().x / t.size_vec2().y.max(1.0),
            Meme::Card(_) => 4.0 / 3.0,
            Meme::Video(id) => self
                .clips
                .iter()
                .find(|c| c.id == *id)
                .and_then(|c| c.tex.as_ref())
                .map_or(16.0 / 9.0, |t| t.size_vec2().x / t.size_vec2().y.max(1.0)),
        };
        let angle = match meme {
            Meme::Image(_) => rng.random_range(-0.35..0.35_f32),
            _ => 0.0,
        };
        // Quelques essais pour trouver une place hors de la fenêtre de l'appli.
        for _ in 0..8 {
            let side = rng.random_range(160.0..440.0_f32);
            let size = if aspect >= 1.0 { Vec2::new(side, side / aspect) } else { Vec2::new(side * aspect, side) };
            let mut along = |screen: f32, item: f32| {
                let min = -item * 0.2;
                rng.random_range(min..(screen - item * 0.8).max(min + 1.0))
            };
            let rect = Rect::from_min_size(Pos2::new(along(screen.x, size.x), along(screen.y, size.y)), size);
            if overlaps(rect, angle, window) {
                continue;
            }
            if self.items.len() >= MAX_ITEMS {
                self.items.remove(0);
            }
            self.items.push(Item { meme, rect, angle, hue: rng.random_range(0.0..1.0) });
            return;
        }
    }

    /// Dessine le flood dans une fenêtre transparente, au premier plan, qui laisse passer les clics.
    pub fn show(&self, ctx: &egui::Context) {
        if !self.active {
            return;
        }
        let builder = egui::ViewportBuilder::default()
            .with_title("CharlieKirkPomodoro - flood")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            // Ne vole pas le clavier à l'appli en cours (Windows et macOS, puis X11).
            .with_active(false)
            .with_override_redirect(true)
            .with_position(Pos2::ZERO)
            .with_inner_size(screen_size(ctx));
        // « Deferred » et non « immediate » : cette dernière ne peut pas s'ouvrir quand la fenêtre
        // principale est réduite (eframe plante).
        let scene = self.scene.clone();
        ctx.show_viewport_deferred(viewport_id(), builder, move |ui, _class| {
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                for sprite in scene.lock().unwrap().iter() {
                    paint(ui, sprite);
                }
            });
        });
    }
}

fn paint(ui: &egui::Ui, sprite: &Sprite) {
    let rect = sprite.rect;
    match &sprite.look {
        Look::Picture(tex) => {
            let image = egui::Image::new(tex).fit_to_exact_size(rect.size());
            image.rotate(sprite.angle, Vec2::splat(0.5)).paint_at(ui, rect);
        }
        Look::Card { text, color } => {
            ui.painter().rect_filled(rect, 8.0, *color);
            let font = FontId::proportional(rect.height() * 0.14);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, *text, font, Color32::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_window_is_kept_clear() {
        let window = Some(Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::splat(200.0)));
        let at = |x| Rect::from_min_size(Pos2::new(x, 150.0), Vec2::new(100.0, 50.0));
        assert!(overlaps(at(250.0), 0.0, window));
        assert!(overlaps(at(310.0), 0.0, window)); // dans la marge
        assert!(!overlaps(at(400.0), 0.0, window));
        assert!(!overlaps(at(250.0), 0.0, None));
    }
}
