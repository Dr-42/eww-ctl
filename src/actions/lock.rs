use std::process::Command;

/// Lock the screen with hyprlock. Shared by the top-level `lock` command
/// and the powertray `lock` action, so hypridle and the bar's power menu
/// both go through one entry point.
///
/// hyprlock blocks until the session is unlocked; the command waits for
/// it. A missing or failing hyprlock warns on stderr instead of panicking
/// (hyprlock arrives with the hyprlock system package, so it may not be
/// installed yet).
pub fn lock() {
    match Command::new("hyprlock").status() {
        Ok(status) if !status.success() => {
            eprintln!("eww-ctl: hyprlock exited with {status}");
        }
        Err(e) => {
            eprintln!("eww-ctl: could not run hyprlock: {e}");
        }
        _ => {}
    }
}