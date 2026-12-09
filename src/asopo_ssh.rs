// Asopo Host, derivado AGPL, modificaciones 2026-12-07.
//! Acceso SSH de soporte con solo el Host instalado.
//!
//! El servicio (SYSTEM) lanza una instancia PRIVADA de OpenSSH Server de Microsoft.
//! No se toca el servicio sshd del sistema, ni %ProgramData%\ssh, ni el cortafuegos,
//! ni los componentes de Windows.
//! - Si el Windows trae su OpenSSH Server (System32\OpenSSH\sshd.exe) se usa ese,
//!   que mantiene Windows Update.
//! - Si no lo trae, el Host pide a Windows que instale su caracteristica OpenSSH Server
//!   (DISM /Add-Capability). Si Windows la rechaza, lanza la reparacion del almacen de
//!   componentes (DISM /Cleanup-Image /RestoreHealth) y vuelve a pedirla; si sigue
//!   fallando, reintenta al cabo de 1 h, 3 h y luego cada 6 h. El estado queda en el
//!   registro del servicio y en STATUS_FILE (1212, orden de Alfonso 20261208: lo que se
//!   quiere es el OpenSSH nativo de Windows, mantenido por Windows Update).
//! - Mientras el nativo no esta, se usa como PUENTE la copia incluida en
//!   <carpeta del Host>\openssh (binarios de OpenSSH_9.5p2 for Windows, 9.5.6.4, tal
//!   como los publica Microsoft dentro de Windows, verificados por SHA-256). En cuanto
//!   aparece el nativo, el Host deja la copia y arranca con el de Windows.
//! - Escucha solo en 127.0.0.1:PORT; se llega por el tunel TCP del motor.
//! - Solo clave publica (TECH_KEYS). Contrasenas y reenvios desactivados.
//! - Datos en el perfil de SYSTEM (solo SYSTEM y Administradores pueden escribir
//!   ahi; %ProgramData% se descarto porque un usuario normal puede crear carpetas).
//! - El hijo vive en un Job con KILL_ON_JOB_CLOSE: muere con el servicio.
//! - Interruptor por equipo: si existe el archivo DISABLED_FLAG en la carpeta de
//!   datos, no se arranca (y se para si estaba en marcha).
//! Limite conocido: sshd de Windows no abre sesion como SYSTEM; se entra con una
//! cuenta local existente del equipo.
use hbb_common::log;
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs, io,
    os::windows::{fs::MetadataExt, io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub const PORT: u16 = 21122;
pub const DISABLED_FLAG: &str = "disabled";
/// Claves publicas de tecnico admitidas. Solo la parte publica.
const TECH_KEYS: &[&str] = &["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOqFJ3j/3IZmolMS8JxogHE6z7ej2FfgKvx84Ttuig8+ asopobot-diag@asopo-remoto"];

const DATA_DIR_NAME: &str = "AsopoHostSsh"; // sin espacios: va dentro de sshd_config
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const SID_SYSTEM: &str = "*S-1-5-18";
const SID_ADMINS: &str = "*S-1-5-32-544";
const MAX_LOG_BYTES: u64 = 1024 * 1024;
const TICK: Duration = Duration::from_secs(2);
const BACKOFF_MIN: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(300);
const HEALTHY_AFTER: Duration = Duration::from_secs(60);
const CAPABILITY: &str = "OpenSSH.Server~~~~0.0.1.0";
const STATUS_FILE: &str = "native-status.txt";
const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;
const INSTALL_FIRST_DELAY: Duration = Duration::from_secs(60);
const DISM_INSTALL_TIMEOUT: Duration = Duration::from_secs(40 * 60);
const DISM_REPAIR_TIMEOUT: Duration = Duration::from_secs(120 * 60);
const REPAIR_MIN_INTERVAL: Duration = Duration::from_secs(24 * 3600);
/// Esperas entre intentos de instalacion, en segundos; la ultima se repite.
const INSTALL_RETRY_SECS: &[u64] = &[3600, 3 * 3600, 6 * 3600];
const BUNDLED_DIR_NAME: &str = "openssh";
/// Copia incluida: (archivo, SHA-256). OpenSSH_9.5p2 for Windows, FileVersion 9.5.6.4.
const BUNDLED: &[(&str, &str)] = &[
    ("sshd.exe", "610a9f71f1c2097216530ccc6754910dcf97f399b9945f22e6eecd3d6dc34e28"),
    ("ssh-shellhost.exe", "29b34476be878ba06b8fb16e353afce726562564dfc3ee67484c02fd3ee9b5c7"),
    ("sftp-server.exe", "b94712467cfec9bda968dc2c2e55d777eca6aa2a0dd513e2fe4a173e38c2b518"),
    ("scp.exe", "7ce56eaba35b8d22b6f8f6f81e9a0b2c8e65d067c68b959eb31e125793ac6f68"),
    ("ssh-keygen.exe", "f9e71e6c78e8281770cef18526f549c7ebf37fd49bd035d3593893c4a96574b3"),
    ("libcrypto.dll", "f0ec94e4464dd4b1d376e47d5a1b2a09ff2545980be729bad37b66cc2c71bb68"),
    ("LICENSE.txt", "e6a25da96c2fccdc025caad56d99f87851ec3fe814a3cea83f2bc77ffc800681"),
    ("NOTICE.txt", "2cd5f5d0064bc909dfe0f0fc8f4787882c7c379f2730d89e5faa0c2bc57c620b"),
];

// --- Job object (kernel32), declarado aqui para no ampliar dependencias ---
#[repr(C)]
#[allow(non_snake_case)]
struct JobBasicLimit {
    PerProcessUserTimeLimit: i64,
    PerJobUserTimeLimit: i64,
    LimitFlags: u32,
    MinimumWorkingSetSize: usize,
    MaximumWorkingSetSize: usize,
    ActiveProcessLimit: u32,
    Affinity: usize,
    PriorityClass: u32,
    SchedulingClass: u32,
}
#[repr(C)]
#[allow(non_snake_case)]
struct JobExtendedLimit {
    Basic: JobBasicLimit,
    Io: [u64; 6],
    ProcessMemoryLimit: usize,
    JobMemoryLimit: usize,
    PeakProcessMemoryUsed: usize,
    PeakJobMemoryUsed: usize,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<JobExtendedLimit>() == 144);
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attrs: *mut c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

struct Job(*mut c_void);
// El manejador solo se usa desde el hilo supervisor.
unsafe impl Send for Job {}
impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Job {
    fn kill_on_close() -> io::Result<Job> {
        unsafe {
            let h = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(h);
            let mut info: JobExtendedLimit = std::mem::zeroed();
            info.Basic.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.0,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JobExtendedLimit>() as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }
    fn assign(&self, child: &Child) -> io::Result<()> {
        if unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as *mut c_void) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

// --- Rutas ---
fn system32() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir"))?;
    let p = PathBuf::from(root).join("System32");
    p.is_dir().then_some(p)
}
pub fn data_dir() -> Option<PathBuf> {
    Some(
        system32()?
            .join("config")
            .join("systemprofile")
            .join("AppData")
            .join("Local")
            .join(DATA_DIR_NAME),
    )
}
fn cfg_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Texto de sshd_config. Funcion pura (probada sin tocar el sistema).
pub fn sshd_config(dir: &Path, port: u16, sftp: Option<&Path>) -> String {
    let d = cfg_path(dir);
    // Con la copia incluida, sftp-server.exe no esta en el PATH de Windows: ruta absoluta
    // entre comillas (probado con 9.5p2: admite espacios). Con el nativo, la forma de Windows.
    let sub = match sftp {
        Some(p) => format!("\"{}\"", cfg_path(p)),
        None => "sftp-server.exe".to_string(),
    };
    format!(
        "# Generado por Asopo Host. No editar: se reescribe en cada arranque.\n\
         Port {port}\n\
         AddressFamily inet\n\
         ListenAddress 127.0.0.1\n\
         HostKey {d}/ssh_host_ed25519_key\n\
         PidFile {d}/sshd.pid\n\
         AuthorizedKeysFile {d}/authorized_keys\n\
         PubkeyAuthentication yes\n\
         PasswordAuthentication no\n\
         KbdInteractiveAuthentication no\n\
         PermitEmptyPasswords no\n\
         AllowTcpForwarding no\n\
         AllowAgentForwarding no\n\
         GatewayPorts no\n\
         MaxAuthTries 3\n\
         LoginGraceTime 30\n\
         StrictModes yes\n\
         LogLevel INFO\n\
         Subsystem sftp {sub}\n"
    )
}
pub fn authorized_keys() -> String {
    let mut s = String::new();
    for k in TECH_KEYS {
        s.push_str(k.trim());
        s.push('\n');
    }
    s
}

fn other(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg)
}
fn quiet(cmd: &mut Command) -> &mut Command {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
}
fn run(cmd: &mut Command, what: &str) -> io::Result<()> {
    let st = quiet(cmd).status()?;
    if st.success() {
        Ok(())
    } else {
        Err(other(format!("{} devolvio {}", what, st)))
    }
}
fn is_reparse(p: &Path) -> io::Result<bool> {
    Ok(fs::symlink_metadata(p)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

struct Paths {
    sshd: PathBuf,
    keygen: PathBuf,
    icacls: PathBuf,
    openssh: PathBuf,
    dir: PathBuf,
    bundled: bool,
}
pub fn bundled_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(BUNDLED_DIR_NAME))
}
/// Comprueba que la copia incluida esta completa y es exactamente la empaquetada.
pub fn verify_bundled(dir: &Path) -> io::Result<()> {
    if is_reparse(dir)? || !dir.is_dir() {
        return Err(other("la carpeta openssh del Host no es una carpeta normal".into()));
    }
    for (name, want) in BUNDLED {
        let p = dir.join(name);
        if is_reparse(&p)? || !p.is_file() {
            return Err(other(format!("falta {} en la copia incluida de OpenSSH", name)));
        }
        let got = hex::encode(Sha256::digest(fs::read(&p)?));
        if !got.eq_ignore_ascii_case(want) {
            return Err(other(format!("{} de la copia incluida no coincide con el empaquetado", name)));
        }
    }
    Ok(())
}
fn paths() -> io::Result<Paths> {
    let sys = system32().ok_or_else(|| other("no se encuentra System32".into()))?;
    let dir = data_dir().ok_or_else(|| other("no se encuentra el perfil de SYSTEM".into()))?;
    let icacls = sys.join("icacls.exe");
    let win = sys.join("OpenSSH");
    if win.join("sshd.exe").is_file() && win.join("ssh-keygen.exe").is_file() {
        return Ok(Paths {
            sshd: win.join("sshd.exe"),
            keygen: win.join("ssh-keygen.exe"),
            icacls,
            openssh: win,
            dir,
            bundled: false,
        });
    }
    let b = bundled_dir().ok_or_else(|| other("no se encuentra la carpeta del Host".into()))?;
    verify_bundled(&b).map_err(|e| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("este Windows no trae OpenSSH Server y la copia incluida no es valida: {}", e),
        )
    })?;
    Ok(Paths {
        sshd: b.join("sshd.exe"),
        keygen: b.join("ssh-keygen.exe"),
        icacls,
        openssh: b,
        dir,
        bundled: true,
    })
}

