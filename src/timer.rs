//! Logique du Pomodoro, indépendante de l'interface.

use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Work,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Work => "TRAVAIL",
            Phase::ShortBreak => "PAUSE",
            Phase::LongBreak => "PAUSE LONGUE",
        }
    }

    pub fn is_break(self) -> bool {
        self != Phase::Work
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Durations {
    pub work_min: u32,
    pub short_break_min: u32,
    pub long_break_min: u32,
    /// Nombre de sessions de travail avant une pause longue.
    pub sessions_per_cycle: u32,
    /// Enchaîne la phase suivante sans attendre un clic.
    pub auto_start: bool,
}

pub struct Pomodoro {
    phase: Phase,
    pub running: bool,
    config: Durations,
    remaining: Duration,
    /// Sessions terminées dans le cycle en cours.
    done: u32,
}

impl Pomodoro {
    pub fn new(config: Durations) -> Self {
        let mut p = Self { phase: Phase::Work, running: false, config, remaining: Duration::ZERO, done: 0 };
        p.remaining = p.phase_len();
        p
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn done_in_cycle(&self) -> u32 {
        self.done
    }

    fn phase_len(&self) -> Duration {
        let min = match self.phase {
            Phase::Work => self.config.work_min,
            Phase::ShortBreak => self.config.short_break_min,
            Phase::LongBreak => self.config.long_break_min,
        };
        Duration::from_secs(u64::from(min.max(1)) * 60)
    }

    /// Secondes restantes, arrondies au supérieur (25:00 affiché dès le départ).
    pub fn remaining_secs(&self) -> u64 {
        self.remaining.as_millis().div_ceil(1000) as u64
    }

    /// Part écoulée de la phase, de 0 à 1.
    pub fn progress(&self) -> f32 {
        1.0 - (self.remaining.as_secs_f32() / self.phase_len().as_secs_f32()).clamp(0.0, 1.0)
    }

    /// La phase en cours a-t-elle déjà commencé à s'écouler ?
    pub fn started(&self) -> bool {
        self.remaining != self.phase_len()
    }

    pub fn toggle(&mut self) {
        self.running = !self.running;
    }

    /// Revient au début d'un cycle complet.
    pub fn reset(&mut self) {
        *self = Self::new(self.config);
    }

    /// Applique de nouveaux réglages. Une phase déjà entamée garde le temps écoulé.
    pub fn configure(&mut self, config: Durations) {
        let elapsed = self.phase_len().saturating_sub(self.remaining);
        self.config = config;
        // Au moins une seconde : réduire la durée ne doit pas « terminer » une session.
        self.remaining = self.phase_len().saturating_sub(elapsed).max(Duration::from_secs(1));
        self.done = self.done.min(config.sessions_per_cycle.saturating_sub(1));
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.remaining = self.phase_len();
    }

    /// Passe à la phase suivante. Une session sautée ne compte pas dans le cycle.
    pub fn skip(&mut self) {
        let next = if self.phase.is_break() { Phase::Work } else { Phase::ShortBreak };
        self.enter(next);
    }

    /// Fait avancer le temps. Renvoie la phase qui vient de se terminer, s'il y en a une.
    pub fn advance(&mut self, dt: Duration) -> Option<Phase> {
        if !self.running {
            return None;
        }
        if dt < self.remaining {
            self.remaining -= dt;
            return None;
        }
        let ended = self.phase;
        let next = if ended.is_break() {
            Phase::Work
        } else {
            self.done += 1;
            if self.done >= self.config.sessions_per_cycle.max(1) {
                self.done = 0;
                Phase::LongBreak
            } else {
                Phase::ShortBreak
            }
        };
        self.enter(next);
        self.running = self.config.auto_start;
        Some(ended)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: Durations =
        Durations { work_min: 25, short_break_min: 5, long_break_min: 15, sessions_per_cycle: 4, auto_start: true };

    fn mins(m: u64) -> Duration {
        Duration::from_secs(m * 60)
    }

    #[test]
    fn does_not_advance_when_paused() {
        let mut p = Pomodoro::new(CONFIG);
        assert_eq!(p.advance(mins(1)), None);
        assert_eq!(p.remaining_secs(), 25 * 60);
        assert!(!p.started());
    }

    #[test]
    fn switches_to_break_then_back() {
        let mut p = Pomodoro::new(CONFIG);
        p.toggle();
        assert_eq!(p.advance(Duration::from_secs(25 * 60 - 1)), None);
        assert_eq!(p.remaining_secs(), 1);
        assert_eq!(p.advance(Duration::from_secs(1)), Some(Phase::Work));
        assert_eq!((p.phase(), p.remaining_secs()), (Phase::ShortBreak, 5 * 60));
        assert_eq!(p.advance(mins(5)), Some(Phase::ShortBreak));
        assert_eq!(p.phase(), Phase::Work);
    }

    #[test]
    fn long_break_after_a_full_cycle() {
        let mut p = Pomodoro::new(CONFIG);
        p.toggle();
        for n in 1..4 {
            p.advance(mins(25));
            assert_eq!((p.phase(), p.done_in_cycle()), (Phase::ShortBreak, n));
            p.advance(mins(5));
        }
        p.advance(mins(25));
        assert_eq!((p.phase(), p.done_in_cycle(), p.remaining_secs()), (Phase::LongBreak, 0, 15 * 60));
        p.advance(mins(15));
        assert_eq!(p.phase(), Phase::Work);
    }

    #[test]
    fn waits_for_a_click_without_auto_start() {
        let mut p = Pomodoro::new(Durations { auto_start: false, ..CONFIG });
        p.toggle();
        p.advance(mins(25));
        assert_eq!((p.phase(), p.running), (Phase::ShortBreak, false));
    }

    #[test]
    fn skipping_work_does_not_count_as_done() {
        let mut p = Pomodoro::new(CONFIG);
        p.skip();
        assert_eq!((p.phase(), p.done_in_cycle()), (Phase::ShortBreak, 0));
        p.skip();
        assert_eq!(p.phase(), Phase::Work);
    }

    #[test]
    fn new_durations_keep_elapsed_time() {
        let mut p = Pomodoro::new(CONFIG);
        p.toggle();
        p.advance(mins(10));
        p.configure(Durations { work_min: 30, ..CONFIG });
        assert_eq!(p.remaining_secs(), 20 * 60);
        p.configure(Durations { work_min: 5, ..CONFIG });
        assert_eq!((p.phase(), p.remaining_secs()), (Phase::Work, 1));
    }

    #[test]
    fn reset_restores_a_fresh_cycle() {
        let mut p = Pomodoro::new(CONFIG);
        p.toggle();
        p.advance(mins(25));
        p.reset();
        assert_eq!((p.phase(), p.running, p.done_in_cycle(), p.remaining_secs()), (Phase::Work, false, 0, 1500));
    }
}
