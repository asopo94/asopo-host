//! Asopo Host 20261214 (orden de Alfonso): «Solicitar ayuda».
//!
//! El usuario abre un caso de servicio desde la ventana del Host. Los técnicos lo ven en Asopo Soporte y
//! piden acceso; sin contraseña, el usuario lo acepta en su pantalla (ventana de conexión).
//! La ventana (Flutter) llega aquí por main_set_common/main_get_common, sin tocar el puente:
//!   main_set_common("asopo-case-open", json)      abre (o actualiza) el caso de este equipo
//!   main_set_common("asopo-case-refresh", json)   consulta el estado del caso
//!   main_set_common("asopo-case-cancel", json)    lo cancela
//!   main_get_common("asopo-case-state")           resultado: {"busy","ok","error","caso"}
//! El envío lleva la cabecera de Host y el id/uuid de este equipo; el servidor comprueba que el uuid es el
//! registrado en el servidor de ID para ese ID.
use hbb_common::{
    log,
    serde_json::{self, json, Value},
    tokio,
};
use std::sync::Mutex;

static STATE: Mutex<Option<Value>> = Mutex::new(None);
static SEQ: Mutex<u64> = Mutex::new(0);

fn snapshot() -> Value {
    STATE.lock().unwrap().clone().unwrap_or_else(|| json!({"busy": false, "ok": true, "error": "", "caso": null}))
}

pub fn get(key: &str) -> Option<String> {
    if key == "asopo-case-state" {
        return Some(snapshot().to_string());
    }
    None
}

/// Devuelve true si la clave es de «Solicitar ayuda»; la petición sigue en un hilo propio.
pub fn set(key: &str, value: &str) -> bool {
    let action = match key {
        "asopo-case-open" => "open",
        "asopo-case-refresh" => "refresh",
        "asopo-case-cancel" => "cancel",
        _ => return false,
    };
    let seq = {
        let mut s = SEQ.lock().unwrap();
        *s += 1;
        *s
    };
    {
        let mut st = STATE.lock().unwrap();
        let mut v = st.clone().unwrap_or_else(|| json!({"caso": null}));
        v["busy"] = json!(true);
        v["ok"] = json!(true);
        v["error"] = json!("");
        *st = Some(v);
    }
    let value = value.to_owned();
    std::thread::spawn(move || {
        let (ok, error, caso) = run(action, &value);
        if *SEQ.lock().unwrap() != seq {
            return; // ya hay una petición más reciente; su resultado manda
        }
        let mut st = STATE.lock().unwrap();
        let prev = st.as_ref().and_then(|v| v.get("caso").cloned()).unwrap_or(Value::Null);
        *st = Some(json!({
            "busy": false,
            "ok": ok,
            "error": error,
            // Si falla la red se conserva el último estado conocido del caso.
            "caso": if ok { caso } else { prev },
        }));
    });
    true
}

fn text(v: &Value, k: &str, max: usize) -> String {
    let s = v.get(k).and_then(|x| x.as_str()).unwrap_or("");
    s.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_owned()
}

/// ID: el que muestra la ventana (solo cifras); si no llega, el de la configuración.
pub(crate) fn pick_id(hint: &str, fallback: impl FnOnce() -> String) -> Option<String> {
    let id: String = hint.chars().filter(|c| c.is_ascii_digit()).collect();
    let id = if (6..=16).contains(&id.len()) { id } else { fallback() };
    if (6..=16).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit()) {
        Some(id)
    } else {
        None
    }
}

pub(crate) fn build_body(action: &str, id: &str, uuid: &str, v: &Value, hostname: &str, user: &str) -> (&'static str, Value) {
    match action {
        "open" => (
            "/api/asopo/caso",
            json!({
                "id": id, "uuid": uuid,
                "nombre": text(v, "nombre", 80),
                "descripcion": text(v, "descripcion", 1000),
                "contacto": text(v, "contacto", 120),
                "hostname": hostname, "usuario": user,
            }),
        ),
        "cancel" => ("/api/asopo/caso/host", json!({"id": id, "uuid": uuid, "accion": "cancelar"})),
        _ => ("/api/asopo/caso/host", json!({"id": id, "uuid": uuid})),
    }
}

/// (ok, error, caso)
pub(crate) fn parse_reply(status: u16, body: &str) -> (bool, String, Value) {
    let v: Value = serde_json::from_str(body.trim()).unwrap_or(Value::Null);
    if status == 200 {
        if let Some(c) = v.get("caso") {
            if c.is_null() || c.get("num").and_then(|n| n.as_i64()).is_some() {
                return (true, String::new(), c.clone());
            }
        }
        return (false, "Respuesta no válida del servidor.".to_owned(), Value::Null);
    }
    let msg = v
        .get("error")
        .and_then(|e| e.as_str())
        .filter(|e| !e.is_empty())
        .map(|e| e.to_owned())
        .unwrap_or_else(|| match status {
            403 => "Este equipo todavía no está registrado en el servidor de Informática Asopo.".to_owned(),
            429 => "Demasiadas solicitudes desde este equipo. Inténtelo más tarde.".to_owned(),
            _ => format!("No se pudo enviar la solicitud (servidor: {}).", status),
        });
    (false, msg, Value::Null)
}