/// Deja la carpeta de datos lista: propietario y ACL solo SYSTEM+Administradores,
/// clave de host propia, authorized_keys y sshd_config reescritos, config validada.
fn prepare(p: &Paths) -> io::Result<PathBuf> {
    let parent = p.dir.parent().ok_or_else(|| other("ruta de datos sin padre".into()))?;
    if !parent.is_dir() {
        return Err(other(format!("no existe {}", parent.display())));
    }
    if !p.dir.exists() {
        fs::create_dir(&p.dir)?;
    }
    if is_reparse(&p.dir)? || !p.dir.is_dir() {
        return Err(other("la carpeta de datos no es una carpeta normal".into()));
    }
    run(
        Command::new(&p.icacls).arg(&p.dir).args(["/setowner", SID_SYSTEM, "/Q"]),
        "icacls setowner",
    )?;
    run(
        Command::new(&p.icacls).arg(&p.dir).args([
            "/inheritance:r",
            "/grant:r",
            &format!("{}:(OI)(CI)F", SID_SYSTEM),
            &format!("{}:(OI)(CI)F", SID_ADMINS),
            "/Q",
        ]),
        "icacls acl",
    )?;
    // Solo se admiten los archivos propios; cualquier otra cosa se rechaza.
    for e in fs::read_dir(&p.dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_lowercase();
        let known = matches!(
            name.as_str(),
            "ssh_host_ed25519_key" | "ssh_host_ed25519_key.pub" | "authorized_keys"
                | "sshd_config" | "sshd.pid" | "sshd.log" | "sshd.log.1" | "disabled"
                | "native-status.txt"
        );
        let path = e.path();
        if !known || is_reparse(&path)? || !path.is_file() {
            return Err(other(format!("elemento inesperado en la carpeta de datos: {}", name)));
        }
        run(
            Command::new(&p.icacls).arg(&path).args(["/setowner", SID_SYSTEM, "/Q"]),
            "icacls setowner archivo",
        )?;
        run(Command::new(&p.icacls).arg(&path).args(["/reset", "/Q"]), "icacls reset archivo")?;
    }
    let key = p.dir.join("ssh_host_ed25519_key");
    if !key.is_file() {
        let _ = fs::remove_file(p.dir.join("ssh_host_ed25519_key.pub"));
        run(
            Command::new(&p.keygen)
                .args(["-q", "-t", "ed25519", "-N", "", "-C", "asopo-host", "-f"])
                .arg(&key),
            "ssh-keygen",
        )?;
    }
    fs::write(p.dir.join("authorized_keys"), authorized_keys())?;
    let cfg = p.dir.join("sshd_config");
    let sftp = p.openssh.join("sftp-server.exe");
    fs::write(
        &cfg,
        sshd_config(&p.dir, PORT, if p.bundled { Some(sftp.as_path()) } else { None }),
    )?;
    let logf = p.dir.join("sshd.log");
    if fs::metadata(&logf).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let old = p.dir.join("sshd.log.1");
        let _ = fs::remove_file(&old);
        let _ = fs::rename(&logf, &old);
    }
    run(Command::new(&p.sshd).current_dir(&p.openssh).arg("-t").arg("-f").arg(&cfg), "sshd -t")?;
    Ok(cfg)
}

