//! Comandos locales del escritorio: sesión, caché SQLite, outbox y sincronización.

mod api;
mod db;
mod fud;
mod seguridad;
mod sync;

use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::Manager;
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct Sesion {
    pub(crate) access_token: String,
    pub(crate) access_expira_en: DateTime<Utc>,
    pub(crate) refresh_token: String,
    pub(crate) refresh_expira_en: DateTime<Utc>,
    pub(crate) usuario_id: String,
    pub(crate) nombre: String,
    pub(crate) correo: String,
    pub(crate) permisos: Vec<String>,
    pub(crate) roles: Vec<String>,
}

pub(crate) struct EstadoApp {
    pub(crate) ruta_db: PathBuf,
    pub(crate) base_url: Mutex<String>,
    pub(crate) sesion: Mutex<Option<Sesion>>,
    pub(crate) refresco: tokio::sync::Mutex<()>,
    pub(crate) fud_db: tokio::sync::RwLock<Option<sqlx::PgPool>>,
}

#[derive(Serialize)]
struct SesionInfo {
    nombre: String,
    usuario_id: String,
    permisos: Vec<String>,
    roles: Vec<String>,
}

#[derive(Serialize)]
struct DocumentoVista {
    nombre: String,
    mime: String,
    contenido_base64: String,
}

#[derive(Serialize)]
struct Expediente {
    id: String,
    numero: String,
    descripcion: String,
    estado: String,
    custodio_id: Option<String>,
    version: i64,
}

#[derive(Serialize)]
struct EstadoSync {
    estado: String,
    pendientes: i64,
    conflictos: i64,
    cursor: i64,
    ultima_sync: Option<String>,
    ultimo_error: Option<String>,
    usuario: Option<String>,
}

pub(crate) fn abrir(estado: &EstadoApp) -> Result<rusqlite::Connection, String> {
    db::abrir(&estado.ruta_db).map_err(|error| error.to_string())
}

pub(crate) fn empaquetar_binario(meta: &Value, bytes: &[u8]) -> Vec<u8> {
    let meta_bytes = serde_json::to_vec(meta).unwrap_or_else(|_| b"null".to_vec());
    let mut salida = Vec::with_capacity(4 + meta_bytes.len() + bytes.len());
    salida.extend_from_slice(&(meta_bytes.len() as u32).to_be_bytes());
    salida.extend_from_slice(&meta_bytes);
    salida.extend_from_slice(bytes);
    salida
}

pub(crate) fn respuesta_binaria(meta: Value, bytes: &[u8]) -> tauri::ipc::Response {
    tauri::ipc::Response::new(empaquetar_binario(&meta, bytes))
}

pub(crate) fn desempaquetar_binario(
    request: &tauri::ipc::Request<'_>,
) -> Result<(Value, Vec<u8>), String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes,
        _ => return Err("Se esperaba un cuerpo binario".to_string()),
    };
    if bytes.len() < 4 {
        return Err("Carga binaria inválida".to_string());
    }
    let meta_len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if bytes.len() < 4 + meta_len {
        return Err("Carga binaria inválida".to_string());
    }
    let meta: Value = serde_json::from_slice(&bytes[4..4 + meta_len])
        .map_err(|_| "Metadatos binarios inválidos".to_string())?;
    Ok((meta, bytes[4 + meta_len..].to_vec()))
}

fn base_url(estado: &EstadoApp) -> Result<String, String> {
    estado
        .base_url
        .lock()
        .map(|valor| valor.clone())
        .map_err(|_| "configuración bloqueada".to_string())
}

pub(crate) fn sesion_actual(estado: &EstadoApp) -> Result<Sesion, String> {
    let guardia = estado.sesion.lock().map_err(|_| "sesión bloqueada".to_string())?;
    guardia
        .as_ref()
        .cloned()
        .ok_or_else(|| "No hay una sesión iniciada".to_string())
}

fn guardar_sesion(estado: &EstadoApp, sesion: Sesion) -> Result<(), String> {
    let mut guardia = estado.sesion.lock().map_err(|_| "sesión bloqueada".to_string())?;
    *guardia = Some(sesion);
    Ok(())
}

fn limpiar_sesion(estado: &EstadoApp) -> Result<(), String> {
    let mut guardia = estado.sesion.lock().map_err(|_| "sesión bloqueada".to_string())?;
    *guardia = None;
    Ok(())
}

fn fecha_campo(valor: &Value, campo: &str) -> Result<DateTime<Utc>, String> {
    valor
        .get(campo)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("La respuesta no incluye {campo}"))?
        .parse::<DateTime<Utc>>()
        .map_err(|_| format!("{campo} no tiene un formato de fecha válido"))
}

fn requiere_sincronizacion_operativa(roles: &[String], permisos: &[String]) -> bool {
    let roles: Vec<String> = roles
        .iter()
        .map(|rol| rol.trim().to_ascii_uppercase())
        .collect();
    if roles.iter().any(|rol| rol == "ADMINISTRADOR") {
        return true;
    }
    let solo_administrativo = roles.iter().any(|rol| rol == "ADMINISTRATIVO");
    let solo_modulo_fuds = !roles.is_empty()
        && roles
            .iter()
            .all(|rol| matches!(rol.as_str(), "FUDS" | "REGISTRO" | "DAJ" | "AYUDAS"));
    let puede_sincronizar = permisos.iter().any(|permiso| permiso == "sync:pull");
    !solo_administrativo && !solo_modulo_fuds && puede_sincronizar
}

#[tauri::command]
async fn login(
    correo: String,
    password: String,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<SesionInfo, String> {
    let base = base_url(&estado)?;
    let respuesta = api::ClienteHttp::login(&base, &correo, &password).await?;

    let access_token = respuesta
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "La respuesta no incluye access_token".to_string())?
        .to_string();
    // Compatibilidad con servidores anteriores que no informaban la expiración.
    let access_expira_en = fecha_campo(&respuesta, "access_expira_en")
        .unwrap_or_else(|_| Utc::now() + chrono::Duration::minutes(18 * 60 - 5));
    let refresh_token = respuesta
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "La respuesta no incluye refresh_token".to_string())?
        .to_string();
    let refresh_expira_en = fecha_campo(&respuesta, "refresh_expira_en")
        .unwrap_or_else(|_| Utc::now() + chrono::Duration::hours(23));
    let usuario_id = respuesta
        .pointer("/usuario/id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "La respuesta no incluye el usuario".to_string())?
        .to_string();
    let nombre = respuesta
        .pointer("/usuario/nombre")
        .and_then(|v| v.as_str())
        .unwrap_or("Usuario")
        .to_string();
    let correo_sesion = respuesta
        .pointer("/usuario/correo")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| correo.trim().to_lowercase());

    let permisos: Vec<String> = respuesta
        .get("permisos")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    let roles: Vec<String> = respuesta
        .get("roles")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();

    if requiere_sincronizacion_operativa(&roles, &permisos) {
        let conexion = abrir(&estado)?;
        let clave_meta = format!("dispositivo:{usuario_id}");
        let dispositivo = match db::leer_meta(&conexion, &clave_meta) {
            Some(dispositivo) => Some(dispositivo),
            None => {
                let cliente = api::ClienteHttp::nuevo(&base, access_token.clone());
                match cliente.registrar_dispositivo("Escritorio institucional").await {
                    Ok(registro) => Some(
                        registro
                            .get("dispositivo_id")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| "No se pudo registrar el dispositivo".to_string())?
                            .to_string(),
                    ),
                    Err(error) if error.contains("HTTP 403") || error.contains("sync:pull") => None,
                    Err(error) => return Err(error),
                }
            }
        };
        if let Some(dispositivo) = dispositivo {
            db::escribir_meta(&conexion, &clave_meta, &dispositivo)
                .map_err(|error| error.to_string())?;
            db::escribir_meta(&conexion, "dispositivo_actual", &dispositivo)
                .map_err(|error| error.to_string())?;
        }
    }

    guardar_sesion(
        &estado,
        Sesion {
            access_token,
            access_expira_en,
            refresh_token,
            refresh_expira_en,
            usuario_id: usuario_id.clone(),
            nombre: nombre.clone(),
            correo: correo_sesion,
            permisos: permisos.clone(),
            roles: roles.clone(),
        },
    )?;
    Ok(SesionInfo { nombre, usuario_id, permisos, roles })
}

