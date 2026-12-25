//! Direction du regard à partir d'une image : visage (BlazeFace), repères 3D du visage, puis position des yeux.
//!
//! Modèles MediaPipe embarqués (voir `assets/models`), exécutés localement par `tract`.

use image::{imageops, RgbImage};
use std::io::Cursor;
use tract_onnx::prelude::*;

const DETECTOR: &[u8] = include_bytes!("../assets/models/face_detector.onnx");
const LANDMARKS: &[u8] = include_bytes!("../assets/models/face_landmarks_detector.onnx");
const BLENDSHAPES: &[u8] = include_bytes!("../assets/models/face_blendshapes.onnx");

const DETECTOR_SIZE: usize = 128;
const LANDMARKS_SIZE: usize = 256;
const MIN_FACE_SCORE: f32 = 0.5;
/// Le détecteur cadre serré : les repères ont besoin de voir tout le visage.
const FACE_MARGIN: f32 = 1.5;
/// Angle ajouté par des yeux complètement tournés, en degrés.
const EYE_RANGE: f32 = 40.0;

/// Repères attendus par le modèle des yeux, dans l'ordre (`face_blendshapes_graph.cc` de MediaPipe).
const EYE_MODEL_POINTS: [usize; 146] = [
    0, 1, 4, 5, 6, 7, 8, 10, 13, 14, 17, 21, 33, 37, 39, 40, 46, 52, 53, 54, 55, 58, 61, 63, 65, 66, 67, 70, 78, 80,
    81, 82, 84, 87, 88, 91, 93, 95, 103, 105, 107, 109, 127, 132, 133, 136, 144, 145, 146, 148, 149, 150, 152, 153,
    154, 155, 157, 158, 159, 160, 161, 162, 163, 168, 172, 173, 176, 178, 181, 185, 191, 195, 197, 234, 246, 249, 251,
    263, 267, 269, 270, 276, 282, 283, 284, 285, 288, 291, 293, 295, 296, 297, 300, 308, 310, 311, 312, 314, 317, 318,
    321, 323, 324, 332, 334, 336, 338, 356, 361, 362, 365, 373, 374, 375, 377, 378, 379, 380, 381, 382, 384, 385, 386,
    387, 388, 389, 390, 397, 398, 400, 402, 405, 409, 415, 454, 466, 468, 469, 470, 471, 472, 473, 474, 475, 476, 477,
];

/// Direction du regard en degrés, tête et yeux cumulés ; zéro = droit vers la caméra.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gaze {
    /// Positif vers la droite de l'image.
    pub side: f32,
    /// Positif vers le haut.
    pub up: f32,
}

/// Carré incliné autour du visage, en pixels.
struct Face {
    center: [f32; 2],
    size: f32,
    angle: f32,
}

pub struct Analyzer {
    detector: Arc<TypedRunnableModel>,
    landmarks: Arc<TypedRunnableModel>,
    eyes: Arc<TypedRunnableModel>,
}

