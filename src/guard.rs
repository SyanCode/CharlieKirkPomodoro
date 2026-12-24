//! Anti-rebond : évite de déclencher / couper le flood sur une détection isolée.

use std::time::{Duration, Instant};

const BACK_DELAY: Duration = Duration::from_millis(300);

#[derive(Default)]
pub struct AwayGuard {
    away_since: Option<Instant>,
    back_since: Option<Instant>,
    flooding: bool,
}

impl AwayGuard {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Depuis combien de temps l'utilisateur a quitté l'écran (zéro s'il est là).
    pub fn away_for(&self, now: Instant) -> Duration {
        self.away_since.map_or(Duration::ZERO, |t| now.duration_since(t))
    }

    /// `looking` : l'utilisateur est face à l'écran ; `delay` : tolérance avant le flood.
    /// Renvoie l'état du flood.
    pub fn update(&mut self, looking: bool, now: Instant, delay: Duration) -> bool {
        if looking {
            self.away_since = None;
            let since = *self.back_since.get_or_insert(now);
            if self.flooding && now.duration_since(since) >= BACK_DELAY {
                self.flooding = false;
            }
        } else {
            self.back_since = None;
            let since = *self.away_since.get_or_insert(now);
            if !self.flooding && now.duration_since(since) >= delay {
                self.flooding = true;
            }
        }
        self.flooding
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWAY_DELAY: Duration = Duration::from_millis(900);

    #[test]
    fn floods_after_delay_and_stops_after_return() {
        let t0 = Instant::now();
        let mut g = AwayGuard::default();
        assert!(!g.update(false, t0, AWAY_DELAY));
        assert!(!g.update(false, t0 + Duration::from_millis(500), AWAY_DELAY));
        assert!(g.update(false, t0 + AWAY_DELAY, AWAY_DELAY));
        assert!(g.update(true, t0 + Duration::from_secs(2), AWAY_DELAY));
        assert!(!g.update(true, t0 + Duration::from_secs(2) + BACK_DELAY, AWAY_DELAY));
    }

    #[test]
    fn short_glitch_does_not_flood() {
        let t0 = Instant::now();
        let mut g = AwayGuard::default();
        g.update(false, t0, AWAY_DELAY);
        g.update(true, t0 + Duration::from_millis(400), AWAY_DELAY);
        assert!(!g.update(false, t0 + Duration::from_millis(1000), AWAY_DELAY));
    }

    #[test]
    fn measures_absence_and_forgets_it_on_return() {
        let t0 = Instant::now();
        let mut g = AwayGuard::default();
        g.update(false, t0, AWAY_DELAY);
        assert_eq!(g.away_for(t0 + Duration::from_secs(5)), Duration::from_secs(5));
        g.update(true, t0 + Duration::from_secs(6), AWAY_DELAY);
        assert_eq!(g.away_for(t0 + Duration::from_secs(7)), Duration::ZERO);
    }
}