#[tauri::command]
async fn logout(estado: tauri::State<'_, EstadoApp>) -> Result<(), String> {
    if let (Ok(base), Ok(sesion)) = (base_url(&estado), sesion_actual(&estado)) {
        let token = token_actual(&estado, &base)
            .await
            .unwrap_or_else(|_| sesion.access_token.clone());
        let _ = reqwest::Client::new()
            .post(format!("{}/api/v1/auth/logout", base.trim_end_matches('/')))
            .bearer_auth(token)
            .send()
            .await;
    }
    limpiar_sesion(&estado)
}

#[tauri::command]
fn estado_sync(estado: tauri::State<'_, EstadoApp>) -> Result<EstadoSync, String> {
    let conexion = abrir(&estado)?;
    let (sync_estado, ultima_sync, ultimo_error): (String, Option<String>, Option<String>) = conexion
        .query_row(
            "SELECT estado, ultima_sync, ultimo_error FROM sync_status WHERE id = 1",
            [],
            |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?)),
        )
        .map_err(|error| error.to_string())?;

    let pendientes: i64 = conexion
        .query_row("SELECT count(*) FROM outbox WHERE estado = 'PENDIENTE'", [], |fila| fila.get(0))
        .map_err(|error| error.to_string())?;
    let conflictos: i64 = conexion
        .query_row("SELECT count(*) FROM sync_conflicts WHERE resuelto_en IS NULL", [], |fila| fila.get(0))
        .map_err(|error| error.to_string())?;

    let usuario = estado
        .sesion
        .lock()
        .map_err(|_| "sesión bloqueada".to_string())?
        .as_ref()
        .map(|sesion| sesion.nombre.clone());

    Ok(EstadoSync {
        estado: sync_estado,
        pendientes,
        conflictos,
        cursor: db::cursor(&conexion),
        ultima_sync,
        ultimo_error,
        usuario,
    })
}

#[tauri::command]
async fn sincronizar(estado: tauri::State<'_, EstadoApp>) -> Result<serde_json::Value, String> {
    let base = base_url(&estado)?;
    let usuario_id = sesion_actual(&estado)?.usuario_id;
    let mut conexion = abrir(&estado)?;
    let dispositivo = db::leer_meta(&conexion, &format!("dispositivo:{usuario_id}"))
        .or_else(|| db::leer_meta(&conexion, "dispositivo_actual"))
        .ok_or_else(|| "El dispositivo no está registrado".to_string())?;

    let token = token_actual(&estado, &base).await?;
    let transporte = api::ClienteHttp::nuevo(&base, token.clone());
    let resumen = match sync::sincronizar(&mut conexion, &transporte, &dispositivo).await {
        Ok(resumen) => resumen,
        Err(error) if error.contains("401") => {
            let token_nuevo = renovar_sesion(&estado, &base, Some(&token)).await?;
            let transporte = api::ClienteHttp::nuevo(&base, token_nuevo);
            sync::sincronizar(&mut conexion, &transporte, &dispositivo).await?
        }
        Err(error) => return Err(error),
    };
    serde_json::to_value(resumen).map_err(|error| error.to_string())
}

#[tauri::command]
fn listar_expedientes(
    filtro: String,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Vec<Expediente>, String> {
    let conexion = abrir(&estado)?;
    let mut sentencia = conexion
        .prepare(
            "SELECT id, numero, descripcion, estado, custodio_id, version
             FROM expedientes
             WHERE numero LIKE ?1 OR descripcion LIKE ?1
             ORDER BY numero
             LIMIT 300",
        )
        .map_err(|error| error.to_string())?;

    let filas = sentencia
        .query_map(params![format!("%{}%", filtro)], |fila| {
            Ok(Expediente {
                id: fila.get(0)?,
                numero: fila.get(1)?,
                descripcion: fila.get(2)?,
                estado: fila.get(3)?,
                custodio_id: fila.get(4)?,
                version: fila.get(5)?,
            })
        })
        .map_err(|error| error.to_string())?;

    filas
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())
}

/// Crea un pedido local y lo deja en el outbox.
///
/// La UI debe mostrarlo como `PENDIENTE_DE_SINCRONIZAR`; no es un pedido oficial
/// hasta que el servidor lo acepta.
#[tauri::command]
fn crear_pedido_local(
    expedientes: Vec<String>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    if expedientes.is_empty() {
        return Err("Seleccione al menos un expediente".to_string());
    }
    let usuario_id = sesion_actual(&estado)?.usuario_id;
    let mut conexion = abrir(&estado)?;
    let tx = conexion.transaction().map_err(|error| error.to_string())?;

    let pedido_id = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO pedidos (id, solicitante_id, estado, version)
         VALUES (?1, ?2, 'PENDIENTE_DE_SINCRONIZAR', 0)",
        params![pedido_id, usuario_id],
    )
    .map_err(|error| error.to_string())?;

    for expediente in &expedientes {
        tx.execute(
            "INSERT INTO pedido_items (id, pedido_id, expediente_id, estado)
             VALUES (?1, ?2, ?3, 'PENDIENTE_DE_SINCRONIZAR')",
            params![Uuid::new_v4().to_string(), pedido_id, expediente],
        )
        .map_err(|error| error.to_string())?;
    }

    sync::encolar(&tx, "CREAR_PEDIDO", &json!({ "expedientes": expedientes }))?;
    tx.commit().map_err(|error| error.to_string())?;

    Ok(pedido_id)
}

#[tauri::command]
fn listar_conflictos(estado: tauri::State<'_, EstadoApp>) -> Result<Vec<serde_json::Value>, String> {
    let conexion = abrir(&estado)?;
    let mut sentencia = conexion
        .prepare(
            "SELECT id, clave, tipo, motivo, payload, creado_en
             FROM sync_conflicts WHERE resuelto_en IS NULL ORDER BY creado_en DESC",
        )
        .map_err(|error| error.to_string())?;

    let filas = sentencia
        .query_map([], |fila| {
            Ok(json!({
                "id": fila.get::<_, String>(0)?,
                "clave": fila.get::<_, Option<String>>(1)?,
                "tipo": fila.get::<_, Option<String>>(2)?,
                "motivo": fila.get::<_, String>(3)?,
                "payload": fila.get::<_, Option<String>>(4)?,
                "creado_en": fila.get::<_, String>(5)?,
            }))
        })
        .map_err(|error| error.to_string())?;

    filas
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())
}

async fn token_actual(estado: &EstadoApp, base: &str) -> Result<String, String> {
    let sesion = sesion_actual(estado)?;
    if sesion.access_expira_en > Utc::now() + chrono::Duration::minutes(5) {
        return Ok(sesion.access_token);
    }
    renovar_sesion(estado, base, None).await
}