#[tokio::main(flavor = "current_thread")]
async fn post(path: &str, body: String) -> hbb_common::ResultType<(u16, String)> {
    crate::common::post_request_with_status(
        format!("{}{}", crate::asopo_host::API, path),
        body,
        crate::asopo_api::host_header(),
    )
    .await
}

fn run(action: &str, value: &str) -> (bool, String, Value) {
    let v: Value = serde_json::from_str(value).unwrap_or(Value::Null);
    let hint = v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_owned();
    let Some(id) = pick_id(&hint, || hbb_common::config::Config::get_id()) else {
        return (false, "Este equipo todavía no tiene ID. Espere unos segundos y vuelva a intentarlo.".to_owned(), Value::Null);
    };
    if action == "open" && (text(&v, "nombre", 80).is_empty() || text(&v, "descripcion", 1000).chars().count() < 3) {
        return (false, "Indique su nombre y describa el problema.".to_owned(), Value::Null);
    }
    let uuid = crate::encode64(hbb_common::get_uuid());
    let (path, body) = build_body(action, &id, &uuid, &v, &crate::common::hostname(), &crate::common::username());
    match post(path, body.to_string()) {
        Ok((status, text)) => {
            let r = parse_reply(status, &text);
            if !r.0 {
                log::warn!("Asopo Host: caso de servicio ({}) respuesta {}", action, status);
            }
            r
        }
        Err(e) => {
            log::warn!("Asopo Host: caso de servicio ({}) sin conexión: {}", action, e);
            (false, "No hay conexión con el servidor de Informática Asopo. Compruebe Internet y vuelva a intentarlo.".to_owned(), Value::Null)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_de_la_ventana_o_de_la_configuracion() {
        assert_eq!(pick_id("342 835 487", || "1".into()), Some("342835487".into()));
        assert_eq!(pick_id("", || "123456789".into()), Some("123456789".into()));
        assert_eq!(pick_id("12", || "".into()), None);
        assert_eq!(pick_id("abc", || "12a456789".into()), None);
    }

    #[test]
    fn cuerpo_del_caso() {
        let v = json!({"nombre": " Laura\u{0} ", "descripcion": "No imprime\nel ticket", "contacto": "600"});
        let (p, b) = build_body("open", "100000002", "dXU=", &v, "CAJA1", "tienda");
        assert_eq!(p, "/api/asopo/caso");
        assert_eq!(b["nombre"], "Laura");
        assert_eq!(b["descripcion"], "No imprime\nel ticket");
        assert_eq!(b["id"], "100000002");
        assert_eq!(b["uuid"], "dXU=");
        assert_eq!(b["hostname"], "CAJA1");
        let (p, b) = build_body("cancel", "1", "u", &v, "", "");
        assert_eq!(p, "/api/asopo/caso/host");
        assert_eq!(b["accion"], "cancelar");
        assert!(b.get("nombre").is_none());
        let (p, b) = build_body("refresh", "1", "u", &v, "", "");
        assert_eq!(p, "/api/asopo/caso/host");
        assert!(b.get("accion").is_none());
        let long = json!({"nombre": "x".repeat(300), "descripcion": "y".repeat(3000)});
        let (_, b) = build_body("open", "1", "u", &long, "", "");
        assert_eq!(b["nombre"].as_str().unwrap().len(), 80);
        assert_eq!(b["descripcion"].as_str().unwrap().len(), 1000);
    }

    #[test]
    fn respuestas() {
        let (ok, e, c) = parse_reply(200, r#"{"caso":{"num":7,"state":"abierto","tech":""}}"#);
        assert!(ok && e.is_empty() && c["num"] == 7);
        let (ok, _, c) = parse_reply(200, r#"{"caso":null}"#);
        assert!(ok && c.is_null());
        let (ok, e, _) = parse_reply(200, "<html>");
        assert!(!ok && !e.is_empty());
        let (ok, e, _) = parse_reply(400, r#"{"error":"Indique su nombre y describa el problema."}"#);
        assert!(!ok && e.starts_with("Indique"));
        let (ok, e, _) = parse_reply(403, "");
        assert!(!ok && e.contains("registrado"));
        let (ok, e, _) = parse_reply(429, "{}");
        assert!(!ok && e.contains("Demasiadas"));
        let (ok, e, _) = parse_reply(502, "");
        assert!(!ok && e.contains("502"));
    }

    #[test]
    fn claves_propias() {
        assert!(get("otra").is_none());
        assert!(!set("otra", ""));
        let s: Value = serde_json::from_str(&get("asopo-case-state").unwrap()).unwrap();
        assert_eq!(s["busy"], false);
    }
}
