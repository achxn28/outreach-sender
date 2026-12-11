use tauri::AppHandle;

#[tauri::command]
pub(crate) async fn background_status(app: AppHandle) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || platform::status(&app.config().identifier))
        .await
        .map_err(|_| "Could not check background sends.".to_string())?
}

#[tauri::command]
pub(crate) async fn set_background_sends(app: AppHandle, enabled: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || platform::set(&app.config().identifier, enabled))
        .await
        .map_err(|_| "Could not change background sends.".to_string())?
}

#[cfg(target_os = "macos")]
mod platform {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use serde::Serialize;

    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct Agent<'a> {
        label: &'a str,
        program_arguments: [&'a str; 2],
        run_at_load: bool,
        start_interval: u32,
        process_type: &'a str,
        standard_error_path: &'a Path,
    }

    struct Service {
        domain: String,
        label: String,
        plist: PathBuf,
    }

    impl Service {
        fn new(identifier: &str) -> Result<Self, String> {
            let uid = Command::new("/usr/bin/id")
                .arg("-u")
                .output()
                .map_err(|error| error.to_string())?;
            let uid = String::from_utf8(uid.stdout).map_err(|error| error.to_string())?;
            let domain = format!(
                "gui/{}",
                uid.trim()
                    .parse::<u32>()
                    .map_err(|error| error.to_string())?
            );
            let label = format!("{identifier}.scheduled-outreach");
            let home = dirs::home_dir().ok_or("Could not locate your home directory.")?;
            let plist = home
                .join("Library/LaunchAgents")
                .join(format!("{label}.plist"));
            Ok(Self {
                domain,
                label,
                plist,
            })
        }

        fn target(&self) -> String {
            format!("{}/{}", self.domain, self.label)
        }

        fn status(&self) -> Result<bool, String> {
            Command::new("/bin/launchctl")
                .args(["print", &self.target()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|status| status.success())
                .map_err(|error| error.to_string())
        }

        fn check(output: Output) -> Result<(), String> {
            if output.status.success() {
                return Ok(());
            }
            Err(format!(
                "macOS could not update the scheduled-send worker: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }

        fn enable(&self, identifier: &str) -> Result<(), String> {
            let source = std::env::current_exe().map_err(|error| error.to_string())?;
            let data = crate::cli::database_path(identifier).map_err(|error| error.to_string())?;
            let worker = data.with_file_name("scheduled-outreach-worker");
            let staging = worker.with_extension(format!("installing-{}", std::process::id()));
            // LaunchAgents can be denied access to app builds in Desktop or Downloads.
            // The worker only needs its private application data and the login Keychain.
            std::fs::copy(source, &staging).map_err(|error| error.to_string())?;
            std::fs::rename(&staging, &worker).map_err(|error| error.to_string())?;
            let executable = worker
                .to_str()
                .ok_or("The worker path is not valid UTF-8.")?;
            let log = data.with_file_name("scheduled-worker.log");
            let agent = Agent {
                label: &self.label,
                program_arguments: [executable, "schedule-worker"],
                run_at_load: true,
                start_interval: 60,
                process_type: "Background",
                standard_error_path: &log,
            };
            let directory = self
                .plist
                .parent()
                .ok_or("Could not locate your LaunchAgents folder.")?;
            std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
            plist::to_file_xml(&self.plist, &agent).map_err(|error| error.to_string())?;
            let output = Command::new("/bin/launchctl")
                .args(["bootstrap", &self.domain])
                .arg(&self.plist)
                .output()
                .map_err(|error| error.to_string())?;
            if let Err(error) = Self::check(output) {
                // An unsuccessful enable must not register itself at the next login.
                std::fs::remove_file(&self.plist).map_err(|cleanup| {
                    format!("{error} Could not remove the LaunchAgent: {cleanup}")
                })?;
                return Err(error);
            }
            Ok(())
        }

        fn disable(&self) -> Result<(), String> {
            if self.status()? {
                Self::check(
                    Command::new("/bin/launchctl")
                        .args(["bootout", &self.target()])
                        .output()
                        .map_err(|error| error.to_string())?,
                )?;
            }
            match std::fs::remove_file(&self.plist) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        }
    }

    pub(super) fn status(identifier: &str) -> Result<bool, String> {
        Service::new(identifier)?.status()
    }

    pub(super) fn set(identifier: &str, enabled: bool) -> Result<bool, String> {
        let service = Service::new(identifier)?;
        if enabled {
            if !service.status()? {
                service.enable(identifier)?;
            }
        } else {
            service.disable()?;
        }
        service.status()
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    pub(super) fn status(_: &str) -> Result<bool, String> {
        Ok(false)
    }

    pub(super) fn set(_: &str, _: bool) -> Result<bool, String> {
        Err("Background sending is available on macOS.".into())
    }
}
