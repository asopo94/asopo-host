// Asopo Host, derivado AGPL, modificaciones 2026-12-08.
//! Inventario basico del equipo para la ficha de Asopo Soporte: tipo de RAM, placa base,
//! disco del sistema (tamano y libre), IP local y compilacion del Host.
//!
//! Se lee con llamadas de Windows (SMBIOS, registro, volumen); no se lanza ningun proceso.
//! El resultado es una sola linea, "RAM: ... | Placa: ... | Disco C: ... | IP local: ... |
//! Host: ...", que se anade al campo "memory" que el Host ya envia al servidor (el servidor
//! solo guarda campos fijos). Asopo Soporte la separa por " | " y "Etiqueta: valor".
use std::{
    net::UdpSocket,
    sync::Mutex,
    time::{Duration, Instant},
};

/// Compilacion del Host; package-host comprueba que coincide con la revision del MSI.
pub const HOST_BUILD: &str = "1.5.4.1217";
const TTL: Duration = Duration::from_secs(3600);
const RSMB: u32 = 0x5253_4D42; // 'RSMB'
const HKLM: isize = 0x8000_0002u32 as i32 as isize;
const RRF_RT_REG_SZ: u32 = 0x0000_0002;
const MAX_VALUE: usize = 80;

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemFirmwareTable(provider: u32, id: u32, buf: *mut u8, size: u32) -> u32;
    fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        key: isize,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        len: *mut u32,
    ) -> i32;
}

static CACHE: Mutex<Option<(Instant, String)>> = Mutex::new(None);