fn load(bytes: &[u8], shape: &[usize]) -> TractResult<Arc<TypedRunnableModel>> {
    tract_onnx::onnx()
        .model_for_read(&mut Cursor::new(bytes))?
        .with_input_fact(0, f32::fact(shape).into())?
        .into_optimized()?
        .into_runnable()
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Couleur en un point quelconque (interpolation bilinéaire), noir hors de l'image.
fn sample(img: &RgbImage, x: f32, y: f32) -> [f32; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let mut out = [0.0; 3];
    for (px, wx) in [(x0, 1.0 - (x - x0)), (x0 + 1.0, x - x0)] {
        for (py, wy) in [(y0, 1.0 - (y - y0)), (y0 + 1.0, y - y0)] {
            if px >= 0.0 && py >= 0.0 && px < img.width() as f32 && py < img.height() as f32 {
                let p = img.get_pixel(px as u32, py as u32).0;
                for (o, c) in out.iter_mut().zip(p) {
                    *o += f32::from(c) * wx * wy;
                }
            }
        }
    }
    out
}

/// Centres des cases du détecteur, de 0 à 1 : 2 par case en 16x16, puis 6 par case en 8x8.
fn anchors() -> impl Iterator<Item = [f32; 2]> {
    [(16usize, 2usize), (8, 6)].into_iter().flat_map(|(grid, per_cell)| {
        (0..grid * grid * per_cell).map(move |i| {
            let cell = i / per_cell;
            [((cell % grid) as f32 + 0.5) / grid as f32, ((cell / grid) as f32 + 0.5) / grid as f32]
        })
    })
}

impl Analyzer {
    pub fn new() -> Result<Self, String> {
        let load = |bytes, shape: &[usize]| load(bytes, shape).map_err(|e| format!("Modèle illisible : {e}"));
        Ok(Self {
            detector: load(DETECTOR, &[1, DETECTOR_SIZE, DETECTOR_SIZE, 3])?,
            landmarks: load(LANDMARKS, &[1, LANDMARKS_SIZE, LANDMARKS_SIZE, 3])?,
            eyes: load(BLENDSHAPES, &[1, EYE_MODEL_POINTS.len(), 2])?,
        })
    }

    /// `None` : aucun visage exploitable.
    pub fn analyze(&self, img: &RgbImage) -> Result<Option<Gaze>, String> {
        self.try_analyze(img).map_err(|e| format!("Analyse impossible : {e}"))
    }

    fn try_analyze(&self, img: &RgbImage) -> TractResult<Option<Gaze>> {
        let Some(face) = self.find_face(img)? else { return Ok(None) };
        let Some(points) = self.find_landmarks(img, &face)? else { return Ok(None) };
        let (head, eyes) = (head_direction(&points), self.eye_direction(&points, &face)?);
        Ok(Some(Gaze { side: head.side + eyes.side, up: head.up + eyes.up }))
    }

    fn find_face(&self, img: &RgbImage) -> TractResult<Option<Face>> {
        // Image réduite et centrée dans un carré, sans la déformer.
        let (w, h) = (img.width() as f32, img.height() as f32);
        let side = w.max(h);
        let scale = DETECTOR_SIZE as f32 / side;
        let (sw, sh) = (((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1));
        let thumb = imageops::resize(img, sw, sh, imageops::FilterType::Triangle);
        let (left, top) = ((DETECTOR_SIZE - sw as usize) / 2, (DETECTOR_SIZE - sh as usize) / 2);
        let mut input = tract_ndarray::Array4::<f32>::from_elem((1, DETECTOR_SIZE, DETECTOR_SIZE, 3), -1.0);
        for (x, y, p) in thumb.enumerate_pixels() {
            for c in 0..3 {
                input[[0, top + y as usize, left + x as usize, c]] = f32::from(p.0[c]) / 127.5 - 1.0;
            }
        }
        let out = self.detector.run(tvec!(input.into_tensor().into()))?;
        let (boxes, scores) = (out[0].to_plain_array_view::<f32>()?, out[1].to_plain_array_view::<f32>()?);

        // Plusieurs personnes : la plus proche de l'écran (la plus grande) est l'utilisateur.
        let mut best: Option<Face> = None;
        for (i, anchor) in anchors().enumerate() {
            if sigmoid(scores[[0, i, 0]]) < MIN_FACE_SCORE {
                continue;
            }
            // Position en pixels de l'image d'origine d'une paire (x, y) du modèle.
            let at = |k: usize| {
                let to_image = |value: f32, anchor: f32, offset: usize| (value + anchor * DETECTOR_SIZE as f32 - offset as f32) / scale;
                [to_image(boxes[[0, i, k]], anchor[0], left), to_image(boxes[[0, i, k + 1]], anchor[1], top)]
            };
            let size = boxes[[0, i, 2]].max(boxes[[0, i, 3]]) / scale * FACE_MARGIN;
            if best.as_ref().is_none_or(|b| size > b.size) {
                let (eye_a, eye_b) = (at(4), at(6));
                best = Some(Face { center: at(0), size, angle: (eye_b[1] - eye_a[1]).atan2(eye_b[0] - eye_a[0]) });
            }
        }
        Ok(best)
    }

    /// Repères du visage redressé, dans un carré de `LANDMARKS_SIZE` (z augmente en s'éloignant de la caméra).
    fn find_landmarks(&self, img: &RgbImage, face: &Face) -> TractResult<Option<Vec<[f32; 3]>>> {
        let mut input = tract_ndarray::Array4::<f32>::zeros((1, LANDMARKS_SIZE, LANDMARKS_SIZE, 3));
        for y in 0..LANDMARKS_SIZE {
            for x in 0..LANDMARKS_SIZE {
                let [ix, iy] = face.to_image(x as f32 + 0.5, y as f32 + 0.5);
                for (c, v) in sample(img, ix - 0.5, iy - 0.5).into_iter().enumerate() {
                    input[[0, y, x, c]] = v / 255.0;
                }
            }
        }
        let out = self.landmarks.run(tvec!(input.into_tensor().into()))?;
        let present = out[1].to_plain_array_view::<f32>()?.iter().next().copied().unwrap_or(0.0);
        if present < MIN_FACE_SCORE {
            return Ok(None);
        }
        let values: Vec<f32> = out[0].to_plain_array_view::<f32>()?.iter().copied().collect();
        Ok(Some(values.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect()))
    }

    /// Part du regard due aux yeux seuls.
    fn eye_direction(&self, points: &[[f32; 3]], face: &Face) -> TractResult<Gaze> {
        let input = tract_ndarray::Array3::from_shape_fn((1, EYE_MODEL_POINTS.len(), 2), |(_, i, axis)| {
            let p = points[EYE_MODEL_POINTS[i]];
            face.to_image(p[0], p[1])[axis]
        });
        let out = self.eyes.run(tvec!(input.into_tensor().into()))?;
        let v: Vec<f32> = out[0].to_plain_array_view::<f32>()?.iter().copied().collect();
        // eyeLook : Down (11, 12), In (13, 14), Out (15, 16), Up (17, 18), chaque fois œil gauche puis droit.
        // La gauche de la personne est à droite de l'image.
        Ok(Gaze {
            side: (v[15] + v[14] - v[13] - v[16]) / 2.0 * EYE_RANGE,
            up: (v[17] + v[18] - v[11] - v[12]) / 2.0 * EYE_RANGE,
        })
    }
}

impl Face {
    /// Passe du carré redressé des repères à l'image d'origine.
    fn to_image(&self, x: f32, y: f32) -> [f32; 2] {
        let k = self.size / LANDMARKS_SIZE as f32;
        let (dx, dy) = (x * k - self.size / 2.0, y * k - self.size / 2.0);
        let (sin, cos) = self.angle.sin_cos();
        [self.center[0] + dx * cos - dy * sin, self.center[1] + dx * sin + dy * cos]
    }
}

/// Orientation de la tête : perpendiculaire au plan formé par les yeux et l'axe front-menton.
fn head_direction(points: &[[f32; 3]]) -> Gaze {
    let between = |a: usize, b: usize| [0, 1, 2].map(|i| points[b][i] - points[a][i]);
    let (across, down) = (between(33, 263), between(10, 152));
    // Produit vectoriel, orienté vers la caméra.
    let x = across[2] * down[1] - across[1] * down[2];
    let y = across[0] * down[2] - across[2] * down[0];
    let z = across[0] * down[1] - across[1] * down[0];
    Gaze { side: x.atan2(z).to_degrees(), up: (-y).atan2(x.hypot(z)).to_degrees() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_models_load_and_a_blank_image_has_no_face() {
        let analyzer = Analyzer::new().unwrap();
        let blank = RgbImage::from_pixel(640, 480, image::Rgb([128; 3]));
        assert_eq!(analyzer.analyze(&blank), Ok(None));
    }

    #[test]
    fn anchors_match_the_detector_output() {
        let all: Vec<_> = anchors().collect();
        assert_eq!(all.len(), 896);
        assert_eq!(all[0], [0.5 / 16.0; 2]);
        assert_eq!(all[895], [7.5 / 8.0; 2]);
    }

    /// Visage plat tourné de `side` degrés vers la droite de l'image et de `up` vers le haut.
    fn turned(side: f32, up: f32) -> Vec<[f32; 3]> {
        let ((ss, cs), (su, cu)) = (side.to_radians().sin_cos(), up.to_radians().sin_cos());
        let place = |x: f32, y: f32| {
            let (y, z) = (y * cu, -y * su); // regard vers le haut : le front s'éloigne
            [x * cs - z * ss, y, x * ss + z * cs]
        };
        let mut points = vec![[0.0; 3]; 478];
        (points[33], points[263]) = (place(-40.0, 0.0), place(40.0, 0.0));
        (points[10], points[152]) = (place(0.0, -70.0), place(0.0, 70.0));
        points
    }

    #[test]
    fn head_direction_follows_the_face() {
        for (side, up) in [(0.0, 0.0), (35.0, 0.0), (-35.0, 0.0), (0.0, 25.0), (0.0, -25.0)] {
            let g = head_direction(&turned(side, up));
            assert!((g.side - side).abs() < 0.1 && (g.up - up).abs() < 0.1, "{side} {up} -> {g:?}");
        }
    }
}