fn spawn(p: &Paths, cfg: &Path, job: &Job) -> io::Result<Child> {
    let mut cmd = Command::new(&p.sshd);
    cmd.current_dir(&p.openssh)
        .arg("-D")
        .arg("-f")
        .arg(cfg)
        .arg("-E")
        .arg(p.dir.join("sshd.log"));
    let mut child = quiet(&mut cmd).spawn()?;
    if let Err(e) = job.assign(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(other(format!("no se pudo asignar sshd al Job: {}", e)));
    }
    Ok(child)
}

fn native_present() -> bool {
    system32()
        .map(|s| {
            let d = s.join("OpenSSH");
            d.join("sshd.exe").is_file() && d.join("ssh-keygen.exe").is_file()
        })
        .unwrap_or(false)
}
pub fn dism_add_args() -> Vec<String> {
    vec![
        "/Online".into(),
        "/Add-Capability".into(),
        format!("/CapabilityName:{}", CAPABILITY),
        "/NoRestart".into(),
        "/Quiet".into(),
    ]
}
pub fn dism_repair_args() -> Vec<String> {
    vec![
        "/Online".into(),
        "/Cleanup-Image".into(),
        "/RestoreHealth".into(),
        "/NoRestart".into(),
        "/Quiet".into(),
    ]
}
pub fn hex_code(code: i32) -> String {
    format!("0x{:08X}", code as u32)
}
/// Lanza DISM y espera su codigo de salida. Si el servicio se detiene, DISM se deja
/// terminar por su cuenta (cortar una operacion de componentes a medias es peor).
fn run_dism(args: &[String], timeout: Duration, low: bool, stopping: &AtomicBool) -> io::Result<i32> {
    let sys = system32().ok_or_else(|| other("no se encuentra System32".into()))?;
    let mut cmd = Command::new(sys.join("Dism.exe"));
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | if low { IDLE_PRIORITY_CLASS } else { 0 });
    let mut child = cmd.spawn()?;
    let t0 = Instant::now();
    loop {
        if let Some(st) = child.try_wait()? {
            return Ok(st.code().unwrap_or(-1));
        }
        if stopping.load(Ordering::SeqCst) {
            return Err(other("servicio detenido durante la operacion".into()));
        }
        if t0.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(other("DISM no termino a tiempo".into()));
        }
        std::thread::sleep(TICK);
    }
}
fn dism_outcome(r: &io::Result<i32>) -> String {
    match r {
        Ok(c) => format!("DISM devolvio {}", hex_code(*c)),
        Err(e) => e.to_string(),
    }
}
fn set_status(s: &str) {
    log::info!("Asopo SSH nativo: {}", s);
    if let Some(d) = data_dir() {
        if d.is_dir() {
            let _ = fs::write(d.join(STATUS_FILE), format!("{}\n", s));
        }
    }
}
/// Devuelve true si hay que terminar.
fn sleep_or_stop(d: Duration, stopping: &AtomicBool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < d {
        if stopping.load(Ordering::SeqCst) {
            return true;
        }
        std::thread::sleep(TICK);
    }
    stopping.load(Ordering::SeqCst)
}
/// Hilo aparte: deja instalado el OpenSSH Server nativo de Windows. No arranca ni
/// configura el servicio sshd del sistema; el Host solo usa el ejecutable.
pub fn install_native(stopping: Arc<AtomicBool>) {
    if native_present() {
        return;
    }
    if sleep_or_stop(INSTALL_FIRST_DELAY, &stopping) {
        return;
    }
    let mut attempt: usize = 0;
    let mut last_repair: Option<Instant> = None;
    loop {
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        if disabled() {
            if sleep_or_stop(Duration::from_secs(60), &stopping) {
                return;
            }
            continue;
        }
        if native_present() {
            set_status("OpenSSH Server de Windows instalado");
            return;
        }
        let wait = INSTALL_RETRY_SECS[attempt.min(INSTALL_RETRY_SECS.len() - 1)];
        set_status(&format!("instalando OpenSSH Server de Windows (intento {})", attempt + 1));
        let first = run_dism(&dism_add_args(), DISM_INSTALL_TIMEOUT, false, &stopping);
        if native_present() {
            set_status("OpenSSH Server de Windows instalado");
            return;
        }
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        let why = dism_outcome(&first);
        let accepted = matches!(first, Ok(0) | Ok(3010));
        let can_repair = last_repair.map(|t| t.elapsed() >= REPAIR_MIN_INTERVAL).unwrap_or(true);
        if accepted {
            set_status(&format!(
                "no instalado: {} pero sshd.exe no aparece (puede faltar un reinicio). Reintento en {} min",
                why,
                wait / 60
            ));
        } else if can_repair {
            set_status(&format!(
                "la instalacion fallo ({}); reparando el almacen de componentes de Windows",
                why
            ));
            last_repair = Some(Instant::now());
            let rep = run_dism(&dism_repair_args(), DISM_REPAIR_TIMEOUT, true, &stopping);
            if stopping.load(Ordering::SeqCst) {
                return;
            }
            let rep_why = dism_outcome(&rep);
            set_status(&format!("reparacion terminada ({}); reintentando la instalacion", rep_why));
            let second = run_dism(&dism_add_args(), DISM_INSTALL_TIMEOUT, false, &stopping);
            if native_present() {
                set_status("OpenSSH Server de Windows instalado (tras reparar el almacen)");
                return;
            }
            if stopping.load(Ordering::SeqCst) {
                return;
            }
            set_status(&format!(
                "no instalado: instalacion: {}; reparacion: {}; tras reparar: {}. Reintento en {} min",
                why,
                rep_why,
                dism_outcome(&second),
                wait / 60
            ));
        } else {
            set_status(&format!("no instalado: {}. Reintento en {} min", why, wait / 60));
        }
        attempt += 1;
        if sleep_or_stop(Duration::from_secs(wait), &stopping) {
            return;
        }
    }
}