/// Linea de inventario; se recalcula como mucho una vez por hora.
pub fn cached() -> String {
    let mut c = match CACHE.lock() {
        Ok(c) => c,
        Err(_) => return String::new(),
    };
    if let Some((t, s)) = c.as_ref() {
        if t.elapsed() < TTL {
            return s.clone();
        }
    }
    let s = collect();
    *c = Some((Instant::now(), s.clone()));
    s
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dimm {
    pub kind: u8,
    pub mb: u64,
    pub mhz: u32,
}

/// Modulos de memoria instalados, de la tabla SMBIOS en bruto (estructuras de tipo 17).
pub fn parse_dimms(raw: &[u8]) -> Vec<Dimm> {
    let mut out = Vec::new();
    if raw.len() < 8 {
        return out;
    }
    let len = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
    let end = 8usize.saturating_add(len).min(raw.len());
    let t = &raw[8..end];
    let mut i = 0usize;
    while i + 4 <= t.len() {
        let ty = t[i];
        let l = t[i + 1] as usize;
        if l < 4 || i + l > t.len() {
            break;
        }
        if ty == 17 && l >= 0x15 {
            let s = &t[i..i + l];
            let size = u16::from_le_bytes([s[0x0C], s[0x0D]]);
            let mb = if size == 0 || size == 0xFFFF {
                0
            } else if size == 0x7FFF {
                if l >= 0x20 {
                    (u32::from_le_bytes([s[0x1C], s[0x1D], s[0x1E], s[0x1F]]) & 0x7FFF_FFFF) as u64
                } else {
                    0
                }
            } else if size & 0x8000 != 0 {
                ((size & 0x7FFF) as u64) / 1024
            } else {
                size as u64
            };
            if mb > 0 {
                let mut mhz = if l >= 0x17 {
                    u16::from_le_bytes([s[0x15], s[0x16]]) as u32
                } else {
                    0
                };
                if mhz == 0xFFFF {
                    mhz = 0;
                }
                out.push(Dimm { kind: s[0x12], mb, mhz });
            }
        }
        if ty == 127 {
            break;
        }
        // Tras la parte fija van las cadenas, terminadas en doble NUL.
        let mut j = i + l;
        while j + 1 < t.len() && !(t[j] == 0 && t[j + 1] == 0) {
            j += 1;
        }
        i = j + 2;
    }
    out
}

fn kind_name(k: u8) -> String {
    match k {
        0x12 => "DDR".into(),
        0x13 | 0x14 => "DDR2".into(),
        0x18 => "DDR3".into(),
        0x1A => "DDR4".into(),
        0x1B => "LPDDR".into(),
        0x1C => "LPDDR2".into(),
        0x1D => "LPDDR3".into(),
        0x1E => "LPDDR4".into(),
        0x22 => "DDR5".into(),
        0x23 => "LPDDR5".into(),
        _ => format!("tipo {}", k),
    }
}

/// "DDR4 2x8 GB 3200 MHz"; vacio si no hay modulos.
pub fn format_ram(d: &[Dimm]) -> String {
    if d.is_empty() {
        return String::new();
    }
    let mut kinds: Vec<String> = Vec::new();
    let mut sizes: Vec<(u64, usize)> = Vec::new();
    let mut speeds: Vec<u32> = Vec::new();
    for m in d {
        let k = kind_name(m.kind);
        if !kinds.contains(&k) {
            kinds.push(k);
        }
        let gb = (m.mb + 512) / 1024;
        match sizes.iter_mut().find(|(g, _)| *g == gb) {
            Some(e) => e.1 += 1,
            None => sizes.push((gb, 1)),
        }
        if m.mhz > 0 && !speeds.contains(&m.mhz) {
            speeds.push(m.mhz);
        }
    }
    sizes.sort_by(|a, b| b.0.cmp(&a.0));
    speeds.sort();
    let mut s = kinds.join("/");
    s.push(' ');
    s.push_str(
        &sizes
            .iter()
            .map(|(g, n)| format!("{}x{} GB", n, g))
            .collect::<Vec<_>>()
            .join(" + "),
    );
    if !speeds.is_empty() {
        s.push(' ');
        s.push_str(&speeds.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("/"));
        s.push_str(" MHz");
    }
    s
}

/// Una linea, sin separadores propios ni caracteres de control, acotada.
pub fn clean(v: &str) -> String {
    let mut s: String = v
        .chars()
        .map(|c| if c.is_control() || c == '|' { ' ' } else { c })
        .collect();
    while s.contains("  ") {
        s = s.replace("  ", " ");
    }
    s.trim().chars().take(MAX_VALUE).collect()
}

pub fn join(ram: &str, board: &str, disk: &str, ip: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (label, v) in [("RAM", ram), ("Placa", board)] {
        let v = clean(v);
        if !v.is_empty() {
            parts.push(format!("{}: {}", label, v));
        }
    }
    let disk = clean(disk);
    if !disk.is_empty() {
        parts.push(disk);
    }
    let ip = clean(ip);
    if !ip.is_empty() {
        parts.push(format!("IP local: {}", ip));
    }
    parts.push(format!("Host: {}", HOST_BUILD));
    parts.join(" | ")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn smbios() -> Vec<u8> {
    unsafe {
        let n = GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0);
        if n == 0 || n > 1024 * 1024 {
            return Vec::new();
        }
        let mut buf = vec![0u8; n as usize];
        let got = GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr(), n);
        if got == 0 || got > n {
            return Vec::new();
        }
        buf.truncate(got as usize);
        buf
    }
}

fn reg_string(subkey: &str, value: &str) -> String {
    let (k, v) = (wide(subkey), wide(value));
    let mut buf = vec![0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKLM,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut u8,
            &mut len,
        )
    };
    if rc != 0 {
        return String::new();
    }
    let n = ((len as usize) / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]);
    s.trim_end_matches('\0').to_string()
}

fn board() -> String {
    const KEY: &str = "HARDWARE\\DESCRIPTION\\System\\BIOS";
    let m = reg_string(KEY, "BaseBoardManufacturer");
    let p = reg_string(KEY, "BaseBoardProduct");
    format!("{} {}", m.trim(), p.trim()).trim().to_string()
}

