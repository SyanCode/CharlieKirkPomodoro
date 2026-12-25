//! Réglages de l'utilisateur, conservés d'un lancement à l'autre.

use crate::store;
use crate::timer::Durations;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::path::Path;
use std::time::Duration;

pub const WORK_MIN: RangeInclusive<u32> = 1..=180;
pub const SHORT_BREAK_MIN: RangeInclusive<u32> = 1..=60;
pub const LONG_BREAK_MIN: RangeInclusive<u32> = 1..=120;
pub const SESSIONS: RangeInclusive<u32> = 1..=12;
pub const AWAY_SECS: RangeInclusive<f32> = 0.5..=15.0;
pub const ABSENCE_MIN: RangeInclusive<u32> = 1..=30;

/// À quel point il faut détourner le regard pour que ça compte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Low,
    Normal,
    High,
}

impl Sensitivity {
    pub const ALL: [Self; 3] = [Self::Low, Self::Normal, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Faible",
            Self::Normal => "Normale",
            Self::High => "Élevée",
        }
    }

    /// Multiplicateur des écarts de regard autorisés.
    pub fn tolerance(self) -> f32 {
        match self {
            Self::Low => 1.4,
            Self::Normal => 1.0,
            Self::High => 0.7,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub work_min: u32,
    pub short_break_min: u32,
    pub long_break_min: u32,
    pub sessions_per_cycle: u32,
    pub auto_start: bool,
    /// Sans surveillance, l'appli est un Pomodoro classique et la caméra reste éteinte.
    pub watch: bool,
    pub camera: u32,
    pub sensitivity: Sensitivity,
    /// Tolérance avant l'arrivée des memes.
    pub away_secs: f32,
    /// Met le minuteur en pause après cette absence.
    pub absence_min: u32,
    pub chime: bool,
    /// De 0 à 1.
    pub volume: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            work_min: 25,
            short_break_min: 5,
            long_break_min: 15,
            sessions_per_cycle: 4,
            auto_start: true,
            watch: true,
            camera: 0,
            sensitivity: Sensitivity::Normal,
            away_secs: 1.0,
            absence_min: 2,
            chime: true,
            volume: 0.8,
        }
    }
}

fn clamp<T: PartialOrd + Copy>(v: T, range: &RangeInclusive<T>) -> T {
    // Un NaN n'est comparable à rien : il retombe sur la borne basse.
    if v > *range.end() {
        *range.end()
    } else if v >= *range.start() {
        v
    } else {
        *range.start()
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        store::load::<Self>(path).unwrap_or_default().sanitized()
    }

    /// Ramène chaque valeur dans ses bornes (le fichier est modifiable à la main).
    fn sanitized(mut self) -> Self {
        self.work_min = clamp(self.work_min, &WORK_MIN);
        self.short_break_min = clamp(self.short_break_min, &SHORT_BREAK_MIN);
        self.long_break_min = clamp(self.long_break_min, &LONG_BREAK_MIN);
        self.sessions_per_cycle = clamp(self.sessions_per_cycle, &SESSIONS);
        self.away_secs = clamp(self.away_secs, &AWAY_SECS);
        self.absence_min = clamp(self.absence_min, &ABSENCE_MIN);
        self.volume = clamp(self.volume, &(0.0..=1.0));
        self
    }

    pub fn durations(&self) -> Durations {
        Durations {
            work_min: self.work_min,
            short_break_min: self.short_break_min,
            long_break_min: self.long_break_min,
            sessions_per_cycle: self.sessions_per_cycle,
            auto_start: self.auto_start,
        }
    }

    pub fn away_delay(&self) -> Duration {
        Duration::from_secs_f32(self.away_secs)
    }

    pub fn absence_limit(&self) -> Duration {
        Duration::from_secs(u64::from(self.absence_min) * 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_use_defaults_and_values_are_clamped() {
        let s: Settings = serde_json::from_str(r#"{"work_min": 0, "volume": 9.0, "away_secs": 3.0}"#).unwrap();
        let s = s.sanitized();
        assert_eq!((s.work_min, s.volume, s.away_secs), (1, 1.0, 3.0));
        assert_eq!(s.short_break_min, Settings::default().short_break_min);
        assert_eq!(clamp(f32::NAN, &AWAY_SECS), 0.5);
    }
}
