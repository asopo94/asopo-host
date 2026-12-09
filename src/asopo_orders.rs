//! Asopo Host: ordenes firmadas del servidor propio (reiniciar, apagar, actualizar el Host).
//!
//! Llegan en la respuesta del latido (campo "asopo_order") y solo se obedecen si:
//!   1. traen la firma Ed25519 de la clave de ordenes del servidor (ORDERS_PK);
//!   2. van dirigidas a este ID, no han caducado y no se han visto antes;
//!   3. en una actualizacion, ademas, el manifiesto de la version (direccion, tamano y SHA-256
//!      del instalador) trae la firma de la clave de publicacion (RELEASE_PK), que NO esta en
//!      el servidor, y la version es posterior a la instalada.
//! La API acepta certificados no validos como ultimo recurso (herencia del programa original):
//! por eso nada de lo que llega se da por bueno sin firma.
//! El instalador se descarga a una carpeta del perfil de SYSTEM, se comprueba y lo instala una
//! tarea programada como SYSTEM (la instalacion reinicia el servicio y mataria este proceso).

use hbb_common::{log, sodiumoxide::crypto::sign};
use serde::Deserialize;

pub const ORDERS_PK: &str = "9vA7Hy39lYRvbvq/VsFcuxle7hNDrlIzCd2lH4nLMeM=";
pub const RELEASE_PK: &str = "XJbtzQbz1IUKeCPcVlEcAZFaz/WvqpisQSMz2LFxtbc=";
const PRODUCT: &str = "asopo-host";
const URL_PREFIX: &str = "https://consola.asopo.es/api/asopo/";
const MAX_AHEAD_SECS: i64 = 900;
const MAX_MSI_BYTES: u64 = 150 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Order {
    pub id: String,
    pub nonce: String,
    pub exp: i64,
    pub action: String,
    #[serde(default)]
    pub release: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Manifest {
    pub product: String,
    pub build: u32,
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Ping,
    Restart,
    Shutdown,
    Update(Manifest),
}

/// Mensaje firmado (firma de 64 bytes + contenido, en base64) -> contenido, si la firma es de esa clave.
fn open_signed(pk_b64: &str, signed_b64: &str) -> Option<Vec<u8>> {
    let pk = crate::decode64(pk_b64).ok()?;
    let pk = sign::PublicKey::from_slice(&pk)?;
    let signed = crate::decode64(signed_b64).ok()?;
    if signed.len() < 65 || signed.len() > 16 * 1024 {
        return None;
    }
    sign::verify(&signed, &pk).ok()
}

/// "1.5.4.1216" -> 1216
pub fn parse_build(v: &str) -> u32 {
    v.rsplit('.')
        .next()
        .and_then(|x| x.trim().parse().ok())
        .unwrap_or(0)
}

fn token_ok(s: &str, min: usize, max: usize) -> bool {
    s.len() >= min && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Decide si una orden recibida se obedece. Err((nonce si se conoce, motivo)).
pub fn decide(
    signed_b64: &str,
    own_id: &str,
    own_build: u32,
    now: i64,
    seen: &[String],
    orders_pk: &str,
    release_pk: &str,
) -> Result<(Order, Action), (String, &'static str)> {
    let raw = open_signed(orders_pk, signed_b64).ok_or((String::new(), "firma"))?;
    let o: Order = serde_json::from_slice(&raw).map_err(|_| (String::new(), "formato"))?;
    if !token_ok(&o.nonce, 16, 64) {
        return Err((String::new(), "formato"));
    }
    let n = o.nonce.clone();
    if own_id.is_empty() || o.id != own_id {
        return Err((n, "destino"));
    }
    if o.exp <= now || o.exp > now + MAX_AHEAD_SECS {
        return Err((n, "caducada"));
    }
    if seen.iter().any(|s| s == &o.nonce) {
        return Err((n, "repetida"));
    }
    let action = match o.action.as_str() {
        "ping" => Action::Ping,
        "restart" => Action::Restart,
        "shutdown" => Action::Shutdown,
        "update" => {
            let m = open_signed(release_pk, &o.release).ok_or((n.clone(), "firma de la version"))?;
            let m: Manifest = serde_json::from_slice(&m).map_err(|_| (n.clone(), "manifiesto"))?;
            if m.product != PRODUCT
                || !m.url.starts_with(URL_PREFIX)
                || m.url.len() > 300
                || m.url.bytes().any(|b| b <= b' ' || b == b'"' || b == b'\'' || b == b'\\')
                || m.size == 0
                || m.size > MAX_MSI_BYTES
                || m.sha256.len() != 64
                || !m.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                || m.version.is_empty()
                || m.version.len() > 24
                || !m.version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || parse_build(&m.version) != m.build
            {
                return Err((n, "manifiesto"));
            }
            if m.build <= own_build {
                return Err((n, "version no posterior"));
            }
            Action::Update(m)
        }
        _ => return Err((n, "accion")),
    };
    Ok((o, action))
}

#[cfg(windows)]
pub use win::receive;

#[cfg(windows)]
mod win {
    use super::*;
    use hbb_common::tokio;
    use serde_json::{json, Value};
    use std::{
        os::windows::process::CommandExt,
        path::PathBuf,
        process::Command,
        sync::{
            atomic::{AtomicBool, Ordering},
            Mutex,
        },
        time::{Duration, Instant},
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const TASK: &str = "AsopoHostSelfUpdate";
    const DIR_NAME: &str = "AsopoHostOrders";
    const SCRIPT: &str = include_str!("asopo_orders_update.ps1");

    static SEEN: Mutex<Option<Vec<(i64, String)>>> = Mutex::new(None);
    static LAST_POWER: Mutex<Option<Instant>> = Mutex::new(None);
    static UPDATING: AtomicBool = AtomicBool::new(false);

    fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    fn system32() -> Option<PathBuf> {
        let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir"))?;
        let p = PathBuf::from(root).join("System32");
        p.is_dir().then_some(p)
    }

    /// Carpeta del perfil de SYSTEM: un usuario normal no puede escribir en ella.
    fn data_dir() -> Option<PathBuf> {
        Some(
            system32()?
                .join("config")
                .join("systemprofile")
                .join("AppData")
                .join("Local")
                .join(DIR_NAME),
        )
    }

    fn seen_file() -> Option<PathBuf> {
        Some(data_dir()?.join("seen.txt"))
    }

    /// Ordenes ya vistas y aun no caducadas (memoria + archivo, para que un reinicio no las olvide).
    fn seen_list(now: i64) -> Vec<String> {
        let mut g = match SEEN.lock() {
            Ok(g) => g,
            Err(_) => return vec![],
        };
        if g.is_none() {
            let mut v = vec![];
            if let Some(f) = seen_file() {
                if let Ok(t) = std::fs::read_to_string(f) {
                    for l in t.lines().take(500) {
                        if let Some((e, n)) = l.split_once(' ') {
                            if let Ok(e) = e.parse::<i64>() {
                                v.push((e, n.trim().to_owned()));
                            }
                        }
                    }
                }
            }
            *g = Some(v);
        }
        let v = g.as_mut().unwrap();
        v.retain(|(e, _)| *e + MAX_AHEAD_SECS >= now);
        v.iter().map(|(_, n)| n.clone()).collect()
    }

    fn remember(nonce: &str, exp: i64) {
        let Ok(mut g) = SEEN.lock() else { return };
        let v = g.get_or_insert_with(Vec::new);
        v.push((exp, nonce.to_owned()));
        if let (Some(d), Some(f)) = (data_dir(), seen_file()) {
            let _ = std::fs::create_dir_all(&d);
            let t: String = v.iter().map(|(e, n)| format!("{} {}\n", e, n)).collect();
            if let Err(e) = std::fs::write(f, t) {
                log::warn!("Asopo ordenes: no se pudo guardar el registro de vistas: {}", e);
            }
        }
    }

    /// Procesa el campo "asopo_order" de la respuesta del latido. Devuelve el acuse para el servidor.
    pub fn receive(v: &Value, own_id: &str, ack_url: &str) -> Option<Value> {
        let signed = v.as_str()?;
        let t = now();
        let seen = seen_list(t);
        let build = parse_build(crate::asopo_inventory::HOST_BUILD);
        match decide(signed, own_id, build, t, &seen, ORDERS_PK, RELEASE_PK) {
            Err((nonce, why)) => {
                log::warn!("Asopo orden rechazada: {}", why);
                if nonce.is_empty() {
                    None
                } else {
                    Some(json!({"nonce": nonce, "status": "rechazada", "detail": why, "build": build}))
                }
            }
            Ok((o, action)) => {
                remember(&o.nonce, o.exp);
                log::info!("Asopo orden aceptada: {}", o.action);
                let (status, detail) = start(action, &o.nonce, own_id, ack_url);
                Some(json!({"nonce": o.nonce, "status": status, "detail": detail, "build": build}))
            }
        }
    }

    fn start(action: Action, nonce: &str, own_id: &str, ack_url: &str) -> (&'static str, String) {
        match action {
            Action::Ping => ("hecha", String::new()),
            Action::Restart => power_order(true),
            Action::Shutdown => power_order(false),
            Action::Update(m) => {
                if !crate::Connection::alive_conns().is_empty() {
                    return ("rechazada", "hay una sesion remota abierta".to_owned());
                }
                if UPDATING.swap(true, Ordering::SeqCst) {
                    return ("rechazada", "ya hay una actualizacion en curso".to_owned());
                }
                let (nonce, id, url) = (nonce.to_owned(), own_id.to_owned(), ack_url.to_owned());
                std::thread::spawn(move || {
                    let r = update(&m);
                    let (status, detail) = match &r {
                        Ok(_) => ("instalando", format!("version {}", m.version)),
                        Err(e) => ("fallo", e.clone()),
                    };
                    if let Err(e) = &r {
                        log::error!("Asopo actualizacion: {}", e);
                        UPDATING.store(false, Ordering::SeqCst);
                    }
                    let body = json!({
                        "id": id,
                        "uuid": crate::encode64(hbb_common::get_uuid()),
                        "asopo_ack": {"nonce": nonce, "status": status, "detail": detail,
                                      "build": parse_build(crate::asopo_inventory::HOST_BUILD)},
                    });
                    let _ = crate::post_request_sync(url, body.to_string(), crate::asopo_api::host_header());
                });
                ("aceptada", "descargando".to_owned())
            }
        }
    }

    fn power_order(restart: bool) -> (&'static str, String) {
        if let Ok(mut g) = LAST_POWER.lock() {
            let recent = match *g {
                Some(t) => t.elapsed() < Duration::from_secs(60),
                None => false,
            };
            if recent {
                return ("rechazada", "ya hay una orden de energia en curso".to_owned());
            }
            *g = Some(Instant::now());
        }
        std::thread::spawn(move || {
            // margen para que salga el acuse
            std::thread::sleep(Duration::from_secs(4));
            power(restart);
        });
        ("aceptada", String::new())
    }

    fn power(restart: bool) {
        let what = if restart { "Reinicio" } else { "Apagado" };
        let msg = format!("{} solicitado por el soporte de Informatica Asopo.", what);
        let ok = system32()
            .map(|d| {
                Command::new(d.join("shutdown.exe"))
                    .args([if restart { "/r" } else { "/s" }, "/f", "/t", "15", "/c", msg.as_str()])
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        log::info!("Asopo orden de energia: {} (shutdown.exe {})", what, if ok { "ok" } else { "fallo" });
        if !ok {
            let r = if restart {
                system_shutdown::force_reboot()
            } else {
                system_shutdown::force_shutdown()
            };
            if let Err(e) = r {
                log::error!("Asopo orden de energia: no se pudo ejecutar: {}", e);
            }
        }
    }

    #[tokio::main(flavor = "current_thread")]
    async fn download(url: String, dest: PathBuf, size: u64) -> Result<String, String> {
        use hbb_common::tls::TlsType;
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let mut last = String::from("sin intento");
        for tls in [TlsType::Rustls, TlsType::NativeTls] {
            let client = crate::hbbs_http::create_http_client_async(tls, false);
            let mut req = client.get(&url).timeout(Duration::from_secs(1200));
            if let Some((k, v)) = crate::asopo_api::host_header().split_once(": ") {
                req = req.header(k, v);
            }
            let mut resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last = format!("conexion: {}", e);
                    continue;
                }
            };
            if !resp.status().is_success() {
                return Err(format!("el servidor respondio {}", resp.status().as_u16()));
            }
            let mut f = std::fs::File::create(&dest).map_err(|e| format!("archivo: {}", e))?;
            let mut h = Sha256::new();
            let mut n: u64 = 0;
            loop {
                match resp.chunk().await {
                    Ok(Some(c)) => {
                        n += c.len() as u64;
                        if n > size {
                            return Err("el archivo es mayor que el firmado".to_owned());
                        }
                        h.update(&c);
                        f.write_all(&c).map_err(|e| format!("escritura: {}", e))?;
                    }
                    Ok(None) => break,
                    Err(e) => return Err(format!("descarga: {}", e)),
                }
            }
            f.sync_all().ok();
            drop(f);
            if n != size {
                return Err(format!("tamano {} distinto del firmado {}", n, size));
            }
            return Ok(hex::encode(h.finalize()));
        }
        Err(last)
    }

    fn run(exe: &PathBuf, args: &[&str]) -> Result<(), String> {
        let o = Command::new(exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("{}: {}", exe.display(), e))?;
        if o.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{} termino con {:?}: {}",
                exe.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                o.status.code(),
                String::from_utf8_lossy(&o.stderr).trim().chars().take(160).collect::<String>()
            ))
        }
    }

    fn update(m: &Manifest) -> Result<(), String> {
        let sys = system32().ok_or("sin System32")?;
        let dir = data_dir().ok_or("sin carpeta de datos")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("carpeta: {}", e))?;
        if dir.to_string_lossy().contains(' ') {
            return Err("ruta de datos con espacios".to_owned());
        }
        let msi = dir.join(format!("Asopo-Host-{}.msi", m.build));
        let _ = std::fs::remove_file(&msi);
        let sha = download(m.url.clone(), msi.clone(), m.size)?;
        if !sha.eq_ignore_ascii_case(&m.sha256) {
            let _ = std::fs::remove_file(&msi);
            return Err("el SHA-256 del instalador no coincide con el firmado".to_owned());
        }
        let script = dir.join("update.ps1");
        let text = SCRIPT
            .replace("__DIR__", &dir.to_string_lossy())
            .replace("__MSI__", &msi.to_string_lossy())
            .replace("__SHA__", &m.sha256.to_ascii_uppercase())
            .replace("__BUILD__", &m.build.to_string());
        std::fs::write(&script, text).map_err(|e| format!("guion: {}", e))?;
        let tr = format!(
            "powershell.exe -NoProfile -ExecutionPolicy Bypass -File {}",
            script.to_string_lossy()
        );
        if tr.len() > 250 {
            return Err("orden de tarea demasiado larga".to_owned());
        }
        let schtasks = sys.join("schtasks.exe");
        run(
            &schtasks,
            &["/create", "/tn", TASK, "/ru", "SYSTEM", "/sc", "once", "/st", "23:59", "/f", "/tr", tr.as_str()],
        )?;
        run(&schtasks, &["/run", "/tn", TASK])?;
        log::info!("Asopo actualizacion: tarea lanzada para la version {}", m.version);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(d: &[u8]) -> String {
        crate::encode64(d)
    }

    struct K {
        pk: String,
        sk: sign::SecretKey,
    }
    fn key() -> K {
        let (pk, sk) = sign::gen_keypair();
        K { pk: b64(pk.as_ref()), sk }
    }
    fn signed(k: &K, body: &str) -> String {
        b64(&sign::sign(body.as_bytes(), &k.sk))
    }
    fn order(k: &K, id: &str, nonce: &str, exp: i64, action: &str, release: &str) -> String {
        signed(
            k,
            &format!(
                r#"{{"id":"{}","nonce":"{}","exp":{},"action":"{}","release":"{}"}}"#,
                id, nonce, exp, action, release
            ),
        )
    }
    fn manifest(k: &K, build: u32, url: &str, sha: &str) -> String {
        signed(
            k,
            &format!(
                r#"{{"product":"asopo-host","build":{},"version":"1.5.4.{}","url":"{}","size":28000000,"sha256":"{}"}}"#,
                build, build, url, sha
            ),
        )
    }
    const N: &str = "abcdef0123456789abcdef0123456789";
    const SHA: &str = "44676EE2C7AE1E7F0ACB664A411A2CF6FA32818D7AFB574AE07063037424E34F";
    const URL: &str = "https://consola.asopo.es/api/asopo/host/msi?build=1217";

    #[test]
    fn build_number() {
        assert_eq!(parse_build("1.5.4.1216"), 1216);
        assert_eq!(parse_build("1.5.4"), 4);
        assert_eq!(parse_build(""), 0);
        assert_eq!(parse_build("x"), 0);
    }

    #[test]
    fn energia_valida() {
        let (o, r) = (key(), key());
        for (a, want) in [("restart", Action::Restart), ("shutdown", Action::Shutdown), ("ping", Action::Ping)] {
            let s = order(&o, "123456789", N, 1000 + 120, a, "");
            let (ord, act) = decide(&s, "123456789", 1216, 1000, &[], &o.pk, &r.pk).unwrap();
            assert_eq!(act, want);
            assert_eq!(ord.nonce, N);
        }
    }

    #[test]
    fn rechazos() {
        let (o, r, otra) = (key(), key(), key());
        let d = |s: &str, id: &str, now: i64, seen: &[String]| decide(s, id, 1216, now, seen, &o.pk, &r.pk).map(|x| x.1).map_err(|e| e.1);
        let ok = order(&o, "123456789", N, 1120, "restart", "");
        assert_eq!(d(&ok, "123456789", 1000, &[]), Ok(Action::Restart));
        // firmada con otra clave, o con la de publicacion
        assert_eq!(d(&order(&otra, "123456789", N, 1120, "restart", ""), "123456789", 1000, &[]), Err("firma"));
        assert_eq!(d(&order(&r, "123456789", N, 1120, "restart", ""), "123456789", 1000, &[]), Err("firma"));
        // sin firma, basura, vacio
        assert_eq!(d(&b64(br#"{"id":"123456789","nonce":"abcdef0123456789abcdef0123456789","exp":1120,"action":"restart"}"#), "123456789", 1000, &[]), Err("firma"));
        assert_eq!(d("", "123456789", 1000, &[]), Err("firma"));
        assert_eq!(d("%%%", "123456789", 1000, &[]), Err("firma"));
        // un bit cambiado
        let mut raw = crate::decode64(&ok).unwrap();
        let l = raw.len();
        raw[l - 3] ^= 1;
        assert_eq!(d(&b64(&raw), "123456789", 1000, &[]), Err("firma"));
        // otro equipo, sin ID propio
        assert_eq!(d(&ok, "987654321", 1000, &[]), Err("destino"));
        assert_eq!(d(&ok, "", 1000, &[]), Err("destino"));
        // caducada, o con fecha absurda
        assert_eq!(d(&ok, "123456789", 1120, &[]), Err("caducada"));
        assert_eq!(d(&ok, "123456789", 5000, &[]), Err("caducada"));
        assert_eq!(d(&order(&o, "123456789", N, 1000 + 901, "restart", ""), "123456789", 1000, &[]), Err("caducada"));
        // repetida
        assert_eq!(d(&ok, "123456789", 1000, &[N.to_owned()]), Err("repetida"));
        // accion desconocida, nonce malo, json malo
        assert_eq!(d(&order(&o, "123456789", N, 1120, "format-c", ""), "123456789", 1000, &[]), Err("accion"));
        assert_eq!(d(&order(&o, "123456789", "corto", 1120, "restart", ""), "123456789", 1000, &[]), Err("formato"));
        assert_eq!(d(&order(&o, "123456789", "con espacio 0123456789", 1120, "restart", ""), "123456789", 1000, &[]), Err("formato"));
        assert_eq!(d(&signed(&o, "no es json"), "123456789", 1000, &[]), Err("formato"));
    }

    #[test]
    fn actualizacion() {
        let (o, r, otra) = (key(), key(), key());
        let d = |rel: &str, own: u32| decide(&order(&o, "123456789", N, 1120, "update", rel), "123456789", own, 1000, &[], &o.pk, &r.pk).map(|x| x.1).map_err(|e| e.1);
        match d(&manifest(&r, 1217, URL, SHA), 1216) {
            Ok(Action::Update(m)) => {
                assert_eq!(m.build, 1217);
                assert_eq!(m.sha256, SHA);
                assert_eq!(m.url, URL);
            }
            x => panic!("{:?}", x),
        }
        // misma version o anterior: no se instala (ni se vuelve atras)
        assert_eq!(d(&manifest(&r, 1216, URL, SHA), 1216), Err("version no posterior"));
        assert_eq!(d(&manifest(&r, 1210, URL, SHA), 1216), Err("version no posterior"));
        // manifiesto firmado con la clave de ordenes (la que vive en el servidor) o con otra: no vale
        assert_eq!(d(&manifest(&o, 1217, URL, SHA), 1216), Err("firma de la version"));
        assert_eq!(d(&manifest(&otra, 1217, URL, SHA), 1216), Err("firma de la version"));
        assert_eq!(d("", 1216), Err("firma de la version"));
        // direccion fuera de nuestro servidor, hash mal formado
        assert_eq!(d(&manifest(&r, 1217, "https://evil.example/api/asopo/x.msi", SHA), 1216), Err("manifiesto"));
        assert_eq!(d(&manifest(&r, 1217, "http://consola.asopo.es/api/asopo/x", SHA), 1216), Err("manifiesto"));
        assert_eq!(d(&manifest(&r, 1217, "https://consola.asopo.es/api/asopo/a b", SHA), 1216), Err("manifiesto"));
        assert_eq!(d(&manifest(&r, 1217, URL, "abc"), 1216), Err("manifiesto"));
        assert_eq!(d(&manifest(&r, 1217, URL, &"z".repeat(64)), 1216), Err("manifiesto"));
        // producto distinto, version que no cuadra con la compilacion
        let bad = signed(&r, &format!(r#"{{"product":"otro","build":1217,"version":"1.5.4.1217","url":"{}","size":1,"sha256":"{}"}}"#, URL, SHA));
        assert_eq!(d(&bad, 1216), Err("manifiesto"));
        let bad = signed(&r, &format!(r#"{{"product":"asopo-host","build":9999,"version":"1.5.4.1217","url":"{}","size":1,"sha256":"{}"}}"#, URL, SHA));
        assert_eq!(d(&bad, 1216), Err("manifiesto"));
        let bad = signed(&r, &format!(r#"{{"product":"asopo-host","build":1217,"version":"1.5.4.1217","url":"{}","size":0,"sha256":"{}"}}"#, URL, SHA));
        assert_eq!(d(&bad, 1216), Err("manifiesto"));
    }

    #[test]
    fn claves_incluidas_bien_formadas() {
        for k in [ORDERS_PK, RELEASE_PK] {
            let raw = crate::decode64(k).unwrap();
            assert!(sign::PublicKey::from_slice(&raw).is_some());
        }
        assert_ne!(ORDERS_PK, RELEASE_PK);
    }
}
