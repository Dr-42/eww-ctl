use std::process::Command;

pub enum PowertrayAction {
    Lock,
    Sleep,
    Hibernate,
    Shutdown,
    Restart,
    Logout,
}

pub fn powertray(action: PowertrayAction) {
    match action {
        PowertrayAction::Lock => {
            super::lock::lock();
        }
        PowertrayAction::Sleep => {
            let mut process = Command::new("systemctl")
                .args(["suspend"])
                .spawn()
                .expect("failed to execute process");
            process.wait().unwrap();
        }
        PowertrayAction::Hibernate => {
            let mut process = Command::new("systemctl")
                .args(["hibernate"])
                .spawn()
                .expect("failed to execute process");
            process.wait().unwrap();
        }
        PowertrayAction::Shutdown => {
            let mut process = Command::new("shutdown")
                .args(["now"])
                .spawn()
                .expect("failed to execute process");
            process.wait().unwrap();
        }
        PowertrayAction::Restart => {
            let mut process = Command::new("reboot")
                .spawn()
                .expect("failed to execute process");
            process.wait().unwrap();
        }
        PowertrayAction::Logout => {
            let mut process = Command::new("hyprctl")
                .args(["dispatch", "exit"])
                .spawn()
                .expect("failed to execute process");
            process.wait().unwrap();
        }
    };
}
