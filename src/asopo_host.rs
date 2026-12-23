// Asopo Host, derivado AGPL, modificaciones 2026-11-11.
// Local supervised provisioning; backend enrollment and tenant ACL are separate.
use hbb_common::config;
pub const ENABLED: bool = true;
pub const SERVER: &str = "consola.asopo.es";
pub const API: &str = "https://consola.asopo.es";
pub const PUBLIC_KEY: &str = "j1ZR1JzPurFZXhSEY5YtkWIJF3Z3qzEDPuoiFLRE4rE=";

// Requires usable individual permanent credential persisted by the protected service.
#[cfg(windows)]
pub fn receiver_authorized() -> bool {
    // is_root() on Windows compares the process TokenUser SID to LocalSystem,
    // not group membership or elevation. No profile/config access before this.
    if !crate::platform::is_root() || !crate::platform::is_cur_exe_the_installed() { return false; }
    let (_, _, _, installed) = crate::platform::get_install_info();
    crate::asopo_host_authority_windows::authorized(std::path::Path::new(&installed))
}

/// macOS: el ejecutable es el instalado en /Applications/Asopo Host.app y estan su LaunchDaemon y su
/// LaunchAgent (solo un administrador puede escribirlos en /Library). En macOS el receptor corre en la
/// sesion del usuario, como en RustDesk: la frontera es la cuenta de usuario del Mac.
#[cfg(target_os = "macos")]
pub fn receiver_authorized() -> bool {
    crate::platform::is_installed() && crate::platform::macos::is_installed_daemon(false)
}

/// Linux: el ejecutable es el instalado por el paquete (/usr/share/asopo-host/asopo-host) y la unidad
/// systemd asopo-host.service es de root y nadie mas puede escribirla. El receptor (--server) corre en la
/// sesion del usuario, lanzado por el servicio de root, como en RustDesk.
#[cfg(target_os = "linux")]
pub fn receiver_authorized() -> bool {
    use std::os::unix::fs::MetadataExt;
    let exe_ok = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok())
        .map(|p| p == std::path::Path::new(LINUX_EXE)).unwrap_or(false);
    let unit_ok = ["/usr/lib/systemd/system/asopo-host.service", "/etc/systemd/system/asopo-host.service"].iter()
        .any(|u| std::fs::symlink_metadata(u).map(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0).unwrap_or(false));
    exe_ok && unit_ok
}
/// Android: la propia app es el receptor (servicio en primer plano MainService). La frontera es el
/// aislamiento de la aplicación es.asopo.host; no hay servicio de root que comprobar.
#[cfg(target_os = "android")]
pub fn receiver_authorized() -> bool { true }

#[cfg(target_os = "linux")]
pub const LINUX_EXE: &str = "/usr/share/asopo-host/asopo-host";

pub fn is_enrolled() -> bool {
    receiver_authorized() && config::Config::has_persisted_local_permanent_password()
}

