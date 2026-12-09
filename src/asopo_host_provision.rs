//! Supervised local provisioning. No backend enrollment/tenant-ACL claim.
use hbb_common::{config::Config, ResultType};
use std::{sync::Mutex, time::{Duration, Instant}};

struct Pending { pid: u32, created: Instant, secret: String }
static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

fn request_matches(p: &Pending, pid: u32, secret: &str, now: Instant) -> bool {
    p.pid == pid && now.duration_since(p.created) < Duration::from_secs(300)
        && secret.len() == 32 && p.secret == secret
}

/// Asopo 20261208 (orden de Alfonso): el tecnico puede escribir la contrasena de acceso.
/// Limites: 8..=64 caracteres, sin caracteres de control ni espacios al principio o al final.
pub fn valid_custom(p: &str) -> bool {
    let n = p.chars().count();
    (8..=64).contains(&n) && !p.chars().any(|c| c.is_control()) && p.trim() == p
}

/// Valor de la peticion: el secreto generado (32 caracteres; queda como contrasena aleatoria)
/// o "<secreto>\n<contrasena elegida>". Devuelve (secreto, contrasena a guardar).
/// El secreto sigue probando que la peticion sale de la misma ventana elevada que la abrio.
fn split_request(value: &str) -> Option<(&str, &str)> {
    if value.len() == 32 { return Some((value, value)); }
    if value.len() < 34 || !value.is_char_boundary(32) { return None; }
    let (token, rest) = value.split_at(32);
    let custom = rest.strip_prefix('\n')?;
    if valid_custom(custom) { Some((token, custom)) } else { None }
}

pub fn generate(pid: u32) -> String {
    let secret = Config::get_auto_password(32);
    *PENDING.lock().unwrap() = Some(Pending { pid, created: Instant::now(), secret: secret.clone() });
    secret
}

pub async fn commit(pid: u32, value: String) -> ResultType<bool> {
    // La solicitud pendiente se consume siempre, sea valida o no la peticion.
    let pending = PENDING.lock().unwrap().take();
    let Some((token, password)) = split_request(&value) else { return Ok(false); };
    let valid = pending.map(|p| request_matches(&p, pid, token, Instant::now())).unwrap_or(false);
    if !valid { return Ok(false); }
    let secret = password.to_owned();
    // Only the installed SYSTEM server handles this request; peer privilege and
    // exact executable identity are checked by IPC before this function.
    if !crate::asopo_host::receiver_authorized() { return Ok(false); }
    let path = Config::file();
    let parent = path.parent().ok_or_else(|| hbb_common::anyhow::anyhow!("No config directory"))?;
    std::fs::create_dir_all(parent)?;
    protect_path(parent)?;
    if path.exists() { protect_path(&path)?; }
    let affected = crate::trusted_devices::config::changes_password(&secret);
    let updated = crate::trusted_devices::config::update_auth(affected, move || {
        crate::trusted_devices::config::set_password(&secret)
    }).await?;
    if !updated { return Ok(false); }
    protect_path(&path)?;
    Ok(crate::asopo_host::is_enrolled())
}

// macOS: solo el usuario propietario (carpeta 700, archivo 600).
#[cfg(target_os = "macos")]
fn protect_path(path: &std::path::Path) -> ResultType<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if path.is_dir() { 0o700 } else { 0o600 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

// Native Windows DACL, no shell/args/logs containing credentials.
#[cfg(windows)] Protect both
// directory and file: full control ONLY LocalSystem and built-in Administrators.
fn protect_path(path: &std::path::Path) -> ResultType<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{core::{PCWSTR, w}, Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::{PSECURITY_DESCRIPTOR, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION},
        Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        Security::SetFileSecurityW,
    }};
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: constant valid SDDL, output freed using LocalFree on every path.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"), SDDL_REVISION_1, &mut sd, None)?;
        let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let result = SetFileSecurityW(PCWSTR(name.as_ptr()),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, sd).ok();
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        result?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn one_device_request_bound_to_process_and_time() {
        let now=Instant::now();
        let p=Pending {pid:42,created:now,secret:"x".repeat(32)};
        assert!(request_matches(&p,42,&"x".repeat(32),now));
        assert!(!request_matches(&p,43,&"x".repeat(32),now));
        assert!(!request_matches(&p,42,&"y".repeat(32),now));
        assert!(!request_matches(&p,42,&"x".repeat(32),now+Duration::from_secs(301)));
        assert!(!request_matches(&p,42,"",now));
    }
    #[test] fn custom_password_request_format() {
        let t="x".repeat(32);
        assert_eq!(split_request(&t), Some((t.as_str(), t.as_str())));
        let v=format!("{}\n{}", t, "MiClave-2026");
        assert_eq!(split_request(&v), Some((t.as_str(), "MiClave-2026")));
        // sin separador, corta, con control, con espacios en los extremos, demasiado larga
        assert_eq!(split_request(&format!("{}{}", t, "MiClave-2026")), None);
        assert_eq!(split_request(&format!("{}\n{}", t, "corta")), None);
        assert_eq!(split_request(&format!("{}\n{}", t, "con\tcontrol1")), None);
        assert_eq!(split_request(&format!("{}\n{}", t, " espacios12 ")), None);
        assert_eq!(split_request(&format!("{}\n{}", t, "a".repeat(65))), None);
        assert_eq!(split_request(""), None);
        assert_eq!(split_request(&"x".repeat(31)), None);
        // el secreto de la peticion sigue siendo obligatorio y exacto
        let now=Instant::now();
        let p=Pending {pid:42,created:now,secret:t.clone()};
        let (tok,pw)=split_request(&v).unwrap();
        assert!(request_matches(&p,42,tok,now) && pw=="MiClave-2026");
        let bad=format!("{}\n{}", "y".repeat(32), "MiClave-2026");
        assert!(!request_matches(&p,42,split_request(&bad).unwrap().0,now));
        assert!(valid_custom("ñandú-8chars") && valid_custom(&"a".repeat(64)) && !valid_custom("1234567"));
    }
}