/// Renueva el refresh token de forma serializada. Varias peticiones que reciben
/// 401 al mismo tiempo comparten una sola rotación.
async fn renovar_sesion(
    estado: &EstadoApp,
    base: &str,
    token_fallido: Option<&str>,
) -> Result<String, String> {
    let _guardia = estado.refresco.lock().await;
    let sesion = sesion_actual(estado)?;

    if let Some(fallido) = token_fallido {
        if sesion.access_token != fallido && sesion.access_expira_en > Utc::now() {
            return Ok(sesion.access_token);
        }
    }

    if sesion.refresh_expira_en <= Utc::now() {
        limpiar_sesion(estado)?;
        return Err("SESION_EXPIRADA: la sesión expiró".to_string());
    }

    let respuesta = reqwest::Client::new()
        .post(format!("{}/api/v1/auth/refresh", base.trim_end_matches('/')))
        .json(&json!({ "refresh_token": sesion.refresh_token }))
        .send()
        .await
        .map_err(api::describir)?;

    let estado_http = respuesta.status();
    if !estado_http.is_success() {
        limpiar_sesion(estado)?;
        return Err(format!(
            "SESION_EXPIRADA: no fue posible renovar la sesión (HTTP {estado_http})"
        ));
    }

    let cuerpo: Value = respuesta.json().await.map_err(|error| error.to_string())?;
    let access_token = cuerpo
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| "La renovación no incluye access_token".to_string())?
        .to_string();
    let refresh_token = cuerpo
        .get("refresh_token")
        .and_then(Value::as_str)
        .ok_or_else(|| "La renovación no incluye refresh_token".to_string())?
        .to_string();
    let access_expira_en = fecha_campo(&cuerpo, "access_expira_en")
        .unwrap_or_else(|_| Utc::now() + chrono::Duration::minutes(18 * 60 - 5));
    let refresh_expira_en = fecha_campo(&cuerpo, "refresh_expira_en")
        .unwrap_or_else(|_| Utc::now() + chrono::Duration::hours(23));
    let correo = cuerpo
        .pointer("/usuario/correo")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| sesion.correo.clone());

    guardar_sesion(
        estado,
        Sesion {
            access_token: access_token.clone(),
            access_expira_en,
            refresh_token,
            refresh_expira_en,
            usuario_id: sesion.usuario_id,
            nombre: sesion.nombre,
            correo,
            permisos: sesion.permisos,
            roles: sesion.roles,
        },
    )?;
    Ok(access_token)
}

async fn enviar_api(
    base: &str,
    metodo: &str,
    ruta: &str,
    cuerpo: Option<Value>,
    token: &str,
) -> Result<(reqwest::StatusCode, String), String> {
    let cliente = reqwest::Client::new();
    let url = format!("{}{}", base.trim_end_matches('/'), ruta);
    let constructor = match metodo.to_ascii_uppercase().as_str() {
        "GET" => cliente.get(&url),
        "POST" => cliente.post(&url),
        "PUT" => cliente.put(&url),
        "DELETE" => cliente.delete(&url),
        otro => return Err(format!("Método no permitido: {otro}")),
    };

    let mut solicitud = constructor.bearer_auth(token);
    if let Some(cuerpo) = cuerpo {
        solicitud = solicitud.json(&cuerpo);
    }

    let respuesta = solicitud.send().await.map_err(api::describir)?;
    let estado_http = respuesta.status();
    let texto = respuesta.text().await.map_err(|error| error.to_string())?;
    Ok((estado_http, texto))
}

