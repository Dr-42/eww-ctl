use rand::seq::SliceRandom;
use std::process::Command;

pub fn get_image() -> String {
    let home = std::env::var("HOME").expect("HOME not set");
    let wallpapers_dir = format!("{}/dotfiles/Wallpapers", home);

    // No wallpapers directory (or an empty one): nothing to theme, print
    // nothing instead of panicking.
    let Ok(entries) = std::fs::read_dir(&wallpapers_dir) else {
        return String::new();
    };
    let wallpapers: Vec<_> = entries
        .filter_map(|f| f.ok())
        .filter(|f| f.path().is_file())
        .collect();
    let Some(wallpaper) = wallpapers.choose(&mut rand::thread_rng()) else {
        return String::new();
    };
    let wallpaper = wallpaper.path().display().to_string();

    let color_data = super::getcss::ColorData::init(&wallpaper);
    let eww_css = super::getcss::get_eww_css(&color_data);

    let arg = format!("getcss={eww_css}");

    // Bare "eww": resolved via PATH (the eww binary lives in the system
    // profile on NixOS). A missing or unresponsive daemon must not kill
    // the wallpaper poll.
    match Command::new("eww").args(["update", &arg]).output() {
        Ok(out) if !out.status.success() => {
            eprintln!(
                "eww-ctl: eww update failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Err(e) => eprintln!("eww-ctl: could not run eww: {e}"),
        _ => {}
    }

    let wofi_css = super::getcss::get_wofi_css(&color_data);

    let config_dir =
        std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| format!("{}/.config", home));
    let wofi_config = format!("{}/wofi/style.css", config_dir);

    if let Err(e) = std::fs::write(&wofi_config, wofi_css) {
        eprintln!("eww-ctl: could not write {wofi_config}: {e}");
    }

    wallpaper
}