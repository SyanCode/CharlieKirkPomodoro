//! Interface de la fenêtre principale.

use crate::app::App;
use crate::settings::{self, Settings};
use crate::timer::Phase;
use crate::{defaults, deps, stats, update, vision};
use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, RichText, Sense, Stroke, Vec2};
use std::f32::consts::TAU;

const INK: Color32 = Color32::from_rgb(70, 62, 58);
const SOFT: Color32 = Color32::from_rgb(110, 100, 94);
const WARN: Color32 = Color32::from_rgb(160, 92, 20);
const OK: Color32 = Color32::from_rgb(50, 115, 72);
const RING: f32 = 230.0;

/// Palette douce : fond crème et corail pour le travail, vert sauge ou bleu pour les pauses.
fn palette(phase: Phase) -> (Color32, Color32) {
    match phase {
        Phase::Work => (Color32::from_rgb(250, 242, 232), Color32::from_rgb(190, 78, 62)),
        Phase::ShortBreak => (Color32::from_rgb(235, 245, 238), Color32::from_rgb(58, 122, 86)),
        Phase::LongBreak => (Color32::from_rgb(232, 241, 248), Color32::from_rgb(52, 108, 150)),
    }
}

fn small(text: impl Into<String>, color: Color32) -> RichText {
    RichText::new(text).size(12.0).color(color)
}

/// Boutons et champs dans les tons du fond, plutôt que le gris froid par défaut.
fn tint_widgets(ui: &mut egui::Ui, accent: Color32) {
    let widgets = &mut ui.visuals_mut().widgets;
    for (state, alpha) in [(&mut widgets.inactive, 0.14), (&mut widgets.hovered, 0.24), (&mut widgets.active, 0.34)] {
        state.weak_bg_fill = accent.gamma_multiply(alpha);
        state.bg_fill = accent.gamma_multiply(alpha);
        state.fg_stroke.color = INK;
    }
}

/// Encadré clair pour les messages qui demandent une décision.
fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(Color32::from_white_alpha(200)).corner_radius(12.0).inner_margin(12.0).show(ui, content);
    ui.add_space(8.0);
}

/// Rangée de largeur `width`, centrée.
fn centered_row(ui: &mut egui::Ui, width: f32, content: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
        content(ui);
    });
}