async fn peticion_api(
    metodo: &str,
    ruta: &str,
    cuerpo: Option<Value>,
    estado: &EstadoApp,
) -> Result<Value, String> {
    if !ruta.starts_with("/api/v1/") || ruta.contains("..") {
        return Err("Ruta no permitida".to_string());
    }

    let base = base_url(estado)?;
    let token = token_actual(estado, &base).await?;
    let (mut estado_http, mut texto) =
        enviar_api(&base, metodo, ruta, cuerpo.clone(), &token).await?;

    if estado_http == reqwest::StatusCode::UNAUTHORIZED {
        let token_nuevo = renovar_sesion(estado, &base, Some(&token)).await?;
        (estado_http, texto) = enviar_api(&base, metodo, ruta, cuerpo, &token_nuevo).await?;
    }

    if !estado_http.is_success() {
        let mensaje = serde_json::from_str::<Value>(&texto)
            .ok()
            .and_then(|valor| {
                valor
                    .pointer("/error/message")
                    .and_then(|m| m.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("HTTP {estado_http}"));
        if estado_http == reqwest::StatusCode::UNAUTHORIZED {
            limpiar_sesion(estado)?;
            return Err(format!("SESION_EXPIRADA: {mensaje}"));
        }
        return Err(mensaje);
    }

    serde_json::from_str(&texto).map_err(|error| error.to_string())
}

/// Proxy autenticado hacia la API. La interfaz nunca maneja el token directamente.
#[tauri::command]
async fn peticion(
    metodo: String,
    ruta: String,
    cuerpo: Option<serde_json::Value>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<serde_json::Value, String> {
    peticion_api(&metodo, &ruta, cuerpo, estado.inner()).await
}

#[tauri::command]
async fn darfe_leer_deposito_binario(
    request: tauri::ipc::Request<'_>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (_meta, bytes) = desempaquetar_binario(&request)?;
    if bytes.is_empty() {
        return Err("El archivo está vacío".to_string());
    }
    peticion_api(
        "POST",
        "/api/v1/darfes/deposito/leer",
        Some(json!({ "contenido_base64": BASE64.encode(&bytes) })),
        estado.inner(),
    )
    .await
}

#[tauri::command]
async fn darfe_subir_documento_binario(
    request: tauri::ipc::Request<'_>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (meta, bytes) = desempaquetar_binario(&request)?;
    let darfe_id = meta
        .get("darfe_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .ok_or_else(|| "DARFE inválido".to_string())?;
    if darfe_id.contains('/') || darfe_id.contains("..") {
        return Err("Identificador de DARFE inválido".to_string());
    }
    let campo = meta
        .get("campo")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .ok_or_else(|| "Campo de documento inválido".to_string())?;
    let nombre = meta
        .get("nombre")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .unwrap_or("documento");
    let mime = meta
        .get("mime")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .unwrap_or("application/octet-stream");
    if bytes.is_empty() {
        return Err("El archivo está vacío".to_string());
    }
    peticion_api(
        "POST",
        &format!("/api/v1/darfes/{darfe_id}/documentos"),
        Some(json!({
            "campo": campo,
            "nombre": nombre,
            "mime": mime,
            "contenido_base64": BASE64.encode(&bytes),
        })),
        estado.inner(),
    )
    .await
}

struct DocumentoBinarioMeta {
    id: Option<String>,
    titulo: String,
    descripcion: String,
    archivo: Option<(String, String)>,
}

fn leer_meta_documento(meta: &Value, bytes: &[u8]) -> Result<DocumentoBinarioMeta, String> {
    let id = meta
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string);
    let titulo = meta
        .get("titulo")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if titulo.is_empty() || titulo.chars().count() > 200 {
        return Err("El título es obligatorio y debe tener máximo 200 caracteres".to_string());
    }
    let descripcion = meta
        .get("descripcion")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if descripcion.chars().count() > 4000 {
        return Err("La descripción debe tener máximo 4000 caracteres".to_string());
    }
    let archivo = if bytes.is_empty() {
        None
    } else {
        meta.get("archivo")
            .and_then(Value::as_object)
            .map(|archivo| {
                let nombre = archivo
                    .get("nombre")
                    .and_then(Value::as_str)
                    .map(limpiar_nombre_archivo_local)
                    .unwrap_or_else(|| "documento".to_string());
                let mime = archivo
                    .get("mime")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|valor| !valor.is_empty())
                    .unwrap_or("application/octet-stream")
                    .to_string();
                (nombre, mime)
            })
    };
    Ok(DocumentoBinarioMeta {
        id,
        titulo,
        descripcion,
        archivo,
    })
}

fn documento_local_input(meta: &DocumentoBinarioMeta, bytes: &[u8]) -> DocumentoLocalInput {
    let (archivo_nombre, archivo_mime) = match &meta.archivo {
        Some((nombre, mime)) => (Some(nombre.clone()), Some(mime.clone())),
        None => (None, None),
    };
    DocumentoLocalInput {
        titulo: meta.titulo.clone(),
        descripcion: meta.descripcion.clone(),
        archivo_nombre,
        archivo_mime,
        archivo_base64: if bytes.is_empty() {
            None
        } else {
            Some(BASE64.encode(bytes))
        },
    }
}

#[tauri::command]
async fn documento_guardar_binario(
    request: tauri::ipc::Request<'_>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (meta, bytes) = desempaquetar_binario(&request)?;
    let documento = leer_meta_documento(&meta, &bytes)?;
    let mut cuerpo = json!({
        "titulo": documento.titulo,
        "descripcion": documento.descripcion,
    });
    if let Some((nombre, mime)) = &documento.archivo {
        cuerpo["archivo"] = json!({
            "nombre": nombre,
            "mime": mime,
            "contenido_base64": BASE64.encode(&bytes),
        });
    }
    match documento.id {
        Some(id) => {
            let id = Uuid::parse_str(&id)
                .map_err(|_| "Identificador de documento inválido".to_string())?
                .to_string();
            peticion_api(
                "PUT",
                &format!("/api/v1/documentos/{id}"),
                Some(cuerpo),
                estado.inner(),
            )
            .await
        }
        None => peticion_api("POST", "/api/v1/documentos", Some(cuerpo), estado.inner()).await,
    }
}

#[tauri::command]
async fn crear_documento_local_binario(
    request: tauri::ipc::Request<'_>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (meta, bytes) = desempaquetar_binario(&request)?;
    let documento = leer_meta_documento(&meta, &bytes)?;
    let input = documento_local_input(&documento, &bytes);
    crear_documento_local(input, estado)
}

#[tauri::command]
async fn actualizar_documento_local_binario(
    request: tauri::ipc::Request<'_>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (meta, bytes) = desempaquetar_binario(&request)?;
    let documento = leer_meta_documento(&meta, &bytes)?;
    let id = documento
        .id
        .clone()
        .ok_or_else(|| "Identificador de documento inválido".to_string())?;
    let input = documento_local_input(&documento, &bytes);
    actualizar_documento_local(id, input, estado)
}

#[tauri::command]
async fn guardar_documento_pa(
    id: String,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    Uuid::parse_str(&id).map_err(|_| "Identificador P.A. inválido".to_string())?;
    let base = base_url(&estado)?;
    let token = token_actual(&estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .get(format!("{}/api/v1/pa/{id}/documento", base.trim_end_matches('/')))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;

    if !respuesta.status().is_success() {
        return Err(format!("No se pudo obtener el documento (HTTP {})", respuesta.status()));
    }

    let nombre = respuesta
        .headers()
        .get("content-disposition")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.split("filename=\"").nth(1))
        .and_then(|valor| valor.split('"').next())
        .unwrap_or("documento-pa.pdf")
        .replace('/', "_")
        .replace('\\', "_");
    let bytes = respuesta.bytes().await.map_err(|error| error.to_string())?;
    let nombre = if nombre.ends_with(".pdf") {
        nombre
    } else {
        format!("{nombre}.pdf")
    };
    Ok(guardar_bytes_descarga(&app, &nombre, &bytes)
        .await?
        .unwrap_or_default())
}

fn limpiar_nombre_descarga(nombre: &str) -> String {
    let limpio = nombre.replace('/', "_").replace('\\', "_");
    let limpio = limpio.trim().trim_matches('"').trim();
    if limpio.is_empty() {
        "documento".to_string()
    } else {
        limpio.to_string()
    }
}

#[cfg(target_os = "windows")]
fn dialogo_guardar_archivo(
    nombre: &str,
    directorio_inicial: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR,
        OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    const MAX_RUTA: usize = 32_768;
    let mut buffer: Vec<u16> = vec![0; MAX_RUTA];
    for (indice, caracter) in nombre.encode_utf16().take(MAX_RUTA - 1).enumerate() {
        buffer[indice] = caracter;
    }
    let titulo: Vec<u16> = "Guardar documento"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let filtro: Vec<u16> = "Todos los archivos\0*.*\0\0".encode_utf16().collect();
    let directorio = directorio_inicial.map(|ruta| {
        ruta.to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    });
    let mut dialogo: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialogo.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialogo.lpstrFilter = filtro.as_ptr();
    dialogo.nFilterIndex = 1;
    dialogo.lpstrFile = buffer.as_mut_ptr();
    dialogo.nMaxFile = buffer.len() as u32;
    dialogo.lpstrTitle = titulo.as_ptr();
    dialogo.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
    if let Some(ruta) = directorio.as_ref() {
        dialogo.lpstrInitialDir = ruta.as_ptr();
    }
    let aceptado = unsafe { GetSaveFileNameW(&mut dialogo) };
    if aceptado == 0 {
        let error = unsafe { CommDlgExtendedError() };
        if error == 0 {
            return Ok(None);
        }
        return Err(format!(
            "No se pudo abrir el diálogo para guardar el documento (código {error:#x})"
        ));
    }
    let longitud = buffer
        .iter()
        .position(|&caracter| caracter == 0)
        .unwrap_or(buffer.len());
    let ruta = String::from_utf16_lossy(&buffer[..longitud]);
    if ruta.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(ruta)))
}

pub(crate) async fn guardar_bytes_descarga(
    app: &tauri::AppHandle,
    nombre: &str,
    bytes: &[u8],
) -> Result<Option<String>, String> {
    let nombre = limpiar_nombre_descarga(nombre);
    #[cfg(target_os = "windows")]
    let seleccion = {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let directorio_inicial = app.path().download_dir().ok();
        std::thread::spawn(move || {
            let _ = tx.send(dialogo_guardar_archivo(&nombre, directorio_inicial));
        });
        rx.await
            .map_err(|_| "No se pudo abrir el diálogo para guardar el documento".to_string())??
    };
    #[cfg(not(target_os = "windows"))]
    let seleccion = {
        let directorio = app
            .path()
            .download_dir()
            .or_else(|_| app.path().app_data_dir())
            .map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&directorio).map_err(|error| error.to_string())?;
        Some(directorio.join(&nombre))
    };
    let Some(ruta) = seleccion else {
        return Ok(None);
    };
    if let Some(padre) = ruta.parent() {
        if !padre.as_os_str().is_empty() {
            std::fs::create_dir_all(padre).map_err(|error| error.to_string())?;
        }
    }
    std::fs::write(&ruta, bytes)
        .map_err(|error| format!("No se pudo guardar el documento: {error}"))?;
    Ok(Some(ruta.to_string_lossy().to_string()))
}

