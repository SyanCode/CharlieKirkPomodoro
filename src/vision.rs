//! Capture webcam : lit les images et fait juger la direction du regard (`gaze`, puis `attention`).

use crate::attention::{Attention, Verdict};
use crate::gaze::Analyzer;
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType};
use nokhwa::Camera;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Largeur max de l'aperçu affiché.
const PREVIEW_WIDTH: u32 = 320;
const ANALYSIS_INTERVAL: Duration = Duration::from_millis(80);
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
    verdict: Verdict,
    /// Multiplie les écarts de regard autorisés (voir `Attention::update`).
    pub tolerance: f32,
    last_frame: Option<Instant>,
    pub preview: Option<Preview>,
}

impl Shared {
    /// L'utilisateur est-il face à l'écran ? En cas de doute (caméra muette), oui.
    pub fn is_looking(&self, now: Instant) -> bool {
        self.verdict(now).is_looking()
    }

    pub fn verdict(&self, now: Instant) -> Verdict {
        let stale = self.last_frame.is_none_or(|t| now.saturating_duration_since(t) > STALE);
        if stale { Verdict::Looking } else { self.verdict }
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
            verdict: Verdict::Calibrating,
            tolerance: 1.0,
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
                    s.verdict = Verdict::Looking; // sans caméra, on ne punit pas l'utilisateur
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
    let analyzer = Analyzer::new()?;

    let wanted = CameraFormat::new_from(640, 480, FrameFormat::MJPEG, 30);
    let format = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(wanted));
    let mut camera = Camera::new(CameraIndex::Index(index), format)
        .map_err(|e| format!("Impossible d'ouvrir la caméra : {e}"))?;
    camera
        .open_stream()
        .map_err(|e| format!("Impossible de démarrer la caméra : {e}"))?;
    shared.lock().unwrap().status = CamStatus::Running;
    let opened = Instant::now();
    let mut attention = Attention::default();
    let mut analyzed: Option<Instant> = None;
    let mut errors = 0;

    while !stop.load(Ordering::Relaxed) {
        // On lit toutes les images, sinon la caméra en accumule et on juge le passé ; on n'en analyse qu'une partie.
        let frame = camera.frame();
        if frame.is_ok() && analyzed.is_some_and(|t| t.elapsed() < ANALYSIS_INTERVAL) {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let img = match frame.and_then(|f| f.decode_image::<RgbFormat>()) {
            Ok(img) => {
                errors = 0;
                img
            }
            Err(e) => {
                errors += 1;
                if errors >= MAX_ERRORS {
                    return Err(format!("La caméra ne répond plus : {e}"));
                }
                std::thread::sleep(ANALYSIS_INTERVAL);
                continue;
            }
        };
        analyzed = Some(Instant::now());
        // nokhwa n'utilise pas forcément la même version d'`image` que nous.
        let (w, h) = (img.width(), img.height());
        let Some(img) = image::RgbImage::from_raw(w, h, img.into_raw()) else { continue };

        let warm = opened.elapsed() >= WARM_UP;
        let gaze = if warm { analyzer.analyze(&img)? } else { None };
        let preview = preview(&img);
        {
            let mut s = shared.lock().unwrap();
            if warm {
                s.verdict = attention.update(gaze, s.tolerance, Instant::now());
            }
            s.last_frame = Some(Instant::now());
            s.preview = Some(preview);
        }
        ctx.request_repaint();
    }
    Ok(())
}

/// Aperçu réduit, en miroir (comme un selfie).
fn preview(img: &image::RgbImage) -> Preview {
    let step = img.width().div_ceil(PREVIEW_WIDTH).max(1);
    let (w, h) = (img.width() / step, img.height() / step);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in (0..w).rev() {
            let [r, g, b] = img.get_pixel(x * step, y * step).0;
            rgba.extend([r, g, b, 255]);
        }
    }
    Preview { size: [w as usize, h as usize], rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_mirrored() {
        let mut img = image::RgbImage::new(4, 2);
        img.put_pixel(0, 0, image::Rgb([9, 8, 7]));
        let p = preview(&img);
        assert_eq!(p.size, [4, 2]);
        assert_eq!(p.rgba[12..16], [9, 8, 7, 255]);
    }

    #[test]
    fn a_silent_camera_never_counts_as_looking_away() {
        let now = Instant::now();
        let mut s = Shared { status: CamStatus::Running, verdict: Verdict::Aside, tolerance: 1.0, last_frame: None, preview: None };
        assert!(s.is_looking(now));
        s.last_frame = Some(now);
        assert!(!s.is_looking(now + Duration::from_secs(1)));
        assert!(s.is_looking(now + STALE + Duration::from_secs(1)));
    }
}