impl App {
    pub fn draw(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.shortcuts(ctx);
        let before = self.settings.clone();
        let (bg, accent) = palette(self.pomodoro.phase());
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg).inner_margin(16.0)).show(ui, |ui| {
            tint_widgets(ui, accent);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    self.update_banner(ui, ctx);
                    self.timer(ui, accent);
                    self.controls(ui, accent);
                    self.today(ui);
                    ui.add_space(8.0);
                    self.camera(ui);
                    ui.add_space(8.0);
                    self.defaults_offer(ui, ctx);
                });
                section(ui, "Réglages", |ui| self.settings_section(ui, ctx));
                section(ui, "Memes", |ui| self.memes_section(ui, ctx));
                section(ui, "Outils et mises à jour", |ui| self.tools_section(ui, ctx));
                section(ui, "À propos, vie privée et désinstallation", about_section);
            });
        });
        self.settings_edited(&before);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // Un élément sélectionné au clavier garde ses propres touches (Espace active un bouton).
        if ctx.memory(|m| m.focused().is_some()) || ctx.egui_wants_keyboard_input() {
            return;
        }
        let pressed = |key| ctx.input(|i| i.modifiers.is_none() && i.key_pressed(key));
        if pressed(Key::Space) {
            self.toggle();
        }
        if pressed(Key::S) {
            self.skip();
        }
        if pressed(Key::R) {
            self.reset();
        }
        if pressed(Key::Escape) {
            self.stop_test();
        }
    }

    fn timer(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(RING + 20.0), Sense::hover());
        let (center, radius) = (rect.center(), RING / 2.0);
        let secs = self.pomodoro.remaining_secs();
        let clock = format!("{:02}:{:02}", secs / 60, secs % 60);
        let label = self.pomodoro.phase().label();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{label}, {clock} restantes"))
        });

        let painter = ui.painter();
        let arc = |part: f32| -> Vec<Pos2> {
            let steps = (part * 180.0).ceil().max(2.0) as usize;
            (0..=steps)
                .map(|i| center + radius * Vec2::angled(part * TAU * i as f32 / steps as f32 - TAU / 4.0))
                .collect()
        };
        painter.line(arc(1.0), Stroke::new(8.0, accent.gamma_multiply(0.18)));
        let progress = self.pomodoro.progress();
        if progress > 0.0 {
            painter.line(arc(progress), Stroke::new(8.0, accent));
        }
        painter.text(center - Vec2::new(0.0, 46.0), Align2::CENTER_CENTER, label, FontId::proportional(15.0), accent);
        let size = if clock.len() > 5 { 50.0 } else { 60.0 };
        painter.text(center, Align2::CENTER_CENTER, clock, FontId::monospace(size), accent);

        // Un point par session du cycle.
        let total = self.settings.sessions_per_cycle;
        let gap = (120.0 / total as f32).min(18.0);
        let left = center.x - gap * (total - 1) as f32 / 2.0;
        for i in 0..total {
            let dot = Pos2::new(left + gap * i as f32, center.y + 50.0);
            if i < self.pomodoro.done_in_cycle() || self.pomodoro.phase() == Phase::LongBreak {
                painter.circle_filled(dot, 4.0, accent);
            } else {
                painter.circle_stroke(dot, 3.5, Stroke::new(1.5, accent.gamma_multiply(0.6)));
            }
        }
        response.on_hover_text(format!("Pause longue toutes les {total} sessions"));
    }

    fn controls(&mut self, ui: &mut egui::Ui, accent: Color32) {
        ui.add_space(6.0);
        centered_row(ui, 336.0, |ui| {
            let label = match (self.pomodoro.running, self.pomodoro.started()) {
                (true, _) => "Pause",
                (false, true) => "Reprendre",
                (false, false) => "Démarrer",
            };
            let main = egui::Button::new(RichText::new(label).size(15.0).strong().color(Color32::WHITE)).fill(accent);
            if ui.add_sized([130.0, 38.0], main).on_hover_text("Espace").clicked() {
                self.toggle();
            }
            if ui.add_sized([90.0, 38.0], egui::Button::new("Passer")).on_hover_text("Phase suivante (S)").clicked() {
                self.skip();
            }
            if ui.add_sized([100.0, 38.0], egui::Button::new("Réinitialiser")).on_hover_text("Nouveau cycle (R)").clicked()
            {
                self.reset();
            }
        });
        if let Some(notice) = &self.notice {
            ui.add_space(4.0);
            ui.label(RichText::new(notice).color(WARN));
        }
    }

    fn today(&self, ui: &mut egui::Ui) {
        let today = stats::today();
        let (day, streak) = (self.stats.day(today), self.stats.streak(today));
        let plural = |n: u32| if n > 1 { "s" } else { "" };
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!(
                "Aujourd'hui : {} session{} · {} de concentration · {} distraction{}",
                day.sessions,
                plural(day.sessions),
                stats::format_focus(day.focus_secs),
                day.distractions,
                plural(day.distractions),
            ))
            .color(INK),
        );
        let total = self.stats.total_sessions();
        if total > 0 {
            ui.label(small(
                format!("Série : {streak} jour{} · {total} session{} au total", plural(streak), plural(total)),
                SOFT,
            ));
        }
    }

    fn camera(&mut self, ui: &mut egui::Ui) {
        if let Some(tex) = &self.preview {
            let w = ui.available_width().min(220.0);
            let h = w * tex.size_vec2().y / tex.size_vec2().x.max(1.0);
            ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::new(w, h)).corner_radius(12.0));
        }
        let failed = self.camera_error().is_some();
        ui.label(RichText::new(self.status_line()).color(if failed { WARN } else { INK }));
        if failed && ui.button("Réessayer la caméra").clicked() {
            self.restart_camera();
        }
        if !failed && self.preview.is_some() {
            let hint = "À utiliser si tu regardes l'écran et que l'appli croit le contraire (ou l'inverse).";
            if ui.button("Recalibrer").on_hover_text(hint).clicked() {
                self.restart_camera();
            }
        }
    }

    fn update_banner(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let state = self.update.lock().unwrap().clone();
        match state {
            update::State::Available(release) => card(ui, |ui| {
                ui.label(
                    RichText::new(format!("Une nouvelle version est disponible : {}", release.version)).strong().color(INK),
                );
                ui.horizontal_wrapped(|ui| {
                    let label = if cfg!(windows) { "Télécharger et installer" } else { "Ouvrir la page de téléchargement" };
                    if ui.button(label).clicked() {
                        update::install(ctx.clone(), self.update.clone(), release.clone());
                    }
                    if ui.button("Plus tard").clicked() {
                        *self.update.lock().unwrap() = update::State::Idle;
                    }
                });
            }),
            update::State::Downloading => {
                ui.label(RichText::new("Téléchargement de la mise à jour…").color(INK));
            }
            update::State::Launched => {
                ui.label(RichText::new("L'installateur est lancé : ferme cette fenêtre pour terminer.").color(INK));
            }
            update::State::Error(e) if e.contains("navigateur") => {
                ui.label(small(e, SOFT));
            }
            _ => {}
        }
    }

    fn defaults_offer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.ask_defaults {
            card(ui, |ui| {
                ui.label(RichText::new("Ajouter quelques memes pour commencer ?").strong().color(INK));
                ui.label(small(
                    "Je peux télécharger des images, des vidéos et un morceau audio (quelques dizaines de Mo). \
                     Rien n'est téléchargé sans ton accord, et tu peux tout supprimer quand tu veux.",
                    SOFT,
                ));
                centered_row(ui, 220.0, |ui| {
                    if ui.button("Oui, télécharger").clicked() {
                        self.ask_defaults = false;
                        self.install_defaults(ctx);
                    }
                    if ui.button("Non merci").clicked() {
                        self.ask_defaults = false;
                        defaults::mark_done(&self.memes.dir);
                    }
                });
            });
        }
        let message = self.defaults.lock().unwrap().message.clone();
        if !message.is_empty() {
            ui.label(small(message, SOFT));
        }
    }

    fn settings_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let running = self.pomodoro.running;
        let s = &mut self.settings;
        ui.add_enabled_ui(!running, |ui| {
            egui::Grid::new("durees").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                let mut row = |label: &str, value: &mut u32, range, suffix: &str| {
                    let label = ui.label(RichText::new(label).color(INK));
                    ui.add(egui::DragValue::new(value).range(range).suffix(suffix)).labelled_by(label.id);
                    ui.end_row();
                };
                row("Travail", &mut s.work_min, settings::WORK_MIN, " min");
                row("Pause courte", &mut s.short_break_min, settings::SHORT_BREAK_MIN, " min");
                row("Pause longue", &mut s.long_break_min, settings::LONG_BREAK_MIN, " min");
                row("Sessions avant la pause longue", &mut s.sessions_per_cycle, settings::SESSIONS, "");
            });
        });
        if running {
            ui.label(small("Mets le minuteur en pause pour changer les durées.", SOFT));
        }
        ui.checkbox(&mut s.auto_start, "Enchaîner les phases automatiquement");
        ui.separator();

        ui.checkbox(&mut s.watch, "Surveiller avec la caméra (sinon : simple Pomodoro)");
        ui.add_enabled_ui(s.watch, |ui| {
            egui::Grid::new("surveillance").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                let label = ui.label(RichText::new("Sensibilité").color(INK));
                egui::ComboBox::from_id_salt("sensibilite")
                    .selected_text(s.sensitivity.label())
                    .show_ui(ui, |ui| {
                        for level in settings::Sensitivity::ALL {
                            ui.selectable_value(&mut s.sensitivity, level, level.label());
                        }
                    })
                    .response
                    .labelled_by(label.id);
                ui.end_row();
                let label = ui.label(RichText::new("Tolérance avant les memes").color(INK));
                ui.add(egui::Slider::new(&mut s.away_secs, settings::AWAY_SECS).step_by(0.5).suffix(" s"))
                    .labelled_by(label.id);
                ui.end_row();
                let label = ui.label(RichText::new("Pause auto après une absence de").color(INK));
                ui.add(egui::DragValue::new(&mut s.absence_min).range(settings::ABSENCE_MIN).suffix(" min"))
                    .labelled_by(label.id);
                ui.end_row();
            });
        });
        if s.watch {
            if !self.cameras_listed {
                self.cameras_listed = true;
                vision::list_cameras(ctx.clone(), self.cameras.clone());
            }
            self.camera_picker(ui, ctx);
        }
        ui.separator();

        let s = &mut self.settings;
        ui.checkbox(&mut s.chime, "Carillon à la fin de chaque phase");
        ui.horizontal(|ui| {
            let label = ui.label(RichText::new("Volume").color(INK));
            let mut percent = (s.volume * 100.0).round();
            let slider = egui::Slider::new(&mut percent, 0.0..=100.0).integer().suffix(" %");
            if ui.add(slider).labelled_by(label.id).changed() {
                s.volume = percent / 100.0;
            }
        });
        if self.audio.is_none() {
            ui.label(small("Aucune sortie audio détectée.", WARN));
        }
        if !running && ui.button("Rétablir les réglages d'origine").clicked() {
            self.settings = Settings::default();
        }
    }

    fn camera_picker(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let cameras = self.cameras.lock().unwrap().clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Caméra").color(INK));
            match cameras {
                None => {
                    ui.label(small("Recherche…", SOFT));
                    return;
                }
                Some(list) if list.is_empty() => {
                    ui.label(small("Aucune caméra détectée.", WARN));
                }
                Some(list) => {
                    let current = list.iter().find(|(i, _)| *i == self.settings.camera);
                    let text = current.map_or("Choisir…", |(_, name)| name.as_str());
                    egui::ComboBox::from_id_salt("camera").selected_text(text).truncate().show_ui(ui, |ui| {
                        for (index, name) in &list {
                            ui.selectable_value(&mut self.settings.camera, *index, name);
                        }
                    });
                }
            }
            if ui.button("Actualiser").clicked() {
                vision::list_cameras(ctx.clone(), self.cameras.clone());
            }
        });
    }

    fn memes_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            RichText::new(format!(
                "{} image(s), {} vidéo(s), {} audio dans ton dossier.",
                self.memes.image_count(),
                self.memes.videos.len(),
                self.memes.audios.len()
            ))
            .color(INK),
        );
        ui.label(small(
            "Images : png jpg gif webp · Vidéos (avec son) : mp4 webm mov mkv avi · Audio : mp3 wav ogg flac.\n\
             Les fichiers ajoutés sont pris en compte dès que tu reviens sur l'appli.",
            SOFT,
        ));
        let tools_checked = self.deps.lock().unwrap().is_some();
        if tools_checked && !self.memes.videos.is_empty() && !self.ffmpeg {
            ui.label(small("Les vidéos sont ignorées : ffmpeg ne fonctionne pas (voir « Outils et mises à jour »).", WARN));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Ouvrir le dossier").clicked() {
                self.memes.open_dir();
            }
            if self.testing() {
                if ui.button("Arrêter le test").clicked() {
                    self.stop_test();
                }
            } else if ui.button("Tester (5 s)").clicked() {
                self.test_flood();
            }
            let downloading = self.defaults.lock().unwrap().running;
            if ui.add_enabled(!downloading, egui::Button::new("Télécharger les memes par défaut")).clicked() {
                self.ask_defaults = false;
                self.install_defaults(ctx);
            }
        });
    }

    fn tools_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.deps.lock().unwrap().as_ref() {
            None => {
                ui.label(small("Vérification en cours…", SOFT));
            }
            Some(tools) => {
                for t in tools {
                    let (mark, color) = if t.ok { ("OK", OK) } else { ("Problème", WARN) };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(small(format!("{} : {mark}", t.name), color));
                        ui.label(small(&t.detail, SOFT));
                    });
                }
                if !deps::download_ready(tools) {
                    ui.label(small(
                        "Ces outils servent aux vidéos et au téléchargement des memes. \
                         Réinstalle l'appli avec l'installateur, ou installe-les à la main.",
                        SOFT,
                    ));
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Vérifier les outils").clicked() {
                deps::start(ctx.clone(), self.deps.clone());
            }
            if ui.button("Vérifier les mises à jour").clicked() {
                update::check(ctx.clone(), self.update.clone());
            }
        });
        match self.update.lock().unwrap().clone() {
            update::State::Checking => ui.label(small("Recherche de mises à jour…", SOFT)),
            update::State::UpToDate => {
                ui.label(small(format!("Tu as la dernière version ({}).", update::CURRENT), SOFT))
            }
            update::State::Error(e) => ui.label(small(e, WARN)),
            _ => ui.label(small(format!("Version {}", update::CURRENT), SOFT)),
        };
    }
}

fn section(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).color(INK)).show(ui, content);
}

fn about_section(ui: &mut egui::Ui) {
    ui.label(small(
        "La caméra n'est allumée que pendant une session de travail, uniquement pour savoir si tu \
         regardes l'écran. Aucune image n'est enregistrée ni envoyée. Tes réglages et statistiques restent sur cet \
         ordinateur. Au démarrage, l'appli demande seulement à GitHub quelle est la dernière version (aucune \
         donnée personnelle n'est envoyée).\n\n\
         Raccourcis : Espace (démarrer / pause), S (phase suivante), R (réinitialiser).\n\n\
         Désinstaller, sans rien casser :\n\
         • Windows : Paramètres > Applications > CharlieKirkPomodoro > Désinstaller\n\
         • macOS : glisse l'appli dans la corbeille\n\
         • Linux : sudo apt remove charliekirkpomodoro",
        SOFT,
    ));
}