pub fn start_receiver_watchdog() -> bool {
    if !receiver_authorized() { return false; }
    static STARTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STARTED.get_or_init(|| std::thread::Builder::new().name("asopo-authority".into())
        .spawn(|| loop {
            // This thread exists only in the attested --server child, not UI/service.
            // Exit closes ALL sockets/workers even if async runtime/CM is blocked.
            if !receiver_authorized() {
                hbb_common::log::warn!("Asopo Host: service authority lost; receiver terminating");
                std::process::exit(1);
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }).is_ok())
}

pub fn reject_cli(args: impl Iterator<Item = String>) -> bool {
    args.into_iter().any(|arg| {
        let arg = arg.to_ascii_lowercase();
        let key = arg.split('=').next().unwrap_or("");
        arg.contains("://") || key.starts_with("--install") || key.starts_with("--uninstall") || [ 
            "--connect", "--play", "--file-transfer", "--view-camera",
            "--port-forward", "--terminal", "--rdp", "--switch_uuid",
            "--password", "--config", "--import-config", "--deploy",
            "--update", "--install", "--silent-install", "--uninstall",
            "--before-uninstall", "--after-install", "--remove", "--portable-service",
        ].contains(&key)
    })
}

#[cfg(target_os = "linux")]
pub const APP_NAME_PLATFORM: &str = "asopo-host";
#[cfg(not(target_os = "linux"))]
pub const APP_NAME_PLATFORM: &str = "Asopo Host";

pub fn configure() {
    *config::APP_NAME.write().unwrap() = APP_NAME_PLATFORM.to_owned();
    config::HARD_SETTINGS.write().unwrap().insert("conn-type".into(), "incoming".into());
    config::OVERWRITE_LOCAL_SETTINGS.write().unwrap().insert("lang".into(), "es".into());
    // Asopo 20261223 (Android): sin icono flotante; en una máquina de venta lo tocaría el cliente y
    // ofrece «Detener servicio».
    #[cfg(target_os = "android")]
    config::OVERWRITE_LOCAL_SETTINGS.write().unwrap().insert("disable-floating-window".into(), "Y".into());
    *config::EXE_RENDEZVOUS_SERVER.write().unwrap() = SERVER.to_owned();
    let mut settings = config::OVERWRITE_SETTINGS.write().unwrap();
    for (name, value) in [
        ("custom-rendezvous-server", SERVER),
        ("relay-server", "consola.asopo.es:21117"),
        ("api-server", API), ("key", PUBLIC_KEY),
        ("verification-method", "use-permanent-password"),
        // Asopo 20261214 (orden de Alfonso): con contraseña o, sin ella, aceptando en pantalla.
        ("approve-mode", "both"),
        ("allow-auto-update", "N"),
        ("enable-lan-discovery", "N"),
        ("direct-server", "N"),
    ] { settings.insert(name.into(), value.into()); }
    // Linux: en Wayland la captura por DRM permite atender sin que el usuario acepte el aviso del portal.
    #[cfg(target_os = "linux")]
    settings.insert("allow-drm-capture".into(), "Y".into());
    drop(settings);
    // Asopo 20261207: el menu de la bandeja no ofrece «Detener servicio» (deshabilitar cierre).
    config::BUILTIN_SETTINGS.write().unwrap().insert(base::config::keys::OPTION_HIDE_STOP_SERVICE.into(), "Y".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn not_enrolled_is_closed() {
        // Pure empty-credential check: never initialize real per-user CONFIG in tests.
        assert!(!config::local_permanent_password_storage_is_usable_for_auth("", ""));
    }
    #[test] fn cli_rejects_outgoing_and_secrets() {
        for arg in ["--connect", "--connect=123", "--switch_uuid", "rustdesk://123", "asopohost://123", "--password", "--import-config", "--deploy", "--update", "--rdp"] {
            assert!(reject_cli(vec![arg.to_owned()].into_iter()), "{}", arg);
        }
    }
    #[test] fn permits_service_and_metadata_only_examples() {
        for arg in ["--service", "--server", "--tray", "--version", "--build-date"] {
            assert!(!reject_cli(vec![arg.to_owned()].into_iter()));
        }
    }
    #[test] fn configured_policy_overrides_saved_options() {
        configure();
        assert_eq!(config::Config::get_rendezvous_server(), format!("{}:21116", SERVER));
        assert_eq!(config::Config::get_option("key"), PUBLIC_KEY);
        assert_eq!(config::Config::get_option("verification-method"), "use-permanent-password");
        assert!(hbb_common::password_security::approve_mode() == hbb_common::password_security::ApproveMode::Both);
        assert!(!hbb_common::password_security::hide_cm());
        assert!(config::is_incoming_only());
        assert_eq!(crate::ui_interface::get_builtin_option(base::config::keys::OPTION_HIDE_STOP_SERVICE), "Y");
        assert_eq!(*config::APP_NAME.read().unwrap(), APP_NAME_PLATFORM);
    }
}

/// Solo en la compilación de la tableta virtual de pruebas (feature asopo_emutest, CI): fija la
/// contraseña permanente desde <home>/asopo-test-password y borra el archivo. Nunca en producción.
#[cfg(all(target_os = "android", feature = "asopo_emutest"))]
pub fn emutest_password(home: &str) {
    let p = std::path::Path::new(home).join("asopo-test-password");
    if let Ok(pw) = std::fs::read_to_string(&p) {
        let pw = pw.trim().to_owned();
        let _ = std::fs::remove_file(&p);
        if pw.len() >= 12 {
            let ok = config::Config::set_permanent_password(&pw);
            hbb_common::log::info!("asopo emutest: contraseña de prueba fijada: {}", ok);
        }
    }
}
