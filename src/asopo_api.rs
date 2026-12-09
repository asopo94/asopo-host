//! Asopo Host: trato con la API de la consola propia.
//!
//! 1. Cabecera que identifica a un Asopo Host en sus envios a la API (latido, inventario y
//!    registro de conexiones). El proxy de la consola rechaza esos envios si no la traen.
//!    El valor entra al compilar (variable ASOPO_HOST_API_KEY); no esta en el arbol de fuentes.
//!    Es un secreto compartido por todos los Host: frena envios anonimos desde Internet,
//!    no a quien tenga un Host instalado.
//! 2. Como reconoce esta API que ha guardado un registro de auditoria.

/// "X-Asopo-Host-Key: <valor>" o cadena vacia si se compilo sin clave.
pub fn host_header() -> &'static str {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| header_for(option_env!("ASOPO_HOST_API_KEY")))
}

fn header_for(key: Option<&str>) -> String {
    match key.map(|k| k.trim()) {
        Some(k) if !k.is_empty() => format!("X-Asopo-Host-Key: {}", k),
        _ => String::new(),
    }
}

/// La API de la consola responde {"code":0,"message":"success",...} cuando ha guardado el
/// registro. El codigo original solo daba por bueno un cuerpo vacio y reenviaba lo demas:
/// cada conexion quedaba anotada tres veces y con hasta 40 s de retraso.
pub fn audit_stored(body: &str) -> bool {
    match serde_json::from_str::<serde_json::Value>(body.trim()) {
        Ok(v) => {
            let has_error = v
                .get("error")
                .map(|e| !e.is_null() && e.as_str().map(|s| !s.is_empty()).unwrap_or(true))
                .unwrap_or(false);
            !has_error && v.get("code").and_then(|c| c.as_i64()) == Some(0)
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cabecera() {
        assert_eq!(header_for(None), "");
        assert_eq!(header_for(Some("")), "");
        assert_eq!(header_for(Some("   ")), "");
        assert_eq!(header_for(Some(" abc123 ")), "X-Asopo-Host-Key: abc123");
        // formato "Nombre: valor" que entiende post_request (una sola cabecera)
        let h = header_for(Some("k"));
        assert_eq!(h.splitn(2, ": ").count(), 2);
    }

    #[test]
    fn auditoria_guardada() {
        assert!(audit_stored(r#"{"code":0,"message":"success","data":""}"#));
        assert!(audit_stored("  {\"code\":0}\n"));
        assert!(!audit_stored(""));
        assert!(!audit_stored("<html>mantenimiento</html>"));
        assert!(!audit_stored(r#"{"error":"db write failed"}"#));
        assert!(!audit_stored(r#"{"code":0,"error":"algo"}"#));
        assert!(!audit_stored(r#"{"code":101,"message":"params error"}"#));
        assert!(!audit_stored(r#"{"code":403,"message":"Deshabilitado por seguridad"}"#));
        assert!(!audit_stored(r#"{"code":"0"}"#));
        assert!(!audit_stored("[]"));
    }
}
