//! Statistiques locales, jour par jour (jamais envoyées).

use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub sessions: u32,
    pub focus_secs: f64,
    pub distractions: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    /// Clé : date locale `AAAA-MM-JJ`.
    days: BTreeMap<String, Day>,
}

fn key(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

impl Stats {
    pub fn day(&self, date: NaiveDate) -> Day {
        self.days.get(&key(date)).copied().unwrap_or_default()
    }

    pub fn day_mut(&mut self, date: NaiveDate) -> &mut Day {
        self.days.entry(key(date)).or_default()
    }

    pub fn total_sessions(&self) -> u32 {
        self.days.values().map(|d| d.sessions).sum()
    }

    /// Jours consécutifs avec au moins une session. Aujourd'hui n'interrompt pas la série tant qu'il n'est pas fini.
    pub fn streak(&self, today: NaiveDate) -> u32 {
        let mut n = 0;
        let mut date = today;
        loop {
            if self.day(date).sessions > 0 {
                n += 1;
            } else if date != today {
                return n;
            }
            match date.checked_sub_days(Days::new(1)) {
                Some(d) => date = d,
                None => return n,
            }
        }
    }
}

/// « 45 min », « 1 h 05 ».
pub fn format_focus(secs: f64) -> String {
    let min = (secs / 60.0) as u64;
    if min < 60 { format!("{min} min") } else { format!("{} h {:02}", min / 60, min % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streak_counts_consecutive_days() {
        let d = |n| NaiveDate::from_ymd_opt(2026, 3, n).unwrap();
        let mut s = Stats::default();
        assert_eq!(s.streak(d(5)), 0);
        for n in [1, 3, 4] {
            s.day_mut(d(n)).sessions = 1;
        }
        assert_eq!(s.streak(d(5)), 2); // rien encore aujourd'hui : la série tient
        s.day_mut(d(5)).sessions = 2;
        assert_eq!(s.streak(d(5)), 3);
        assert_eq!(s.streak(d(7)), 0);
        assert_eq!(s.total_sessions(), 5);
    }

    #[test]
    fn formats_focus_time() {
        assert_eq!(format_focus(59.0), "0 min");
        assert_eq!(format_focus(45.0 * 60.0), "45 min");
        assert_eq!(format_focus(65.0 * 60.0), "1 h 05");
    }
}