fn disabled() -> bool {
    data_dir().map(|d| d.join(DISABLED_FLAG).exists()).unwrap_or(false)
}

fn stop(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// Bucle supervisor. Termina cuando stopping pasa a true.
pub fn supervise(stopping: Arc<AtomicBool>) {
    let job = match Job::kill_on_close() {
        Ok(j) => j,
        Err(e) => {
            log::error!("Asopo SSH: no se pudo crear el Job ({}); SSH no disponible", e);
            return;
        }
    };
    let mut child: Option<Child> = None;
    let mut started = Instant::now();
    let mut backoff = BACKOFF_MIN;
    let mut next_try = Instant::now();
    let mut last_err = String::new();
    let mut was_disabled = false;
    let mut child_bundled = false;
    while !stopping.load(Ordering::SeqCst) {
        let off = disabled();
        if !off && child.is_some() && child_bundled && native_present() {
            log::info!("Asopo SSH: OpenSSH de Windows ya instalado; se deja la copia incluida");
            stop(&mut child);
            child_bundled = false;
            next_try = Instant::now();
            backoff = BACKOFF_MIN;
        }
        if off != was_disabled {
            log::info!("Asopo SSH: {}", if off { "desactivado en este equipo" } else { "activado" });
            was_disabled = off;
            next_try = Instant::now();
            backoff = BACKOFF_MIN;
        }
        if off {
            stop(&mut child);
        } else if let Some(c) = child.as_mut() {
            match c.try_wait() {
                Ok(None) => {}
                Ok(Some(st)) => {
                    log::warn!("Asopo SSH: sshd termino ({})", st);
                    child = None;
                    backoff = if started.elapsed() >= HEALTHY_AFTER {
                        BACKOFF_MIN
                    } else {
                        (backoff * 2).min(BACKOFF_MAX)
                    };
                    next_try = Instant::now() + backoff;
                }
                Err(e) => {
                    log::warn!("Asopo SSH: estado de sshd desconocido ({})", e);
                    stop(&mut child);
                    next_try = Instant::now() + backoff;
                }
            }
        } else if Instant::now() >= next_try {
            match paths().and_then(|p| prepare(&p).and_then(|cfg| spawn(&p, &cfg, &job).map(|c| (c, p.bundled)))) {
                Ok((c, bundled)) => {
                    log::info!(
                        "Asopo SSH: sshd privado en 127.0.0.1:{} (pid {}, {})",
                        PORT,
                        c.id(),
                        if bundled { "copia incluida en el Host" } else { "OpenSSH de este Windows" }
                    );
                    child = Some(c);
                    child_bundled = bundled;
                    started = Instant::now();
                    last_err.clear();
                }
                Err(e) => {
                    let msg = e.to_string();
                    if msg != last_err {
                        log::warn!("Asopo SSH: no arranca: {}", msg);
                        last_err = msg;
                    }
                    backoff = (backoff * 2).min(BACKOFF_MAX);
                    next_try = Instant::now() + backoff;
                }
            }
        }
        std::thread::sleep(TICK);
    }
    stop(&mut child);
    log::info!("Asopo SSH: supervisor detenido");
}

pub fn start_supervisor(stopping: Arc<AtomicBool>) -> io::Result<JoinHandle<()>> {
    let s2 = stopping.clone();
    if let Err(e) = std::thread::Builder::new()
        .name("asopo-ssh-native".into())
        .spawn(move || install_native(s2))
    {
        log::warn!("Asopo SSH nativo: no se pudo crear el hilo de instalacion: {}", e);
    }
    std::thread::Builder::new()
        .name("asopo-ssh".into())
        .spawn(move || supervise(stopping))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_is_loopback_key_only() {
        let c = sshd_config(Path::new(r"C:\Windows\System32\config\systemprofile\AppData\Local\AsopoHostSsh"), PORT, None);
        assert!(c.lines().any(|l| l == "Subsystem sftp sftp-server.exe"));
        let b = sshd_config(
            Path::new(r"C:\Windows\System32\config\systemprofile\AppData\Local\AsopoHostSsh"),
            PORT,
            Some(Path::new(r"C:\Program Files\Asopo Host\openssh\sftp-server.exe")),
        );
        assert!(b.lines().any(|l| l == "Subsystem sftp \"C:/Program Files/Asopo Host/openssh/sftp-server.exe\""));
        assert!(!b.contains('\\'));
        for line in [
            "Port 21122",
            "ListenAddress 127.0.0.1",
            "AddressFamily inet",
            "PasswordAuthentication no",
            "KbdInteractiveAuthentication no",
            "PermitEmptyPasswords no",
            "PubkeyAuthentication yes",
            "AllowTcpForwarding no",
            "GatewayPorts no",
            "StrictModes yes",
            "AuthorizedKeysFile C:/Windows/System32/config/systemprofile/AppData/Local/AsopoHostSsh/authorized_keys",
            "HostKey C:/Windows/System32/config/systemprofile/AppData/Local/AsopoHostSsh/ssh_host_ed25519_key",
        ] {
            assert!(c.lines().any(|l| l == line), "falta: {}", line);
        }
        assert_eq!(c.lines().filter(|l| l.starts_with("ListenAddress")).count(), 1);
        assert!(!c.contains('\\'));
    }
    #[test]
    fn dism_commands_are_the_microsoft_ones() {
        assert_eq!(dism_add_args(), ["/Online", "/Add-Capability", "/CapabilityName:OpenSSH.Server~~~~0.0.1.0", "/NoRestart", "/Quiet"]);
        assert_eq!(dism_repair_args(), ["/Online", "/Cleanup-Image", "/RestoreHealth", "/NoRestart", "/Quiet"]);
        assert_eq!(hex_code(-2146498529), "0x800F081F");
        assert!(INSTALL_RETRY_SECS.iter().all(|s| *s >= 3600));
        assert!(REPAIR_MIN_INTERVAL >= Duration::from_secs(12 * 3600));
    }
    #[test]
    fn bundled_list_is_complete_and_hashed() {
        for need in ["sshd.exe", "ssh-shellhost.exe", "sftp-server.exe", "scp.exe", "ssh-keygen.exe", "libcrypto.dll"] {
            assert!(BUNDLED.iter().any(|(n, _)| *n == need), "falta {}", need);
        }
        for (n, h) in BUNDLED {
            assert!(h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()), "{}", n);
            assert!(!n.contains('/') && !n.contains('\\') && !n.contains(".."));
        }
        assert!(!BUNDLED_DIR_NAME.contains(' '));
    }
    #[test]
    fn config_paths_have_no_spaces() {
        assert!(!DATA_DIR_NAME.contains(' '));
    }
    #[test]
    fn keys_are_public_ed25519_single_line() {
        assert!(!TECH_KEYS.is_empty());
        for k in TECH_KEYS {
            assert!(k.starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5"), "{}", k);
            assert!(!k.contains('\n') && !k.contains("PRIVATE"));
        }
        assert_eq!(authorized_keys().lines().count(), TECH_KEYS.len());
    }
    #[test]
    fn job_struct_layout() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<JobBasicLimit>(), 64);
    }
}
