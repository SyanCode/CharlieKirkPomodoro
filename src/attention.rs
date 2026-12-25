//! Décide si l'utilisateur regarde l'écran, à partir des directions de regard successives.
//!
//! Au début de chaque session, il vient d'appuyer sur Démarrer : la direction de son regard à ce moment-là
//! sert de référence, ce qui compense une caméra posée sur le côté ou en hauteur.

use crate::gaze::Gaze;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Écarts tolérés par rapport à la référence, en degrés, à sensibilité normale.
const MAX_SIDE: f32 = 25.0;
const MAX_UP: f32 = 25.0;
const MAX_DOWN: f32 = 22.0;
/// Images nécessaires pour fixer la référence.
const CALIBRATION_FRAMES: usize = 10;
/// Une référence plus excentrée est ramenée ici : l'utilisateur regardait sans doute ailleurs.
const MAX_REFERENCE: f32 = 20.0;
/// Durée sur laquelle les images votent : une image mal jugée ne change rien.
const VOTE_WINDOW: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Calibrating,
    Looking,
    Aside,
    Down,
    Up,
    NoFace,
}

impl Verdict {
    pub fn is_looking(self) -> bool {
        matches!(self, Self::Calibrating | Self::Looking)
    }
}

#[derive(Default)]
pub struct Attention {
    samples: Vec<Gaze>,
    reference: Option<Gaze>,
    votes: VecDeque<(Instant, Verdict)>,
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values[values.len() / 2].clamp(-MAX_REFERENCE, MAX_REFERENCE)
}

impl Attention {
    /// `tolerance` multiplie les écarts autorisés (1 = normal).
    pub fn update(&mut self, gaze: Option<Gaze>, tolerance: f32, now: Instant) -> Verdict {
        let verdict = self.judge(gaze, tolerance);
        self.votes.push_back((now, verdict));
        while self.votes.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > VOTE_WINDOW) {
            self.votes.pop_front();
        }
        let looking = self.votes.iter().filter(|(_, v)| v.is_looking()).count();
        let majority_looking = looking * 2 >= self.votes.len();
        // La raison affichée est la plus récente qui va dans le sens de la majorité.
        self.votes.iter().rev().map(|(_, v)| *v).find(|v| v.is_looking() == majority_looking).unwrap_or(verdict)
    }

    fn judge(&mut self, gaze: Option<Gaze>, tolerance: f32) -> Verdict {
        let Some(gaze) = gaze else { return Verdict::NoFace };
        let Some(reference) = self.reference else {
            self.samples.push(gaze);
            if self.samples.len() >= CALIBRATION_FRAMES {
                self.reference = Some(Gaze {
                    side: median(self.samples.iter().map(|g| g.side).collect()),
                    up: median(self.samples.iter().map(|g| g.up).collect()),
                });
            }
            return Verdict::Calibrating;
        };
        let (side, up) = (gaze.side - reference.side, gaze.up - reference.up);
        if side.abs() > MAX_SIDE * tolerance {
            Verdict::Aside
        } else if up < -MAX_DOWN * tolerance {
            Verdict::Down
        } else if up > MAX_UP * tolerance {
            Verdict::Up
        } else {
            Verdict::Looking
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(100);

    fn at(side: f32, up: f32) -> Option<Gaze> {
        Some(Gaze { side, up })
    }

    /// Envoie `count` images identiques et renvoie le dernier verdict.
    fn feed(a: &mut Attention, now: &mut Instant, gaze: Option<Gaze>, count: usize) -> Verdict {
        let mut last = Verdict::Calibrating;
        for _ in 0..count {
            *now += FRAME;
            last = a.update(gaze, 1.0, *now);
        }
        last
    }

    #[test]
    fn turning_away_from_the_reference_is_detected() {
        let (mut a, mut now) = (Attention::default(), Instant::now());
        // Caméra posée sur le côté : regarder l'écran donne 15° de côté.
        assert_eq!(feed(&mut a, &mut now, at(15.0, -5.0), CALIBRATION_FRAMES), Verdict::Calibrating);
        assert_eq!(feed(&mut a, &mut now, at(30.0, -5.0), 10), Verdict::Looking);
        assert_eq!(feed(&mut a, &mut now, at(-15.0, -5.0), 10), Verdict::Aside);
        assert_eq!(feed(&mut a, &mut now, at(15.0, -35.0), 10), Verdict::Down);
        assert_eq!(feed(&mut a, &mut now, at(15.0, 30.0), 10), Verdict::Up);
        assert_eq!(feed(&mut a, &mut now, None, 10), Verdict::NoFace);
        assert_eq!(feed(&mut a, &mut now, at(15.0, -5.0), 10), Verdict::Looking);
    }

    #[test]
    fn a_single_odd_frame_changes_nothing() {
        let (mut a, mut now) = (Attention::default(), Instant::now());
        feed(&mut a, &mut now, at(0.0, 0.0), CALIBRATION_FRAMES + 10);
        assert_eq!(feed(&mut a, &mut now, None, 1), Verdict::Looking);
        feed(&mut a, &mut now, at(50.0, 0.0), 10);
        assert_eq!(feed(&mut a, &mut now, at(0.0, 0.0), 1), Verdict::Aside);
    }

    #[test]
    fn looking_elsewhere_at_start_does_not_become_the_reference() {
        let (mut a, mut now) = (Attention::default(), Instant::now());
        feed(&mut a, &mut now, at(60.0, 0.0), CALIBRATION_FRAMES + 10);
        assert_eq!(feed(&mut a, &mut now, at(60.0, 0.0), 10), Verdict::Aside);
        assert_eq!(feed(&mut a, &mut now, at(0.0, 0.0), 10), Verdict::Looking);
    }

    #[test]
    fn tolerance_widens_the_limits() {
        let mut a = Attention { reference: Some(Gaze::default()), ..Default::default() };
        assert_eq!(a.judge(at(30.0, 0.0), 1.0), Verdict::Aside);
        assert_eq!(a.judge(at(30.0, 0.0), 1.4), Verdict::Looking);
        assert_eq!(a.judge(at(20.0, 0.0), 0.7), Verdict::Aside);
    }
}
