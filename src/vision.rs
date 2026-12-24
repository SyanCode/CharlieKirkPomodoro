//! Capture webcam + détection de visage de face (SeetaFace via `rustface`).
//!
//! Le détecteur ne reconnaît que les visages à peu près de face : si tu tournes la tête,
//! baisses la tête ou quittes l'écran, plus aucun visage n'est trouvé => "tu détournes le regard".

use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType};
use nokhwa::Camera;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MODEL: &[u8] = include_bytes!("../assets/seeta_fd_frontal_v1.0.bin");
/// Largeur max de l'image analysée (la capture est sous-échantillonnée).
const TARGET_WIDTH: u32 = 320;
/// Score minimal SeetaFace pour accepter un visage.
const MIN_SCORE: f64 = 2.0;
const FRAME_INTERVAL: Duration = Duration::from_millis(66);
/// Une caméra qui s'allume donne d'abord des images sombres : on ne juge pas tout de suite.
const WARM_UP: Duration = Duration::from_millis(1500);
/// Sans nouvelle image depuis ce délai, l'information n'est plus fiable.
const STALE: Duration = Duration::from_secs(3);
/// Erreurs d'affilée tolérées avant d'abandonner (une image corrompue isolée est banale).
const MAX_ERRORS: u32 = 10;
/// Temps laissé à la session précédente pour rendre la caméra.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Preview {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

#[derive(Clone, PartialEq)]
pub enum CamStatus {
    Starting,
    Running,
    Error(String),
}

pub struct Shared {
    pub status: CamStatus,
    /// Un visage de face est visible.
    looking: bool,
    last_frame: Option<Instant>,
    pub preview: Option<Preview>,
}

impl Shared {
    /// L'utilisateur est-il face à l'écran ? En cas de doute (caméra muette), oui.
    pub fn is_looking(&self, now: Instant) -> bool {
        self.looking || self.last_frame.is_none_or(|t| now.saturating_duration_since(t) > STALE)
    }
}

pub struct Vision {
    pub shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// Une caméra branchée : numéro à passer à `Vision::start` et nom lisible.
pub type CameraList = Arc<Mutex<Option<Vec<(u32, String)>>>>;

/// Liste les caméras en arrière-plan (l'énumération peut être lente).
pub fn list_cameras(ctx: eframe::egui::Context, slot: CameraList) {
    *slot.lock().unwrap() = None;
    std::thread::spawn(move || {
        let found = nokhwa::query(ApiBackend::Auto).unwrap_or_default();
        let mut list: Vec<(u32, String)> =
            found.iter().filter_map(|c| Some((c.index().as_index().ok()?, c.human_name()))).collect();
        list.sort();
        *slot.lock().unwrap() = Some(list);
        ctx.request_repaint();
    });
}

impl Vision {
    /// `previous` : thread de la session précédente, qui doit avoir rendu la caméra avant qu'on la rouvre.
    pub fn start(ctx: eframe::egui::Context, camera: u32, previous: Option<JoinHandle<()>>) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            status: CamStatus::Starting,
            looking: true,
            last_frame: None,
            preview: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (shared, stop) = (shared.clone(), stop.clone());
            std::thread::spawn(move || {
                wait_release(previous);
                if let Err(e) = run(&ctx, camera, &shared, &stop) {
                    let mut s = shared.lock().unwrap();
                    s.status = CamStatus::Error(e);
                    s.looking = true; // sans caméra, on ne punit pas l'utilisateur
                    s.preview = None;
                    ctx.request_repaint();
                }
            })
        };
        Self { shared, stop, thread: Some(thread) }
    }

    /// Éteint la caméra ; le thread renvoyé se termine dès qu'elle est libérée.
    pub fn stop(mut self) -> Option<JoinHandle<()>> {
        self.thread.take()
    }
}