async fn guardar_descarga(
    respuesta: reqwest::Response,
    app: &tauri::AppHandle,
    nombre_predeterminado: &str,
) -> Result<String, String> {
    if !respuesta.status().is_success() {
        return Err(format!(
            "No se pudo obtener el archivo (HTTP {})",
            respuesta.status()
        ));
    }

    let nombre = respuesta
        .headers()
        .get("content-disposition")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.split("filename=\"").nth(1))
        .and_then(|valor| valor.split('"').next())
        .unwrap_or(nombre_predeterminado)
        .to_string();
    let bytes = respuesta.bytes().await.map_err(|error| error.to_string())?;
    Ok(guardar_bytes_descarga(app, &nombre, &bytes)
        .await?
        .unwrap_or_default())
}

#[derive(Deserialize)]
struct DocumentoLocalInput {
    titulo: String,
    #[serde(default)]
    descripcion: String,
    #[serde(default)]
    archivo_nombre: Option<String>,
    #[serde(default)]
    archivo_mime: Option<String>,
    #[serde(default)]
    archivo_base64: Option<String>,
}

const CAMPOS_DOCUMENTO_LOCAL: &str = "id, titulo, descripcion, archivo_nombre, archivo_mime, archivo_tamano, archivo_version, microsoft_task_id, microsoft_list_id, sync_estado, sync_error, sincronizado_en, creado_en, actualizado_en, local_pendiente, (archivo_contenido IS NOT NULL)";

fn documento_local_json(fila: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let id: String = fila.get(0)?;
    let titulo: String = fila.get(1)?;
    let descripcion: String = fila.get(2)?;
    let archivo_nombre: Option<String> = fila.get(3)?;
    let archivo_mime: Option<String> = fila.get(4)?;
    let archivo_tamano: Option<i64> = fila.get(5)?;
    let archivo_version: i64 = fila.get(6)?;
    let microsoft_task_id: Option<String> = fila.get(7)?;
    let microsoft_list_id: Option<String> = fila.get(8)?;
    let sync_estado: String = fila.get(9)?;
    let sync_error: Option<String> = fila.get(10)?;
    let sincronizado_en: Option<String> = fila.get(11)?;
    let creado_en: String = fila.get(12)?;
    let actualizado_en: String = fila.get(13)?;
    let local_pendiente: i64 = fila.get(14)?;
    let tiene_blob: i64 = fila.get(15)?;
    let tiene_archivo =
        tiene_blob != 0 || archivo_nombre.as_deref().is_some_and(|valor| !valor.is_empty());

    Ok(json!({
        "id": id,
        "titulo": titulo,
        "descripcion": descripcion,
        "archivo_nombre": archivo_nombre,
        "archivo_mime": archivo_mime,
        "archivo_tamano": archivo_tamano,
        "archivo_version": archivo_version,
        "tiene_archivo": tiene_archivo,
        "microsoft_task_id": microsoft_task_id,
        "microsoft_list_id": microsoft_list_id,
        "sync_estado": sync_estado,
        "sync_error": sync_error,
        "sincronizado_en": sincronizado_en,
        "creado_en": creado_en,
        "actualizado_en": actualizado_en,
        "local_pendiente": local_pendiente != 0,
    }))
}

fn validar_documento_local(input: &DocumentoLocalInput) -> Result<(String, String), String> {
    let titulo = input.titulo.trim().to_string();
    if titulo.is_empty() || titulo.chars().count() > 200 {
        return Err("El título es obligatorio y debe tener máximo 200 caracteres".to_string());
    }
    let descripcion = input.descripcion.trim().to_string();
    if descripcion.chars().count() > 4000 {
        return Err("La descripción debe tener máximo 4000 caracteres".to_string());
    }
    Ok((titulo, descripcion))
}

fn limpiar_nombre_archivo_local(nombre: &str) -> String {
    let base = nombre
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("documento")
        .chars()
        .filter(|c| !c.is_control() && *c != '"')
        .collect::<String>();
    let limpio: String = base.trim().chars().take(200).collect();
    if limpio.is_empty() {
        "documento".to_string()
    } else {
        limpio
    }
}

fn preparar_archivo_local(
    input: &DocumentoLocalInput,
) -> Result<Option<(String, String, Vec<u8>)>, String> {
    let Some(contenido_base64) = input
        .archivo_base64
        .as_deref()
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
    else {
        return Ok(None);
    };
    let bytes = BASE64
        .decode(contenido_base64)
        .map_err(|_| "El archivo no es base64 válido".to_string())?;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return Err("El archivo debe pesar entre 1 byte y 8 MiB".to_string());
    }
    let nombre = limpiar_nombre_archivo_local(
        input.archivo_nombre.as_deref().unwrap_or("documento"),
    );
    let mime = input
        .archivo_mime
        .as_deref()
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .unwrap_or("application/octet-stream")
        .to_string();
    Ok(Some((nombre, mime, bytes)))
}

