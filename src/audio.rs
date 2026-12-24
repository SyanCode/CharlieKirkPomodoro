//! Lecture audio (musique de fond) via rodio.

use rodio::buffer::SamplesBuffer;
use rodio::source::Source;
use rodio::mixer::Mixer;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use std::f32::consts::TAU;
use std::fs::File;
use std::num::NonZero;
use std::path::Path;

pub struct Audio {
    sink: MixerDeviceSink,
}

impl Audio {
    /// `None` si aucune sortie audio n'est disponible (l'appli fonctionne alors sans son).
    pub fn open() -> Option<Self> {
        DeviceSinkBuilder::open_default_sink().ok().map(|sink| Self { sink })
    }

    pub fn mixer(&self) -> Mixer {
        self.sink.mixer().clone()
    }

    /// Joue un fichier audio en boucle jusqu'à ce que le `Player` soit arrêté ou lâché.
    pub fn play_loop(&self, path: &Path, volume: f32) -> Option<Player> {
        let source = Decoder::try_from(File::open(path).ok()?).ok()?;
        let player = Player::connect_new(self.sink.mixer());
        player.set_volume(volume);
        player.append(source.repeat_infinite());
        Some(player)
    }

    /// Petit carillon de fin de phase : montant pour la pause, descendant pour le travail.
    pub fn chime(&self, to_break: bool, volume: f32) {
        let notes = if to_break { [523.25, 659.25, 783.99] } else { [783.99, 659.25, 523.25] };
        let player = Player::connect_new(self.sink.mixer());
        player.set_volume(volume);
        player.append(SamplesBuffer::new(
            NonZero::new(1).unwrap(),
            NonZero::new(CHIME_RATE).unwrap(),
            chime_samples(&notes),
        ));
        player.detach();
    }
}

const CHIME_RATE: u32 = 44_100;

/// Notes sinusoïdales amorties, décalées de 0,22 s et qui se recouvrent.
fn chime_samples(notes: &[f32]) -> Vec<f32> {
    let rate = CHIME_RATE as f32;
    let (gap, ring) = ((0.22 * rate) as usize, (1.1 * rate) as usize);
    let mut out = vec![0.0_f32; gap * notes.len().saturating_sub(1) + ring];
    for (n, freq) in notes.iter().enumerate() {
        for i in 0..ring {
            let t = i as f32 / rate;
            let envelope = (t / 0.01).min(1.0) * (-4.5 * t).exp();
            out[n * gap + i] += 0.3 * envelope * (TAU * freq * t).sin();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime_is_audible_and_never_clips() {
        let s = chime_samples(&[523.25, 659.25, 783.99]);
        let peak = s.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.1 && peak <= 1.0, "peak {peak}");
        assert!(s.last().unwrap().abs() < 0.01);
    }
}