fn wait_release(previous: Option<JoinHandle<()>>) {
    let Some(thread) = previous else { return };
    let started = Instant::now();
    while !thread.is_finished() && started.elapsed() < RELEASE_TIMEOUT {
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Drop for Vision {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    ctx: &eframe::egui::Context,
    index: u32,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let model = rustface::read_model(Cursor::new(MODEL)).map_err(|e| format!("modèle: {e}"))?;
    let mut detector = rustface::create_detector_with_model(model);
    detector.set_min_face_size(40);
    detector.set_score_thresh(MIN_SCORE);
    detector.set_pyramid_scale_factor(0.8);
    detector.set_slide_window_step(4, 4);

    let wanted = CameraFormat::new_from(640, 480, FrameFormat::MJPEG, 30);
    let format = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(wanted));
    let mut camera = Camera::new(CameraIndex::Index(index), format)
        .map_err(|e| format!("Impossible d'ouvrir la caméra : {e}"))?;
    camera
        .open_stream()
        .map_err(|e| format!("Impossible de démarrer la caméra : {e}"))?;
    shared.lock().unwrap().status = CamStatus::Running;
    let opened = Instant::now();
    let mut errors = 0;

    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let img = match camera.frame().and_then(|f| f.decode_image::<RgbFormat>()) {
            Ok(img) => {
                errors = 0;
                img
            }
            Err(e) => {
                errors += 1;
                if errors >= MAX_ERRORS {
                    return Err(format!("La caméra ne répond plus : {e}"));
                }
                std::thread::sleep(FRAME_INTERVAL);
                continue;
            }
        };

        let (w, h) = (img.width(), img.height());
        let step = w.div_ceil(TARGET_WIDTH).max(1) as usize;
        let (sw, sh) = (w as usize / step, h as usize / step);
        let raw = img.as_raw();
        let mut gray = Vec::with_capacity(sw * sh);
        // Aperçu miroir (comme un selfie).
        let mut rgba = vec![255u8; sw * sh * 4];
        for y in 0..sh {
            for x in 0..sw {
                let i = ((y * step) * w as usize + x * step) * 3;
                let (r, g, b) = (u32::from(raw[i]), u32::from(raw[i + 1]), u32::from(raw[i + 2]));
                gray.push(((299 * r + 587 * g + 114 * b) / 1000) as u8);
                let o = (y * sw + (sw - 1 - x)) * 4;
                rgba[o..o + 3].copy_from_slice(&raw[i..i + 3]);
            }
        }

        let image = rustface::ImageData::new(&gray, sw as u32, sh as u32);
        let looking = detector.detect(&image).iter().any(|f| f.score() >= MIN_SCORE);

        {
            let mut s = shared.lock().unwrap();
            s.looking = looking || opened.elapsed() < WARM_UP;
            s.last_frame = Some(Instant::now());
            s.preview = Some(Preview { size: [sw, sh], rgba });
        }
        ctx.request_repaint();

        if let Some(wait) = FRAME_INTERVAL.checked_sub(started.elapsed()) {
            std::thread::sleep(wait);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_model_loads_and_blank_image_has_no_face() {
        let model = rustface::read_model(Cursor::new(MODEL)).expect("model");
        let mut d = rustface::create_detector_with_model(model);
        d.set_min_face_size(40);
        d.set_score_thresh(MIN_SCORE);
        let blank = vec![128u8; 320 * 240];
        let faces = d.detect(&rustface::ImageData::new(&blank, 320, 240));
        assert!(faces.is_empty());
    }

    #[test]
    fn a_silent_camera_never_counts_as_looking_away() {
        let now = Instant::now();
        let mut s = Shared { status: CamStatus::Running, looking: false, last_frame: None, preview: None };
        assert!(s.is_looking(now));
        s.last_frame = Some(now);
        assert!(!s.is_looking(now + Duration::from_secs(1)));
        assert!(s.is_looking(now + STALE + Duration::from_secs(1)));
    }
}