fn disk() -> String {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let letter = drive.chars().next().filter(|c| c.is_ascii_alphabetic()).unwrap_or('C').to_ascii_uppercase();
    let root = wide(&format!("{}:\\", letter));
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut avail, &mut total, &mut free) };
    if ok == 0 || total == 0 {
        return String::new();
    }
    const GB: u64 = 1024 * 1024 * 1024;
    format!("Disco {}: {} GB, {} GB libres", letter, (total + GB / 2) / GB, (free + GB / 2) / GB)
}

/// IP de la interfaz por la que sale el trafico. No envia nada: connect en UDP solo elige ruta.
fn local_ip() -> String {
    let s = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return String::new(),
    };
    if s.connect("1.1.1.1:80").is_err() {
        return String::new();
    }
    match s.local_addr() {
        Ok(a) if !a.ip().is_unspecified() && !a.ip().is_loopback() => a.ip().to_string(),
        _ => String::new(),
    }
}

pub fn collect() -> String {
    join(&format_ram(&parse_dimms(&smbios())), &board(), &disk(), &local_ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dimm(kind: u8, size: u16, ext_mb: u32, mhz: u16) -> Vec<u8> {
        let mut s = vec![0u8; 0x28];
        s[0] = 17;
        s[1] = 0x28;
        s[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
        s[0x12] = kind;
        s[0x15..0x17].copy_from_slice(&mhz.to_le_bytes());
        s[0x1C..0x20].copy_from_slice(&ext_mb.to_le_bytes());
        s.extend_from_slice(b"DIMM 1\0Marca\0\0");
        s
    }
    fn table(structs: &[Vec<u8>]) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::new();
        body.extend_from_slice(&[0, 4, 0, 0, 0, 0]); // tipo 0 sin cadenas
        for s in structs {
            body.extend_from_slice(s);
        }
        body.extend_from_slice(&[127, 4, 0, 0, 0, 0]);
        let mut raw = vec![0, 3, 4, 0];
        raw.extend_from_slice(&(body.len() as u32).to_le_bytes());
        raw.extend_from_slice(&body);
        raw
    }

    #[test]
    fn parses_modules_and_skips_empty_slots() {
        let raw = table(&[
            dimm(0x1A, 8192, 0, 3200),
            dimm(0x1A, 0, 0, 0),
            dimm(0x1A, 8192, 0, 3200),
        ]);
        let d = parse_dimms(&raw);
        assert_eq!(d.len(), 2);
        assert_eq!(format_ram(&d), "DDR4 2x8 GB 3200 MHz");
    }
    #[test]
    fn extended_size_and_mixed_modules() {
        let raw = table(&[dimm(0x22, 0x7FFF, 32768, 4800), dimm(0x22, 16384, 0, 4800)]);
        assert_eq!(format_ram(&parse_dimms(&raw)), "DDR5 1x32 GB + 1x16 GB 4800 MHz");
    }
    #[test]
    fn garbage_does_not_panic() {
        assert!(parse_dimms(&[]).is_empty());
        assert!(parse_dimms(&[1, 2, 3, 4, 0xFF, 0xFF, 0xFF, 0x7F, 17, 0xFF]).is_empty());
        assert!(parse_dimms(&[0, 0, 0, 0, 4, 0, 0, 0, 17, 2, 0, 0]).is_empty());
        assert_eq!(format_ram(&[]), "");
    }
    #[test]
    fn line_is_single_and_bounded() {
        let l = join("DDR4 1x8 GB", "ACME | Placa\r\n rara", "Disco C: 232 GB, 152 GB libres", "192.168.1.130");
        assert_eq!(
            l,
            format!("RAM: DDR4 1x8 GB | Placa: ACME Placa rara | Disco C: 232 GB, 152 GB libres | IP local: 192.168.1.130 | Host: {}", HOST_BUILD)
        );
        assert!(!l.contains('\n'));
        assert!(clean(&"x".repeat(500)).len() <= MAX_VALUE);
        assert_eq!(join("", "", "", ""), format!("Host: {}", HOST_BUILD));
    }
    #[test]
    fn real_machine_line() {
        let l = collect();
        println!("INVENTARIO: {}", l);
        assert!(l.ends_with(&format!("Host: {}", HOST_BUILD)));
    }
}
