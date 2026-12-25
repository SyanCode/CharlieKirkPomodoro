#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod attention;
mod audio;
mod defaults;
mod deps;
mod flood;
mod gaze;
mod guard;
mod memes;
mod proc;
mod settings;
mod stats;
mod store;
mod timer;
mod ui;
mod update;
mod video;
mod vision;

use eframe::egui;

/// Place le dossier de l'exécutable en tête du PATH : l'installateur y dépose yt-dlp et ffmpeg.
fn add_exe_dir_to_path() {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) else {
        return;
    };
    let mut paths = vec![dir];
    // Une appli lancée depuis le Finder n'hérite pas du PATH du terminal : ajoute Homebrew.
    #[cfg(target_os = "macos")]
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(std::path::PathBuf::from));
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    if let Ok(joined) = std::env::join_paths(paths) {
        std::env::set_var("PATH", joined);
    }
}

fn window_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .expect("icône intégrée")
        .to_rgba8();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

fn log_file() -> std::path::PathBuf {
    directories::ProjectDirs::from("com", "SyanCode", "CharlieKirkPomodoro")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(std::env::temp_dir)
        .join("log.txt")
}

/// Wayland interdit à une appli de se placer au premier plan ou de choisir sa position, ce dont le
/// flood a besoin : on passe par XWayland quand il est disponible.
fn prefer_x11() {
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) {
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("WAYLAND_SOCKET");
    }
}

/// Options graphiques. Sous Windows, wgpu ne sait rendre une fenêtre transparente qu'avec DirectX 12
/// et DirectComposition : sans ça, le flood serait un écran noir. OpenGL reste en secours.
fn graphics_options() -> eframe::WgpuConfiguration {
    #[allow(unused_mut)]
    let mut config = eframe::WgpuConfiguration::default();
    #[cfg(windows)]
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        use eframe::wgpu::{Backends, Dx12SwapchainKind};
        setup.instance_descriptor.backends = Backends::from_env().unwrap_or(Backends::DX12 | Backends::GL);
        setup.instance_descriptor.backend_options.dx12.presentation_system = Dx12SwapchainKind::DxgiFromVisual;
    }
    config
}

/// Écrit dans `log.txt` (l'appli n'a pas de console sous Windows).
fn log(msg: &str) {
    let path = log_file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, format!("{msg}\n"));
}

/// Affiche l'erreur à l'utilisateur (Windows : boîte de dialogue ; ailleurs : stderr).
fn show_fatal(msg: &str) {
    eprintln!("{msg}");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let text = format!("{msg}\n\nDétails : {}", log_file().display()).replace('\'', " ");
        let _ = std::process::Command::new("powershell")
            .creation_flags(0x0800_0000)
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "Add-Type -AssemblyName PresentationFramework; \
                     [System.Windows.MessageBox]::Show('{text}', 'CharlieKirkPomodoro')"
                ),
            ])
            .status();
    }
}

fn main() -> eframe::Result {
    add_exe_dir_to_path();
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("Plantage : {info}\n{}", std::backtrace::Backtrace::force_capture());
        log(&msg);
        show_fatal(&format!("CharlieKirkPomodoro a planté : {info}"));
    }));
    log("démarrage");
    prefer_x11();

    #[cfg(target_os = "macos")]
    nokhwa::nokhwa_initialize(|_| {});

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CharlieKirkPomodoro")
            .with_icon(window_icon())
            .with_inner_size([460.0, 760.0])
            .with_min_inner_size([400.0, 520.0])
            // La fenêtre du flood n'est transparente que si la fenêtre principale l'autorise aussi.
            .with_transparent(true),
        wgpu_options: graphics_options(),
        ..Default::default()
    };
    let result = eframe::run_native("CharlieKirkPomodoro", options, Box::new(|_cc| Ok(Box::new(app::App::new()))));
    if let Err(e) = &result {
        log(&format!("Erreur au démarrage de la fenêtre : {e}"));
        show_fatal(&format!("Impossible d'ouvrir la fenêtre : {e}"));
    }
    result
}