fn obtener_documento_local(
    conexion: &rusqlite::Connection,
    id: &str,
) -> Result<Value, String> {
    conexion
        .query_row(
            &format!(
                "SELECT {CAMPOS_DOCUMENTO_LOCAL} FROM documentos WHERE id = ?1 AND eliminado_en IS NULL"
            ),
            params![id],
            documento_local_json,
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Documento local no encontrado".to_string())
}

#[tauri::command]
fn listar_documentos_locales(
    filtro: Option<String>,
    sincronizacion: Option<String>,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Vec<Value>, String> {
    let conexion = abrir(&estado)?;
    let patron = filtro
        .map(|valor| valor.trim().to_string())
        .filter(|valor| !valor.is_empty())
        .map(|valor| format!("%{valor}%"));
    let sincronizacion = sincronizacion
        .map(|valor| valor.trim().to_string())
        .filter(|valor| !valor.is_empty());
    let mut sentencia = conexion
        .prepare(&format!(
            "SELECT {CAMPOS_DOCUMENTO_LOCAL}
             FROM documentos
             WHERE eliminado_en IS NULL
               AND pendiente_eliminar = 0
               AND (?1 IS NULL OR titulo LIKE ?1 OR descripcion LIKE ?1)
               AND (?2 IS NULL OR sync_estado = ?2)
             ORDER BY actualizado_en DESC, creado_en DESC"
        ))
        .map_err(|error| error.to_string())?;
    let filas = sentencia
        .query_map(params![patron, sincronizacion], documento_local_json)
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(filas)
}

#[tauri::command]
fn crear_documento_local(
    input: DocumentoLocalInput,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (titulo, descripcion) = validar_documento_local(&input)?;
    let archivo = preparar_archivo_local(&input)?;
    let id = Uuid::new_v4().to_string();
    let mut conexion = abrir(&estado)?;
    let tx = conexion.transaction().map_err(|error| error.to_string())?;
    let version = if archivo.is_some() { 1 } else { 0 };
    let (nombre, mime, tamano, contenido) = match &archivo {
        Some((nombre, mime, bytes)) => (
            Some(nombre.clone()),
            Some(mime.clone()),
            Some(bytes.len() as i64),
            Some(bytes.clone()),
        ),
        None => (None, None, None, None),
    };
    tx.execute(
        "INSERT INTO documentos (
            id, titulo, descripcion, archivo_nombre, archivo_mime, archivo_tamano,
            archivo_contenido, archivo_version, sync_estado, creado_en, actualizado_en,
            local_pendiente, pendiente_eliminar
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'PENDIENTE',
            strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
            1, 0
         )",
        params![
            &id,
            &titulo,
            &descripcion,
            &nombre,
            &mime,
            &tamano,
            &contenido,
            version
        ],
    )
    .map_err(|error| error.to_string())?;
    let archivo_payload = archivo.as_ref().map(|(nombre, mime, bytes)| {
        json!({
            "nombre": nombre,
            "mime": mime,
            "contenido_base64": BASE64.encode(bytes),
        })
    });
    let payload = json!({
        "id": &id,
        "titulo": &titulo,
        "descripcion": &descripcion,
        "archivo": archivo_payload,
    });
    sync::encolar(&tx, "CREAR_DOCUMENTO", &payload)?;
    tx.commit().map_err(|error| error.to_string())?;
    obtener_documento_local(&conexion, &id)
}

#[tauri::command]
fn actualizar_documento_local(
    id: String,
    input: DocumentoLocalInput,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| "Identificador de documento inválido".to_string())?
        .to_string();
    let (titulo, descripcion) = validar_documento_local(&input)?;
    let archivo = preparar_archivo_local(&input)?;
    let mut conexion = abrir(&estado)?;
    let tx = conexion.transaction().map_err(|error| error.to_string())?;
    let actual: Option<(i64, Option<String>, Option<String>, Option<Vec<u8>>)> = tx
        .query_row(
            "SELECT archivo_version, archivo_nombre, archivo_mime, archivo_contenido
             FROM documentos
             WHERE id = ?1 AND eliminado_en IS NULL AND pendiente_eliminar = 0",
            params![&id],
            |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?, fila.get(3)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some((version_actual, nombre_actual, mime_actual, contenido_actual)) = actual else {
        return Err("Documento local no encontrado".to_string());
    };
    let pendiente_crear: Option<String> = tx
        .query_row(
            "SELECT id FROM outbox
             WHERE tipo = 'CREAR_DOCUMENTO'
               AND estado = 'PENDIENTE'
               AND json_extract(payload, '$.id') = ?1
             LIMIT 1",
            params![&id],
            |fila| fila.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;

    let archivo_payload = if let Some((nombre, mime, bytes)) = &archivo {
        let version = version_actual + 1;
        tx.execute(
            "UPDATE documentos
             SET titulo = ?2, descripcion = ?3, archivo_nombre = ?4, archivo_mime = ?5,
                 archivo_tamano = ?6, archivo_contenido = ?7, archivo_version = ?8,
                 sync_estado = 'PENDIENTE', sync_error = NULL,
                 actualizado_en = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
                 local_pendiente = 1
             WHERE id = ?1",
            params![
                &id,
                &titulo,
                &descripcion,
                nombre,
                mime,
                bytes.len() as i64,
                bytes,
                version
            ],
        )
        .map_err(|error| error.to_string())?;
        Some(json!({
            "nombre": nombre,
            "mime": mime,
            "contenido_base64": BASE64.encode(bytes),
        }))
    } else {
        tx.execute(
            "UPDATE documentos
             SET titulo = ?2, descripcion = ?3, sync_estado = 'PENDIENTE', sync_error = NULL,
                 actualizado_en = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
                 local_pendiente = 1
             WHERE id = ?1",
            params![&id, &titulo, &descripcion],
        )
        .map_err(|error| error.to_string())?;
        if pendiente_crear.is_some() {
            contenido_actual.as_ref().map(|bytes| {
                json!({
                    "nombre": nombre_actual.as_deref().unwrap_or("documento"),
                    "mime": mime_actual.as_deref().unwrap_or("application/octet-stream"),
                    "contenido_base64": BASE64.encode(bytes),
                })
            })
        } else {
            None
        }
    };

    let payload = json!({
        "id": &id,
        "titulo": &titulo,
        "descripcion": &descripcion,
        "archivo": archivo_payload,
    });
    if let Some(outbox_id) = pendiente_crear {
        tx.execute(
            "UPDATE outbox SET payload = ?2 WHERE id = ?1",
            params![outbox_id, payload.to_string()],
        )
        .map_err(|error| error.to_string())?;
    } else {
        sync::encolar(&tx, "ACTUALIZAR_DOCUMENTO", &payload)?;
    }
    tx.commit().map_err(|error| error.to_string())?;
    obtener_documento_local(&conexion, &id)
}

#[tauri::command]
fn eliminar_documento_local(
    id: String,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| "Identificador de documento inválido".to_string())?
        .to_string();
    let mut conexion = abrir(&estado)?;
    let tx = conexion.transaction().map_err(|error| error.to_string())?;
    let pendiente_crear: Option<String> = tx
        .query_row(
            "SELECT id FROM outbox
             WHERE tipo = 'CREAR_DOCUMENTO'
               AND estado = 'PENDIENTE'
               AND json_extract(payload, '$.id') = ?1
             LIMIT 1",
            params![&id],
            |fila| fila.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if let Some(outbox_id) = pendiente_crear {
        tx.execute("DELETE FROM outbox WHERE id = ?1", params![outbox_id])
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM documentos WHERE id = ?1", params![&id])
            .map_err(|error| error.to_string())?;
    } else {
        let existe: Option<String> = tx
            .query_row(
                "SELECT id FROM documentos WHERE id = ?1 AND eliminado_en IS NULL",
                params![&id],
                |fila| fila.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if existe.is_none() {
            return Err("Documento local no encontrado".to_string());
        }
        tx.execute(
            "UPDATE documentos
             SET eliminado_en = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
                 pendiente_eliminar = 1,
                 actualizado_en = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE id = ?1",
            params![&id],
        )
        .map_err(|error| error.to_string())?;
        sync::encolar(
            &tx,
            "ELIMINAR_DOCUMENTO",
            &json!({ "id": &id }),
        )?;
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(json!({ "id": id, "eliminado": true }))
}

#[tauri::command]
async fn guardar_archivo_documento(
    id: String,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    Uuid::parse_str(&id).map_err(|_| "Identificador de documento inválido".to_string())?;
    let conexion = abrir(&estado)?;
    let local: Option<(Option<String>, Option<Vec<u8>>)> = conexion
        .query_row(
            "SELECT archivo_nombre, archivo_contenido
             FROM documentos
             WHERE id = ?1 AND eliminado_en IS NULL",
            params![&id],
            |fila| Ok((fila.get(0)?, fila.get(1)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if let Some((nombre, Some(contenido))) = &local {
        if !contenido.is_empty() {
            let predeterminado = format!("documento-{id}");
            let nombre = nombre.as_deref().unwrap_or(&predeterminado);
            return Ok(guardar_bytes_descarga(&app, nombre, contenido)
                .await?
                .unwrap_or_default());
        }
    }

    let base = base_url(&estado)?;
    let token = token_actual(&estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .get(format!(
            "{}/api/v1/documentos/{id}/archivo",
            base.trim_end_matches('/')
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;
    if !respuesta.status().is_success() {
        return Err(format!(
            "No se pudo obtener el archivo (HTTP {})",
            respuesta.status()
        ));
    }
    let nombre = respuesta
        .headers()
        .get("content-disposition")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.split("filename=\"").nth(1))
        .and_then(|valor| valor.split('"').next())
        .unwrap_or(&format!("documento-{id}"))
        .to_string();
    let bytes = respuesta.bytes().await.map_err(|error| error.to_string())?;
    let _ = conexion.execute(
        "UPDATE documentos
         SET archivo_contenido = ?2, archivo_tamano = ?3
         WHERE id = ?1",
        params![&id, bytes.as_ref(), bytes.len() as i64],
    );
    Ok(guardar_bytes_descarga(&app, &nombre, bytes.as_ref())
        .await?
        .unwrap_or_default())
}

#[tauri::command]
async fn guardar_documento_darfe(
    id: String,
    campo: String,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    Uuid::parse_str(&id).map_err(|_| "Identificador DARFE inválido".to_string())?;
    let campo = campo.trim().to_uppercase();
    if ![
        "CURP",
        "RFC",
        "REGISTRO",
        "IDENTIFICACION",
        "ESTADO_CUENTA",
        "DEPOSITO",
        "ESCRITO_LIBRE",
    ]
    .contains(&campo.as_str())
    {
        return Err("Campo de documento no permitido".to_string());
    }
    let base = base_url(&estado)?;
    let token = token_actual(&estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .get(format!(
            "{}/api/v1/darfes/{id}/documentos/{campo}",
            base.trim_end_matches('/')
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;
    guardar_descarga(respuesta, &app, &format!("DARFE-{id}-{campo}.pdf")).await
}

async fn obtener_documento_darfe(
    id: &str,
    campo: &str,
    estado: &EstadoApp,
) -> Result<(String, String, Vec<u8>), String> {
    Uuid::parse_str(id).map_err(|_| "Identificador DARFE inválido".to_string())?;
    let campo = campo.trim().to_uppercase();
    if ![
        "CURP",
        "RFC",
        "REGISTRO",
        "IDENTIFICACION",
        "ESTADO_CUENTA",
        "DEPOSITO",
        "ESCRITO_LIBRE",
    ]
    .contains(&campo.as_str())
    {
        return Err("Campo de documento no permitido".to_string());
    }
    let base = base_url(estado)?;
    let token = token_actual(estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .get(format!(
            "{}/api/v1/darfes/{id}/documentos/{campo}",
            base.trim_end_matches('/')
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;

    if !respuesta.status().is_success() {
        return Err(format!(
            "No se pudo abrir el documento (HTTP {})",
            respuesta.status()
        ));
    }

    let nombre = respuesta
        .headers()
        .get("content-disposition")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.split("filename=\"").nth(1))
        .and_then(|valor| valor.split('"').next())
        .unwrap_or("documento")
        .replace('/', "_")
        .replace('\\', "_");
    let mime = respuesta
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|valor| valor.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let bytes = respuesta
        .bytes()
        .await
        .map_err(|error| error.to_string())?
        .to_vec();

    Ok((nombre, mime, bytes))
}

#[tauri::command]
async fn ver_documento_darfe(
    id: String,
    campo: String,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<DocumentoVista, String> {
    let (nombre, mime, bytes) = obtener_documento_darfe(&id, &campo, &estado).await?;
    Ok(DocumentoVista {
        nombre,
        mime,
        contenido_base64: BASE64.encode(&bytes),
    })
}

#[tauri::command]
async fn ver_documento_darfe_binario(
    id: String,
    campo: String,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<tauri::ipc::Response, String> {
    let (nombre, mime, bytes) = obtener_documento_darfe(&id, &campo, &estado).await?;
    Ok(respuesta_binaria(
        json!({ "nombre": nombre, "mime": mime }),
        &bytes,
    ))
}

#[tauri::command]
async fn guardar_exportacion_darfes(
    consulta: String,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    if (!consulta.is_empty() && !consulta.starts_with('?')) || consulta.contains("..") {
        return Err("Filtros de exportación no válidos".to_string());
    }
    let base = base_url(&estado)?;
    let token = token_actual(&estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .get(format!(
            "{}/api/v1/darfes/exportar{consulta}",
            base.trim_end_matches('/')
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;
    guardar_descarga(respuesta, &app, "DARFES.xlsx").await
}

#[tauri::command]
async fn guardar_formato_darfe(
    id: String,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    Uuid::parse_str(&id).map_err(|_| "Identificador DARFE inválido".to_string())?;
    let base = base_url(&estado)?;
    let token = token_actual(&estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .post(format!(
            "{}/api/v1/darfes/{id}/formato",
            base.trim_end_matches('/')
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;
    guardar_descarga(respuesta, &app, &format!("Recibo-{id}.docx")).await
}

#[tauri::command]
async fn guardar_respaldo_base(
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    let base = base_url(&estado)?;
    let token = token_actual(&estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .post(format!("{}/api/v1/admin/backup", base.trim_end_matches('/')))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;
    guardar_descarga(respuesta, &app, "respaldo.dump").await
}

const MAX_RESTAURACION_BYTES: usize = 512 * 1024 * 1024;
const TIMEOUT_RESTAURACION_SEGUNDOS: u64 = 30 * 60;

fn extraer_mensaje_error_restauracion(estado_http: reqwest::StatusCode, texto: &str) -> String {
    let mensaje = serde_json::from_str::<Value>(texto)
        .ok()
        .and_then(|valor| {
            valor
                .pointer("/error/message")
                .and_then(Value::as_str)
                .or_else(|| valor.get("message").and_then(Value::as_str))
                .map(str::trim)
                .filter(|valor| !valor.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            let limpio = texto.trim();
            if limpio.is_empty() {
                estado_http
                    .canonical_reason()
                    .unwrap_or("Error del servidor")
                    .to_string()
            } else {
                limpio.chars().take(300).collect()
            }
        });
    format!("HTTP {estado_http}: {mensaje}")
}

fn normalizar_nombre_respaldo(nombre: Option<String>) -> Option<String> {
    nombre
        .as_deref()
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(|valor| valor.chars().take(120).collect::<String>())
}

fn etiqueta_respaldo(nombre: Option<&str>) -> String {
    nombre.map(|valor| format!(" «{valor}»")).unwrap_or_default()
}

async fn restaurar_base_datos_bytes(
    bytes: Vec<u8>,
    nombre: Option<String>,
    estado: &EstadoApp,
) -> Result<serde_json::Value, String> {
    let etiqueta = etiqueta_respaldo(nombre.as_deref());
    if bytes.is_empty() {
        return Err("El archivo de respaldo está vacío".to_string());
    }
    if bytes.len() > MAX_RESTAURACION_BYTES {
        return Err(format!(
            "El archivo de respaldo{etiqueta} supera el máximo permitido de 512 MiB"
        ));
    }
    if !bytes.starts_with(b"PGDMP") {
        return Err(
            "El archivo no parece un respaldo .dump de PostgreSQL (falta la cabecera PGDMP)."
                .to_string(),
        );
    }

    let base = base_url(estado)?;
    let token = token_actual(estado, &base).await?;
    let cliente = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .timeout(std::time::Duration::from_secs(TIMEOUT_RESTAURACION_SEGUNDOS))
        .build()
        .map_err(|error| format!("No se pudo preparar la conexión con el servidor: {error}"))?;
    let url = format!("{}/api/v1/admin/restaurar", base.trim_end_matches('/'));

    let enviar = |token: String, cuerpo: Vec<u8>| {
        let cliente = cliente.clone();
        let url = url.clone();
        async move {
            cliente
                .post(&url)
                .bearer_auth(token)
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(cuerpo)
                .send()
                .await
                .map_err(api::describir)
        }
    };

    let mut respuesta = enviar(token.clone(), bytes.clone()).await?;
    if respuesta.status() == reqwest::StatusCode::UNAUTHORIZED {
        let token_nuevo = renovar_sesion(estado, &base, Some(&token)).await?;
        respuesta = enviar(token_nuevo, bytes).await?;
    }

    let estado_http = respuesta.status();
    let texto = respuesta.text().await.map_err(api::describir)?;
    if !estado_http.is_success() {
        let detalle = extraer_mensaje_error_restauracion(estado_http, &texto);
        if estado_http == reqwest::StatusCode::UNAUTHORIZED {
            limpiar_sesion(estado)?;
            return Err(format!("SESION_EXPIRADA: no se pudo autenticar la restauración ({detalle})"));
        }
        return Err(format!(
            "No se pudo restaurar la base de datos{etiqueta} ({detalle})"
        ));
    }

    if texto.trim().is_empty() {
        return Ok(json!({ "ok": true, "mensaje": "Base de datos restaurada correctamente" }));
    }
    let cuerpo: Value = serde_json::from_str(&texto).map_err(|error| {
        format!("El servidor respondió correctamente pero con un cuerpo no JSON: {error}")
    })?;
    Ok(cuerpo)
}

#[tauri::command]
async fn restaurar_base_datos(
    archivo_base64: String,
    nombre: Option<String>,
    _app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<serde_json::Value, String> {
    let nombre = normalizar_nombre_respaldo(nombre);
    let etiqueta = etiqueta_respaldo(nombre.as_deref());

    let codificado = archivo_base64
        .split_once(',')
        .map(|(_, datos)| datos)
        .unwrap_or(archivo_base64.as_str())
        .trim();
    if codificado.is_empty() {
        return Err("El archivo de respaldo está vacío o no se pudo leer".to_string());
    }
    let max_codificado = MAX_RESTAURACION_BYTES.saturating_div(3).saturating_mul(4).saturating_add(4);
    if codificado.len() > max_codificado {
        return Err(format!(
            "El archivo de respaldo{etiqueta} supera el máximo permitido de 512 MiB"
        ));
    }

    let bytes = BASE64
        .decode(codificado)
        .map_err(|_| format!("El archivo de respaldo{etiqueta} no tiene base64 válido"))?;
    drop(archivo_base64);
    restaurar_base_datos_bytes(bytes, nombre, &estado).await
}

#[tauri::command]
async fn restaurar_base_datos_binario(
    request: tauri::ipc::Request<'_>,
    _app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<serde_json::Value, String> {
    let (meta, bytes) = desempaquetar_binario(&request)?;
    let nombre = meta
        .get("nombre")
        .and_then(Value::as_str)
        .map(str::to_string);
    let nombre = normalizar_nombre_respaldo(nombre);
    restaurar_base_datos_bytes(bytes, nombre, &estado).await
}

#[tauri::command]
async fn guardar_exportacion_expedientes(
    consulta: String,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<String, String> {
    if (!consulta.is_empty() && !consulta.starts_with('?')) || consulta.contains("..") {
        return Err("Filtros de exportación no válidos".to_string());
    }
    let base = base_url(&estado)?;
    let token = token_actual(&estado, &base).await?;
    let respuesta = reqwest::Client::new()
        .get(format!(
            "{}/api/v1/expedientes/exportar{consulta}",
            base.trim_end_matches('/')
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(api::describir)?;
    guardar_descarga(respuesta, &app, "expedientes.xlsx").await
}

#[tauri::command]
fn servidor_actual(estado: tauri::State<'_, EstadoApp>) -> Result<String, String> {
    base_url(&estado)
}

/// Permite configurar el servidor en la instalación sin recompilar el paquete.
#[tauri::command]
fn configurar_servidor(url: String, estado: tauri::State<'_, EstadoApp>) -> Result<(), String> {
    let limpio = url.trim().trim_end_matches('/').to_string();
    if !(limpio.starts_with("https://") || limpio.starts_with("http://")) {
        return Err("La dirección debe iniciar con https:// o http://".to_string());
    }
    if limpio.len() < 12 {
        return Err("La dirección del servidor no es válida".to_string());
    }

    let conexion = abrir(&estado)?;
    db::escribir_meta(&conexion, "base_url", &limpio).map_err(|error| error.to_string())?;

    let mut guardia = estado.base_url.lock().map_err(|_| "configuración bloqueada".to_string())?;
    *guardia = limpio;
    Ok(())
}

#[cfg(test)]
mod pruebas_login {
    use super::*;

    #[test]
    fn omite_sincronizacion_sin_permiso_o_en_perfiles_solo_fuds() {
        let roles = |valores: &[&str]| {
            valores
                .iter()
                .map(|valor| valor.to_string())
                .collect::<Vec<String>>()
        };
        let permisos = |valores: &[&str]| {
            valores
                .iter()
                .map(|valor| valor.to_string())
                .collect::<Vec<String>>()
        };
        assert!(!requiere_sincronizacion_operativa(
            &roles(&["REGISTRO"]),
            &permisos(&["registros:leer", "fud:leer"])
        ));
        assert!(!requiere_sincronizacion_operativa(
            &roles(&["FUDS"]),
            &permisos(&["fud:leer", "sync:pull"])
        ));
        assert!(!requiere_sincronizacion_operativa(
            &roles(&["ADMINISTRATIVO"]),
            &permisos(&["darfes:leer", "sync:pull"])
        ));
        assert!(!requiere_sincronizacion_operativa(
            &roles(&["ROL_SIN_SYNC"]),
            &permisos(&["fud:leer"])
        ));
        assert!(requiere_sincronizacion_operativa(
            &roles(&["USUARIO"]),
            &permisos(&["pedidos:leer", "sync:pull"])
        ));
        assert!(requiere_sincronizacion_operativa(
            &roles(&["ADMINISTRADOR"]),
            &permisos(&[])
        ));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let directorio = app.path().app_data_dir()?;
            std::fs::create_dir_all(&directorio)?;
            let ruta_db = directorio.join("expedientes.sqlite");
            db::abrir(&ruta_db)?;

            let base_inicial = db::leer_meta(&db::abrir(&ruta_db)?, "base_url")
                .or_else(|| std::env::var("EXPEDIENTES_API_URL").ok())
                .unwrap_or_else(|| "https://129-121-117-177.sslip.io".to_string());

            app.manage(EstadoApp {
                ruta_db,
                base_url: Mutex::new(base_inicial),
                sesion: Mutex::new(None),
                refresco: tokio::sync::Mutex::new(()),
                fud_db: tokio::sync::RwLock::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            login,
            logout,
            estado_sync,
            sincronizar,
            listar_expedientes,
            crear_pedido_local,
            listar_conflictos,
            peticion,
            guardar_documento_pa,
            listar_documentos_locales,
            crear_documento_local,
            actualizar_documento_local,
            eliminar_documento_local,
            guardar_archivo_documento,
            guardar_documento_darfe,
            ver_documento_darfe,
            ver_documento_darfe_binario,
            guardar_exportacion_darfes,
            guardar_formato_darfe,
            guardar_respaldo_base,
            restaurar_base_datos,
            restaurar_base_datos_binario,
            guardar_exportacion_expedientes,
            servidor_actual,
            configurar_servidor,
            fud::fud_peticion,
            fud::fud_subir_documento,
            fud::fud_documento_archivo_binario,
            fud::fud_leer_curp_binario,
            darfe_leer_deposito_binario,
            darfe_subir_documento_binario,
            documento_guardar_binario,
            crear_documento_local_binario,
            actualizar_documento_local_binario
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar Tauri");
}
