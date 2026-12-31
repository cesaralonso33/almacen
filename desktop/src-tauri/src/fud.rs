//! Módulo FUD ejecutado completamente en el escritorio Tauri.
//!
//! La configuración de la conexión PostgreSQL se guarda en la base local
//! SQLCipher (`configuracion_fud`) y la conexión se abre de forma perezosa o al
//! guardar la configuración desde la interfaz. Este módulo no usa variables de
//! entorno ni infraestructura del servidor.

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use chrono::{Datelike, Local, NaiveDate, Utc};
use hmac::{Hmac, Mac};
use rusqlite::{params, Connection, OptionalExtension};
use rust_xlsxwriter::{Format, Workbook};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

use crate::{abrir, sesion_actual, EstadoApp, Sesion};

// ---------------------------------------------------------------------------
// Errores
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct FudError {
    mensaje: String,
    sin_conexion: bool,
    es_no_encontrado: bool,
    detalle_s3: Option<String>,
}

impl FudError {
    fn nuevo(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
            sin_conexion: false,
            es_no_encontrado: false,
            detalle_s3: None,
        }
    }

    fn sin_conexion(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
            sin_conexion: true,
            es_no_encontrado: false,
            detalle_s3: None,
        }
    }

    fn solicitud_invalida(mensaje: impl Into<String>) -> Self {
        Self::nuevo(mensaje)
    }

    fn no_autenticado(mensaje: impl Into<String>) -> Self {
        Self::nuevo(mensaje)
    }

    fn prohibido(mensaje: impl Into<String>) -> Self {
        Self::nuevo(mensaje)
    }

    fn no_encontrado(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
            sin_conexion: false,
            es_no_encontrado: true,
            detalle_s3: None,
        }
    }

    fn no_encontrado_s3(mensaje: impl Into<String>, detalle_s3: Option<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
            sin_conexion: false,
            es_no_encontrado: true,
            detalle_s3,
        }
    }

    fn conflicto(mensaje: impl Into<String>) -> Self {
        Self::nuevo(mensaje)
    }

    fn inprocesable(mensaje: impl Into<String>) -> Self {
        Self::nuevo(mensaje)
    }

    fn interno(mensaje: impl Into<String>) -> Self {
        Self::nuevo(mensaje)
    }
}

fn es_error_conexion_sqlx(error: &sqlx::Error) -> bool {
    matches!(
        error,
        sqlx::Error::Io(_)
            | sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::Tls(_)
            | sqlx::Error::Protocol(_)
            | sqlx::Error::WorkerCrashed
    )
}

impl From<sqlx::Error> for FudError {
    fn from(error: sqlx::Error) -> Self {
        if es_error_conexion_sqlx(&error) {
            eprintln!("[FUD] sin conexión con la base de datos: {error}");
            return FudError::sin_conexion(format!("No se pudo conectar a la base FUD: {error}"));
        }
        eprintln!("[FUD] error de base de datos: {error}");
        FudError::interno("Error de base de datos")
    }
}

fn error_datos(error: sqlx::Error) -> FudError {
    match &error {
        sqlx::Error::Database(db) if db.code().is_some() => {
            eprintln!("[FUD] datos rechazados por la base FUD: {error}");
            let detalle = db.message().trim();
            if detalle.is_empty() {
                FudError::inprocesable(
                    "Los datos no coinciden con el formato esperado de la tabla FUD",
                )
            } else {
                FudError::inprocesable(format!(
                    "Los datos no coinciden con el formato esperado de la tabla FUD: {detalle}"
                ))
            }
        }
        _ => FudError::from(error),
    }
}

fn error_excel(error: rust_xlsxwriter::XlsxError) -> FudError {
    FudError::interno(format!("No se pudo generar el Excel: {error}"))
}

// ---------------------------------------------------------------------------
// Utilidades
// ---------------------------------------------------------------------------

async fn pool_fud(estado: &EstadoApp) -> Result<PgPool, FudError> {
    if let Some(pool) = estado.fud_db.read().await.clone() {
        return Ok(pool);
    }
    let config = leer_configuracion_fud(estado)?;
    if !config.activo {
        return Err(FudError::nuevo(
            "La base de datos FUD no está configurada; capture la conexión en Configuración",
        ));
    }
    conectar_si_activo(estado, &config).await
}

async fn conectar_si_activo(estado: &EstadoApp, config: &ConfigFud) -> Result<PgPool, FudError> {
    if let Some(pool) = estado.fud_db.read().await.clone() {
        return Ok(pool);
    }
    let pool = conectar_configuracion_fud(config).await?;
    let mut guardia = estado.fud_db.write().await;
    if let Some(existente) = guardia.as_ref() {
        return Ok(existente.clone());
    }
    *guardia = Some(pool.clone());
    Ok(pool)
}

async fn reemplazar_pool(estado: &EstadoApp, pool: Option<PgPool>) {
    let anterior = {
        let mut guardia = estado.fud_db.write().await;
        std::mem::replace(&mut *guardia, pool)
    };
    if let Some(anterior) = anterior {
        anterior.close().await;
    }
}

fn ident(nombre: &str) -> String {
    format!("\"{}\"", nombre.replace('"', "\"\""))
}

fn parsear_json(texto: String) -> Value {
    serde_json::from_str(&texto).unwrap_or(Value::Null)
}

fn objeto(mut valor: Value) -> Result<Map<String, Value>, FudError> {
    match valor.as_object_mut() {
        Some(mapa) => Ok(std::mem::take(mapa)),
        None => Err(FudError::solicitud_invalida(
            "El cuerpo debe ser un objeto JSON",
        )),
    }
}

fn cuerpo_objeto(cuerpo: Option<Value>) -> Result<Map<String, Value>, FudError> {
    let valor = cuerpo.ok_or_else(|| {
        FudError::solicitud_invalida("El cuerpo debe ser un objeto JSON")
    })?;
    objeto(valor)
}

fn cuerpo_config(cuerpo: Option<Value>) -> Result<ConfigFudEntrada, FudError> {
    let valor = cuerpo.ok_or_else(|| {
        FudError::solicitud_invalida("Cuerpo JSON inválido: se esperaba un objeto")
    })?;
    serde_json::from_value(valor)
        .map_err(|error| FudError::solicitud_invalida(format!("Cuerpo JSON inválido: {error}")))
}

fn normalizar_entrada(mapa: &mut Map<String, Value>, json_campos: &[&str]) {
    for valor in mapa.values_mut() {
        if let Value::String(texto) = valor {
            if texto.trim().is_empty() {
                *valor = Value::Null;
            }
        }
    }
    for campo in json_campos {
        if let Some(Value::String(texto)) = mapa.get(*campo) {
            if let Ok(parsed) = serde_json::from_str::<Value>(texto) {
                if parsed.is_object() || parsed.is_array() {
                    mapa.insert((*campo).to_string(), parsed);
                }
            }
        }
    }
}

fn truncar_textos_fud(mapa: &mut Map<String, Value>) {
    for (campo, maximo) in FUD_LIMITES {
        if let Some(Value::String(texto)) = mapa.get_mut(*campo) {
            let longitud = texto.chars().count();
            if longitud > *maximo {
                let recortado: String = texto.chars().take(*maximo).collect();
                eprintln!(
                    "[FUD] el campo {campo} excede {maximo} caracteres ({longitud}); se truncó para guardar en la base FUD"
                );
                *texto = recortado;
            }
        }
    }
}

fn mensaje_buscar(buscar: Option<&str>) -> Option<&str> {
    buscar.map(str::trim).filter(|valor| !valor.is_empty())
}

fn auditar(
    estado: &EstadoApp,
    sesion: &Sesion,
    accion: &str,
    entidad: &str,
    id: i64,
    detalle: Value,
) {
    let conexion = match abrir(estado) {
        Ok(conexion) => conexion,
        Err(error) => {
            eprintln!("[FUD] no se pudo abrir la base local para auditoría: {error}");
            return;
        }
    };
    auditar_conn(&conexion, sesion, accion, entidad, id, detalle);
}

fn auditar_conn(
    conexion: &Connection,
    sesion: &Sesion,
    accion: &str,
    entidad: &str,
    id: i64,
    detalle: Value,
) {
    let resultado = conexion.execute(
        "INSERT INTO fud_auditoria (usuario_id, correo, accion, entidad, entidad_id, detalle)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            &sesion.usuario_id,
            &sesion.correo,
            accion,
            entidad,
            id.to_string(),
            detalle.to_string(),
        ],
    );
    if let Err(error) = resultado {
        eprintln!("[FUD] no se pudo registrar auditoría local: {error}");
    }
}

async fn bloquear(conn: &mut PgConnection, clave: i64) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(clave)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Obtiene el siguiente id usando la secuencia de la tabla si existe; si la
/// secuencia está retrasada respecto de los datos reales, la adelanta antes.
async fn siguiente_id(conn: &mut PgConnection, tabla: &str) -> Result<i64, sqlx::Error> {
    let secuencia: Option<String> = sqlx::query_scalar("SELECT pg_get_serial_sequence($1, 'id')")
        .bind(tabla)
        .fetch_one(&mut *conn)
        .await?;
    if let Some(secuencia) = secuencia.filter(|valor| !valor.is_empty()) {
        let fila = sqlx::query(&format!("SELECT last_value, is_called FROM {secuencia}"))
            .fetch_one(&mut *conn)
            .await?;
        let ultimo: i64 = fila.try_get(0)?;
        let usado: bool = fila.try_get(1)?;
        let maximo: i64 =
            sqlx::query_scalar(&format!("SELECT COALESCE(MAX(id), 0)::bigint FROM {tabla}"))
                .fetch_one(&mut *conn)
                .await?;
        if ultimo < maximo || (ultimo == maximo && !usado) {
            sqlx::query("SELECT setval($1::regclass, $2, true)")
                .bind(&secuencia)
                .bind(maximo)
                .execute(&mut *conn)
                .await?;
        }
        return sqlx::query_scalar("SELECT nextval($1::regclass)::bigint")
            .bind(&secuencia)
            .fetch_one(&mut *conn)
            .await;
    }
    sqlx::query_scalar(&format!("SELECT COALESCE(MAX(id), 0)::bigint + 1 FROM {tabla}"))
        .fetch_one(&mut *conn)
        .await
}

fn identidad_usuario_fud(sesion: &Sesion) -> Result<(String, String), FudError> {
    let correo = sesion.correo.trim().to_lowercase();
    if correo.is_empty() {
        return Err(FudError::inprocesable(
            "El usuario de la sesión no tiene correo para identificarlo en la base FUD",
        ));
    }
    let nombre = sesion.nombre.trim();
    let nombre = if nombre.is_empty() { &correo } else { nombre };
    Ok((nombre.to_string(), correo))
}

async fn usuario_fud_conn(
    conn: &mut PgConnection,
    sesion: &Sesion,
) -> Result<i64, FudError> {
    let (nombre, correo) = identidad_usuario_fud(sesion)?;
    if let Some(id) = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM users WHERE lower(email) = $1 ORDER BY id LIMIT 1",
    )
    .bind(&correo)
    .fetch_optional(&mut *conn)
    .await
    .map_err(error_datos)?
    {
        return Ok(id);
    }

    // Los usuarios de la app no siempre existen en la base FUD heredada. Se
    // crea un registro inactivo con contraseña aleatoria para satisfacer la FK
    // y conservar autoría sin habilitar el acceso a la aplicación FUD anterior.
    let password = format!("desktop-{}", Uuid::new_v4());
    let creado: Option<i64> = sqlx::query_scalar(
        "INSERT INTO users (name, email, password, adscripcion, status, created_at, updated_at) \
         VALUES ($1, $2, $3, 1, 'Desactivo', now(), now()) \
         ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(&nombre)
    .bind(&correo)
    .bind(password)
    .fetch_optional(&mut *conn)
    .await
    .map_err(error_datos)?;
    if let Some(id) = creado {
        return Ok(id);
    }
    sqlx::query_scalar::<_, i64>(
        "SELECT id FROM users WHERE lower(email) = $1 ORDER BY id LIMIT 1",
    )
    .bind(&correo)
    .fetch_optional(&mut *conn)
    .await
    .map_err(error_datos)?
    .ok_or_else(|| FudError::interno("No se pudo registrar el usuario en la base FUD"))
}

async fn usuario_fud(pool: &PgPool, sesion: &Sesion) -> Result<i64, FudError> {
    let mut conn = pool.acquire().await.map_err(error_datos)?;
    usuario_fud_conn(&mut conn, sesion).await
}

fn filtro_columnas<'a>(
    mapa: &Map<String, Value>,
    permitidas: &[&'static str],
) -> Vec<&'static str> {
    permitidas
        .iter()
        .copied()
        .filter(|columna| mapa.contains_key(*columna))
        .collect()
}

fn filtrar_mapa(mapa: &Map<String, Value>, columnas: &[&'static str]) -> Map<String, Value> {
    let mut salida = Map::new();
    for columna in columnas {
        if let Some(valor) = mapa.get(*columna) {
            salida.insert((*columna).to_string(), valor.clone());
        }
    }
    salida
}

async fn insertar_dinamico(
    conn: &mut PgConnection,
    tabla: &str,
    columnas: &[&'static str],
    datos: &Map<String, Value>,
) -> Result<Value, FudError> {
    let seleccion = filtrar_mapa(datos, columnas);
    if seleccion.is_empty() {
        return Err(FudError::inprocesable("No hay campos para guardar"));
    }
    let usadas = filtro_columnas(&seleccion, columnas);
    let lista = usadas
        .iter()
        .map(|columna| ident(columna))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "INSERT INTO {tabla} AS t ({lista}) \
         SELECT {lista} FROM jsonb_populate_record(NULL::{tabla}, $1::jsonb) \
         RETURNING to_jsonb(t)::text"
    );
    let texto: String = sqlx::query_scalar(&sql)
        .bind(Value::Object(seleccion).to_string())
        .fetch_one(&mut *conn)
        .await
        .map_err(error_datos)?;
    Ok(parsear_json(texto))
}

async fn actualizar_dinamico(
    conn: &mut PgConnection,
    tabla: &str,
    columnas: &[&'static str],
    id: i64,
    datos: &Map<String, Value>,
) -> Result<Option<Value>, FudError> {
    let seleccion = filtrar_mapa(datos, columnas);
    if seleccion.is_empty() {
        return Err(FudError::inprocesable("No hay campos para actualizar"));
    }
    let usadas = filtro_columnas(&seleccion, columnas);
    let asignaciones = usadas
        .iter()
        .map(|columna| format!("{} = r.{}", ident(columna), ident(columna)))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "UPDATE {tabla} AS t SET {asignaciones}, updated_at = now() \
         FROM jsonb_populate_record(NULL::{tabla}, $1::jsonb) r \
         WHERE t.id = $2 RETURNING to_jsonb(t)::text"
    );
    let texto: Option<String> = sqlx::query_scalar(&sql)
        .bind(Value::Object(seleccion).to_string())
        .bind(id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(error_datos)?;
    Ok(texto.map(parsear_json))
}

fn metadatos_lista(filtro: &FiltroLista) -> (i64, i64, i64) {
    let pagina = filtro.pagina.unwrap_or(1).clamp(1, 1_000_000);
    let tamano = filtro.tamano.unwrap_or(20).clamp(1, 100);
    (pagina, tamano, (pagina - 1) * tamano)
}

// ---------------------------------------------------------------------------
// Registros (tabla BD_ de la base FUD)
// ---------------------------------------------------------------------------

const REGISTRO_COLUMNAS: &[&str] = &[
    "id_db",
    "tt",
    "FolioFUD",
    "sexocol2",
    "Oficio_archivo",
    "nombrevictima",
    "numeroexpediente",
    "REGISTRO",
    "tipodevictima",
    "tipvictima",
    "oficio_reg",
    "delitovictima",
    "DREGISTRO",
    "carpetadb",
    "MinisterioPublico",
    "SEXOABODADO",
    "oficiomp",
    "unidadespecializada",
    "fechaoficiomp1",
    "formula",
    "formula1",
    "fechaoficiomp",
    "dependenciamp",
    "fechamemo",
    "memoatencion",
    "determinacionmp",
    "cargomp",
    "memodireccion",
    "nombredelfamiliar",
    "numerodedictamen",
    "info_gob",
    "SEMANAL",
    "MEDIDORES",
    "DEPENDENCIA",
    "id",
    "MP",
    "DH",
    "sem",
    "ARCHIVADO",
    "Memoentregado",
    "EDAD",
    "GRUPOS",
    "MUNICIPIO",
    "grupos_e",
    "periodistas",
    "reg",
    "periodistas_1",
    "Indigena",
    "Migrante",
    "discapa",
    "Express",
    "AnioExpediente",
    "CONTROLR",
    "CURPSOLI",
    "QRCURPSOLI",
    "FECHAREGISTRO",
    "ORDER",
    "HOJAS",
    "RENAVI",
    "CEDAVIM",
];

const REGISTRO_EDITABLES: &[&str] = &[
    "tt",
    "FolioFUD",
    "sexocol2",
    "Oficio_archivo",
    "nombrevictima",
    "numeroexpediente",
    "REGISTRO",
    "tipodevictima",
    "tipvictima",
    "oficio_reg",
    "delitovictima",
    "DREGISTRO",
    "carpetadb",
    "MinisterioPublico",
    "SEXOABODADO",
    "oficiomp",
    "unidadespecializada",
    "fechaoficiomp1",
    "formula",
    "formula1",
    "fechaoficiomp",
    "dependenciamp",
    "fechamemo",
    "memoatencion",
    "determinacionmp",
    "cargomp",
    "memodireccion",
    "nombredelfamiliar",
    "numerodedictamen",
    "info_gob",
    "SEMANAL",
    "MEDIDORES",
    "DEPENDENCIA",
    "id",
    "MP",
    "DH",
    "sem",
    "ARCHIVADO",
    "Memoentregado",
    "EDAD",
    "GRUPOS",
    "MUNICIPIO",
    "grupos_e",
    "periodistas",
    "reg",
    "periodistas_1",
    "Indigena",
    "Migrante",
    "discapa",
    "Express",
    "AnioExpediente",
    "CONTROLR",
    "CURPSOLI",
    "QRCURPSOLI",
    "FECHAREGISTRO",
    "ORDER",
    "HOJAS",
    "RENAVI",
    "CEDAVIM",
];

const REGISTRO_ENTEROS: &[&str] = &[
    "numeroexpediente",
    "REGISTRO",
    "tipodevictima",
    "id",
    "EDAD",
    "AnioExpediente",
    "CONTROLR",
    "HOJAS",
];

const REGISTRO_ADMIN: &[&str] = &["id", "AnioExpediente", "CONTROLR"];

const REGISTRO_REQUERIDOS: &[&str] = &[
    "fechamemo",
    "memoatencion",
    "ORDER",
    "tt",
    "EDAD",
    "sexocol2",
    "tipodevictima",
    "delitovictima",
    "MUNICIPIO",
    "SEXOABODADO",
];

const REGISTRO_GRUPOS_DEFECTO: &[&str] = &[
    "GRUPOS",
    "grupos_e",
    "periodistas_1",
    "periodistas",
    "Indigena",
    "Migrante",
    "discapa",
];

const REGISTRO_BUSQUEDA: &[&str] = &[
    "tt",
    "FolioFUD",
    "nombrevictima",
    "delitovictima",
    "nombredelfamiliar",
    "MUNICIPIO",
    "RENAVI",
    "CEDAVIM",
    "DREGISTRO",
    "DEPENDENCIA",
    "sem",
    "info_gob",
    "ARCHIVADO",
    "id_db",
    "id",
    "numeroexpediente",
    "REGISTRO",
    "CONTROLR",
    "EDAD",
    "CURPSOLI",
];

const REGISTRO_FILTRO_COLUMNAS: &[&str] = &[
    "id_db",
    "registro",
    "FolioFUD",
    "nombrevictima",
    "CONTROLR",
    "HOJAS",
    "RENAVI",
    "CEDAVIM",
    "tt",
    "sexocol2",
    "tipodevictima",
    "delitovictima",
    "nombredelfamiliar",
    "DREGISTRO",
    "info_gob",
    "DEPENDENCIA",
    "sem",
    "MUNICIPIO",
    "id",
    "numeroexpediente",
    "AnioExpediente",
    "DH",
    "EDAD",
];

fn tipo_victima_texto(valor: i64) -> Option<&'static str> {
    match valor {
        1 => Some("Víctima Directa"),
        2 => Some("Víctima Indirecta"),
        3 => Some("Víctima Potencial"),
        _ => None,
    }
}

fn tipo_victima_numero(texto: &str) -> Option<i64> {
    let texto = texto.trim().to_ascii_lowercase();
    match texto.as_str() {
        "1" => return Some(1),
        "2" => return Some(2),
        "3" => return Some(3),
        _ => {}
    }
    if texto.contains("indirecta") {
        Some(2)
    } else if texto.contains("potencial") {
        Some(3)
    } else if texto.contains("directa") {
        Some(1)
    } else {
        None
    }
}

fn normalizar_entero_registro(campo: &str, valor: &Value) -> Result<Value, FudError> {
    match valor {
        Value::Null => Ok(Value::Null),
        Value::Number(numero) => {
            if let Some(entero) = numero.as_i64() {
                return Ok(Value::from(entero));
            }
            match numero.as_f64() {
                Some(decimal)
                    if decimal.fract() == 0.0
                        && decimal >= i64::MIN as f64
                        && decimal <= i64::MAX as f64 =>
                {
                    Ok(Value::from(decimal as i64))
                }
                _ => Err(FudError::solicitud_invalida(format!(
                    "El campo {campo} debe ser un número entero"
                ))),
            }
        }
        Value::String(texto) => {
            let texto = texto.trim();
            if texto.is_empty() {
                return Ok(Value::Null);
            }
            texto.parse::<i64>().map(Value::from).map_err(|_| {
                FudError::solicitud_invalida(format!("El campo {campo} debe ser un número entero"))
            })
        }
        _ => Err(FudError::solicitud_invalida(format!(
            "El campo {campo} debe ser un número entero"
        ))),
    }
}

fn normalizar_texto_registro(campo: &str, valor: &Value) -> Result<Value, FudError> {
    match valor {
        Value::Null => Ok(Value::Null),
        Value::String(texto) => {
            let texto = texto.trim();
            if texto.is_empty() {
                Ok(Value::Null)
            } else {
                Ok(Value::String(texto.to_string()))
            }
        }
        Value::Number(numero) => Ok(Value::String(numero.to_string())),
        Value::Bool(valor) => Ok(Value::String(if *valor { "1" } else { "0" }.to_string())),
        Value::Array(_) | Value::Object(_) => Err(FudError::solicitud_invalida(format!(
            "El campo {campo} debe ser texto"
        ))),
    }
}

fn preparar_datos_registro(
    mapa: &mut Map<String, Value>,
    sesion: &Sesion,
    es_creacion: bool,
) -> Result<(), FudError> {
    let mut normalizado = Map::new();
    for columna in REGISTRO_EDITABLES {
        if let Some(valor) = mapa.get(*columna) {
            let valor = if REGISTRO_ENTEROS.contains(columna) {
                normalizar_entero_registro(columna, valor)?
            } else {
                normalizar_texto_registro(columna, valor)?
            };
            normalizado.insert((*columna).to_string(), valor);
        }
    }
    if !sesion.es_administrador() {
        for columna in REGISTRO_ADMIN {
            normalizado.remove(*columna);
        }
    }

    let tipo_desde_entero = match normalizado.get("tipodevictima") {
        Some(Value::Number(numero)) => numero.as_i64(),
        _ => None,
    };
    let tipo_desde_texto = normalizado
        .get("tipvictima")
        .and_then(Value::as_str)
        .and_then(tipo_victima_numero);
    let tipo = match (tipo_desde_entero, tipo_desde_texto) {
        (Some(valor), _) => Some(valor),
        (None, Some(valor)) => Some(valor),
        (None, None) => match normalizado.get("tipodevictima") {
            Some(Value::Null) | None => {
                if normalizado.contains_key("tipvictima") {
                    return Err(FudError::solicitud_invalida(
                        "El campo tipodevictima debe ser 1, 2 o 3",
                    ));
                }
                None
            }
            _ => {
                return Err(FudError::solicitud_invalida(
                    "El campo tipodevictima debe ser 1, 2 o 3",
                ))
            }
        },
    };
    if let Some(tipo) = tipo {
        let Some(texto) = tipo_victima_texto(tipo) else {
            return Err(FudError::solicitud_invalida(
                "El campo tipodevictima debe ser 1, 2 o 3",
            ));
        };
        normalizado.insert("tipodevictima".into(), json!(tipo));
        normalizado.insert("tipvictima".into(), json!(texto));
    }

    if let Some(edad) = normalizado.get("EDAD").and_then(Value::as_i64) {
        if !(0..=150).contains(&edad) {
            return Err(FudError::inprocesable(
                "La edad debe ser un número entero entre 0 y 150 años",
            ));
        }
    }

    if es_creacion {
        for columna in REGISTRO_GRUPOS_DEFECTO {
            if matches!(normalizado.get(*columna), None | Some(Value::Null)) {
                normalizado.insert((*columna).to_string(), json!("0"));
            }
        }
        if matches!(normalizado.get("HOJAS"), None | Some(Value::Null)) {
            normalizado.insert("HOJAS".into(), json!(0));
        }
    }

    for columna in REGISTRO_REQUERIDOS {
        let valor = normalizado.get(*columna);
        if es_creacion {
            if matches!(valor, None | Some(Value::Null)) {
                return Err(FudError::inprocesable(format!(
                    "El campo {columna} es obligatorio"
                )));
            }
        } else if matches!(valor, Some(Value::Null)) {
            return Err(FudError::inprocesable(format!(
                "El campo {columna} es obligatorio"
            )));
        }
    }

    if !es_creacion && normalizado.is_empty() {
        return Err(FudError::inprocesable("No hay campos para actualizar"));
    }

    *mapa = normalizado;
    Ok(())
}

async fn siguiente_id_bd(conn: &mut PgConnection) -> Result<i64, sqlx::Error> {
    let tabla = "\"BD_\"";
    let secuencia: Option<String> =
        sqlx::query_scalar("SELECT pg_get_serial_sequence($1, 'id_db')")
            .bind(tabla)
            .fetch_one(&mut *conn)
            .await?;
    if let Some(secuencia) = secuencia.filter(|valor| !valor.is_empty()) {
        let fila = sqlx::query(&format!("SELECT last_value, is_called FROM {secuencia}"))
            .fetch_one(&mut *conn)
            .await?;
        let ultimo: i64 = fila.try_get(0)?;
        let usado: bool = fila.try_get(1)?;
        let maximo: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(\"id_db\"), 0)::bigint FROM \"BD_\"",
        )
        .fetch_one(&mut *conn)
        .await?;
        if ultimo < maximo || (ultimo == maximo && !usado) {
            sqlx::query("SELECT setval($1::regclass, $2, true)")
                .bind(&secuencia)
                .bind(maximo)
                .execute(&mut *conn)
                .await?;
        }
        return sqlx::query_scalar("SELECT nextval($1::regclass)::bigint")
            .bind(&secuencia)
            .fetch_one(&mut *conn)
            .await;
    }
    sqlx::query_scalar("SELECT COALESCE(MAX(\"id_db\"), 0)::bigint + 1 FROM \"BD_\"")
        .fetch_one(&mut *conn)
        .await
}

async fn actualizar_registro_bd(
    conn: &mut PgConnection,
    id_db: i64,
    datos: &Map<String, Value>,
) -> Result<Option<Value>, FudError> {
    let seleccion = filtrar_mapa(datos, REGISTRO_EDITABLES);
    if seleccion.is_empty() {
        return Err(FudError::inprocesable("No hay campos para actualizar"));
    }
    let usadas = filtro_columnas(&seleccion, REGISTRO_EDITABLES);
    let asignaciones = usadas
        .iter()
        .map(|columna| format!("{} = r.{}", ident(columna), ident(columna)))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "UPDATE \"BD_\" AS t SET {asignaciones} \
         FROM jsonb_populate_record(NULL::\"BD_\", $1::jsonb) r \
         WHERE t.\"id_db\" = $2 RETURNING to_jsonb(t)::text"
    );
    let texto: Option<String> = sqlx::query_scalar(&sql)
        .bind(Value::Object(seleccion).to_string())
        .bind(id_db)
        .fetch_optional(&mut *conn)
        .await
        .map_err(error_datos)?;
    Ok(texto.map(parsear_json))
}

// ---------------------------------------------------------------------------
// FUDs
// ---------------------------------------------------------------------------

const FUD_JSON: &[&str] = &[
    "serMedico_dano",
    "fisico_dano",
    "psic_dano",
    "sexual_dano",
    "econo_dano",
    "patri_dano",
    "otro_dano",
    "agresor",
    "grupos",
    "familia",
    "redescontex",
    "contexto",
    "plan_indi",
];

const FUD_LIMITES: &[(&str, usize)] = &[
    ("folioFUD", 191),
    ("unico", 40),
    ("parentesco", 150),
    ("cargo", 150),
    ("dependencia", 191),
    ("nombre_solicitante", 50),
    ("apellido1_solicitante", 50),
    ("apellido2_solicitante", 50),
    ("correo_solicitante", 50),
    ("movil_solicitante", 100),
    ("fijo_solicitante", 50),
    ("CURP_solicitante", 50),
    ("otro_solicitante", 200),
    ("tipovictima", 50),
    ("nombre_victima", 200),
    ("apellido1_victima", 150),
    ("apellido2_victima", 150),
    ("correo_victima", 100),
    ("movil_victima", 10),
    ("fijo_victima", 10),
    ("curp_victima", 50),
    ("qr_victima", 255),
    ("estadocivil_victima", 50),
    ("sexo_victima", 50),
    ("edad_victima", 10),
    ("rfc_victima", 50),
    ("expedientedir_victima", 60),
    ("nomvictimadir_victima", 150),
    ("parentesco_victima", 60),
    ("especifique_victima", 80),
    ("pais_victima", 50),
    ("entidad_victima", 50),
    ("municipio_victima", 50),
    ("poblacion_victima", 50),
    ("calle_domi", 100),
    ("numInt_domi", 80),
    ("numExt_domi", 50),
    ("colonia_domi", 80),
    ("municipio_domi", 50),
    ("entidad_domi", 100),
    ("cp_domi", 5),
    ("tiempo_domi", 100),
    ("obs_domi", 600),
    ("dom_hechos", 100),
    ("calle_hechos", 50),
    ("numInt_hechos", 10),
    ("numExt_hechos", 10),
    ("colonia_hechos", 150),
    ("municipio_hechos", 50),
    ("entidad_hechos", 50),
    ("cp_hechos", 10),
    ("carpeta_insti", 200),
    ("investigacion_insti", 150),
    ("ministeriopublico_insti", 200),
    ("delito_insti", 150),
    ("adscripcion_insti", 150),
    ("competencia_insti", 150),
    ("estinvestigacion_insti", 150),
    ("oficio_insti", 150),
    ("estatus_insti", 150),
    ("tipo_proceso_pj", 150),
    ("delito_proceso_pj", 150),
    ("juez_pj", 150),
    ("adscripcion_proceso_pj", 200),
    ("competencia_pj", 200),
    ("entidad_competencia_pj", 150),
    ("proceso_pj", 150),
    ("estado_gestion_pj", 150),
    ("oficio_pj", 150),
    ("procedimiento_dh", 150),
    ("autoridad_responsable_dh", 150),
    ("adscripcion_dh", 200),
    ("solicitante_dh", 150),
    ("organismo_solicitante_dh", 150),
    ("competencia_dh", 150),
    ("expediente_dh", 150),
    ("tipo_resolucion_dh", 150),
    ("oficio_dh", 255),
    ("estado_gestion_dh", 255),
];

const FUD_CREATE: &[&str] = &[
    "id",
    "user_id",
    "expediente",
    "year",
    "folioFUD",
    "unico",
    "fecha",
    "status",
    "parentesco",
    "solicitante",
    "cargo",
    "dependencia",
    "nombre_solicitante",
    "apellido1_solicitante",
    "apellido2_solicitante",
    "correo_solicitante",
    "movil_solicitante",
    "fijo_solicitante",
    "CURP_solicitante",
    "otro_solicitante",
    "tipovictima",
    "nombre_victima",
    "apellido1_victima",
    "apellido2_victima",
    "correo_victima",
    "movil_victima",
    "fijo_victima",
    "curp_victima",
    "qr_victima",
    "estadocivil_victima",
    "sexo_victima",
    "nacimiento_victima",
    "edad_victima",
    "rfc_victima",
    "expedientedir_victima",
    "nomvictimadir_victima",
    "parentesco_victima",
    "especifique_victima",
    "pais_victima",
    "entidad_victima",
    "municipio_victima",
    "poblacion_victima",
    "calle_domi",
    "numInt_domi",
    "numExt_domi",
    "colonia_domi",
    "municipio_domi",
    "entidad_domi",
    "cp_domi",
    "tiempo_domi",
    "obs_domi",
    "dom_hechos",
    "fecha_hechos",
    "calle_hechos",
    "numInt_hechos",
    "numExt_hechos",
    "colonia_hechos",
    "municipio_hechos",
    "entidad_hechos",
    "cp_hechos",
    "relato_hechos",
    "serMedico_dano",
    "fisico_dano",
    "psic_dano",
    "sexual_dano",
    "econo_dano",
    "patri_dano",
    "otro_dano",
    "carpeta_insti",
    "investigacion_insti",
    "ministeriopublico_insti",
    "delito_insti",
    "adscripcion_insti",
    "competencia_insti",
    "fecha_insti",
    "estinvestigacion_insti",
    "oficio_insti",
    "estatus_insti",
    "tipo_proceso_pj",
    "delito_proceso_pj",
    "juez_pj",
    "adscripcion_proceso_pj",
    "competencia_pj",
    "entidad_competencia_pj",
    "proceso_pj",
    "estado_gestion_pj",
    "oficio_pj",
    "fecha_oficio_pj",
    "procedimiento_dh",
    "autoridad_responsable_dh",
    "adscripcion_dh",
    "solicitante_dh",
    "organismo_solicitante_dh",
    "competencia_dh",
    "fecha_competencia_dh",
    "expediente_dh",
    "tipo_resolucion_dh",
    "oficio_dh",
    "estado_gestion_dh",
    "agresor",
    "grupos",
    "familia",
    "redescontex",
    "contexto",
    "plan_indi",
    "flujo_state_id",
];

const FUD_UPDATE: &[&str] = &[
    "folioFUD",
    "fecha",
    "status",
    "parentesco",
    "solicitante",
    "cargo",
    "dependencia",
    "nombre_solicitante",
    "apellido1_solicitante",
    "apellido2_solicitante",
    "correo_solicitante",
    "movil_solicitante",
    "fijo_solicitante",
    "CURP_solicitante",
    "otro_solicitante",
    "tipovictima",
    "nombre_victima",
    "apellido1_victima",
    "apellido2_victima",
    "correo_victima",
    "movil_victima",
    "fijo_victima",
    "curp_victima",
    "qr_victima",
    "estadocivil_victima",
    "sexo_victima",
    "nacimiento_victima",
    "edad_victima",
    "rfc_victima",
    "expedientedir_victima",
    "nomvictimadir_victima",
    "parentesco_victima",
    "especifique_victima",
    "pais_victima",
    "entidad_victima",
    "municipio_victima",
    "poblacion_victima",
    "calle_domi",
    "numInt_domi",
    "numExt_domi",
    "colonia_domi",
    "municipio_domi",
    "entidad_domi",
    "cp_domi",
    "tiempo_domi",
    "obs_domi",
    "dom_hechos",
    "fecha_hechos",
    "calle_hechos",
    "numInt_hechos",
    "numExt_hechos",
    "colonia_hechos",
    "municipio_hechos",
    "entidad_hechos",
    "cp_hechos",
    "relato_hechos",
    "serMedico_dano",
    "fisico_dano",
    "psic_dano",
    "sexual_dano",
    "econo_dano",
    "patri_dano",
    "otro_dano",
    "carpeta_insti",
    "investigacion_insti",
    "ministeriopublico_insti",
    "delito_insti",
    "adscripcion_insti",
    "competencia_insti",
    "fecha_insti",
    "estinvestigacion_insti",
    "oficio_insti",
    "estatus_insti",
    "tipo_proceso_pj",
    "delito_proceso_pj",
    "juez_pj",
    "adscripcion_proceso_pj",
    "competencia_pj",
    "entidad_competencia_pj",
    "proceso_pj",
    "estado_gestion_pj",
    "oficio_pj",
    "fecha_oficio_pj",
    "procedimiento_dh",
    "autoridad_responsable_dh",
    "adscripcion_dh",
    "solicitante_dh",
    "organismo_solicitante_dh",
    "competencia_dh",
    "fecha_competencia_dh",
    "expediente_dh",
    "tipo_resolucion_dh",
    "oficio_dh",
    "estado_gestion_dh",
    "agresor",
    "grupos",
    "familia",
    "redescontex",
    "contexto",
    "plan_indi",
    "flujo_state_id",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum SexoAsesorFiltro {
    Verdadero,
    Falso,
    Nulo,
}

impl SexoAsesorFiltro {
    fn como_sql(self) -> &'static str {
        match self {
            Self::Verdadero => "true",
            Self::Falso => "false",
            Self::Nulo => "null",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct FiltroLista {
    buscar: Option<String>,
    status: Option<bool>,
    year: Option<i32>,
    pagina: Option<i64>,
    tamano: Option<i64>,
    fud_id: Option<i64>,
    sexo_victima: Option<String>,
    municipio_hechos: Option<String>,
    tipovictima: Option<String>,
    delito: Option<String>,
    asesor: Option<String>,
    fecha_desde: Option<NaiveDate>,
    fecha_hasta: Option<NaiveDate>,
    con_documentos: Option<bool>,
    con_asesor: Option<bool>,
    edad_min: Option<i32>,
    edad_max: Option<i32>,
    asunto: Option<String>,
    enviado: Option<bool>,
    con_designaciones: Option<bool>,
    sexo: Option<SexoAsesorFiltro>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct FiltroRegistros {
    buscar: Option<String>,
    con_registro: Option<bool>,
    year: Option<i32>,
    info_gob: Option<String>,
    controlr: Option<i32>,
    municipio: Option<String>,
    numeroexpediente_desde: Option<i64>,
    numeroexpediente_hasta: Option<i64>,
    anio_expediente: Option<i32>,
    tipodevictima: Option<i32>,
    sexo: Option<String>,
    columnas: std::collections::HashMap<String, String>,
    pagina: Option<i64>,
    tamano: Option<i64>,
}

fn metadatos_registros(filtro: &FiltroRegistros) -> (i64, i64, i64) {
    let pagina = filtro.pagina.unwrap_or(1).clamp(1, 1_000_000);
    let tamano = filtro.tamano.unwrap_or(20).clamp(1, 100);
    (pagina, tamano, (pagina - 1) * tamano)
}

const FUD_SELECT: &str = "SELECT (to_jsonb(f) || jsonb_build_object(\
    'usuario_nombre', u.name, \
    'asesor_actual', (SELECT a.nombre FROM designaciones d JOIN asesores a ON a.tempid = d.asesor_id \
        WHERE d.fud_id = f.id AND d.status = true ORDER BY d.id DESC LIMIT 1), \
    'total_documentos', (SELECT count(*) FROM documentos doc WHERE doc.fud_id = f.id), \
    'registro', (SELECT b.\"REGISTRO\" FROM \"BD_\" b WHERE b.\"id\" = f.id \
        ORDER BY b.\"id_db\" DESC LIMIT 1), \
    'registro_clave', (SELECT b.\"DREGISTRO\" FROM \"BD_\" b WHERE b.\"id\" = f.id \
        ORDER BY b.\"id_db\" DESC LIMIT 1)\
))::text FROM fuds f LEFT JOIN users u ON u.id = f.user_id";

async fn listar_fuds(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let pool = pool_fud(estado).await?;
    let (pagina, tamano, offset) = metadatos_lista(&filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let municipio_hechos = filtro
        .municipio_hechos
        .as_deref()
        .map(normalizar_busqueda);
    let delito = filtro.delito.as_deref().map(normalizar_busqueda);
    let asesor = filtro.asesor.as_deref().map(normalizar_busqueda);
    let fecha_desde = filtro
        .fecha_desde
        .map(|fecha| fecha.format("%Y-%m-%d").to_string());
    let fecha_hasta = filtro
        .fecha_hasta
        .map(|fecha| fecha.format("%Y-%m-%d").to_string());
    let where_sql = "WHERE ($1::text IS NULL \
        OR translate(lower(COALESCE(f.unico, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(f.\"folioFUD\", '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(f.nombre_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(f.apellido1_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(f.apellido2_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(btrim(regexp_replace(concat_ws(' ', COALESCE(f.nombre_victima, ''), \
                COALESCE(f.apellido1_victima, ''), COALESCE(f.apellido2_victima, '')), \
                '\\s+', ' ', 'g'))), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(f.curp_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(f.carpeta_insti, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%') \
        AND ($2::bool IS NULL OR f.status = $2) \
        AND ($3::int IS NULL OR f.year = $3) \
        AND ($4::text IS NULL \
            OR lower(COALESCE(f.sexo_victima::text, '')) = lower($4::text)) \
        AND ($5::text IS NULL \
            OR translate(lower(COALESCE(f.municipio_hechos, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $5 || '%') \
        AND ($6::text IS NULL \
            OR COALESCE(f.tipovictima::text, '') = $6::text) \
        AND ($7::text IS NULL \
            OR translate(lower(COALESCE(f.delito_insti, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $7 || '%' \
            OR translate(lower(COALESCE(f.delito_proceso_pj, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $7 || '%') \
        AND ($8::text IS NULL OR EXISTS (SELECT 1 FROM designaciones d \
            JOIN asesores a ON a.tempid = d.asesor_id \
            WHERE d.fud_id = f.id AND d.status = true \
            AND (translate(lower(COALESCE(a.nombre, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $8 || '%' \
                OR translate(lower(COALESCE(d.servidor_publico_asignado, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $8 || '%'))) \
        AND ($9::date IS NULL OR f.fecha::date >= $9::date) \
        AND ($10::date IS NULL OR f.fecha::date <= $10::date) \
        AND ($11::bool IS NULL \
            OR EXISTS (SELECT 1 FROM documentos doc WHERE doc.fud_id = f.id) = $11::bool) \
        AND ($12::bool IS NULL \
            OR EXISTS (SELECT 1 FROM designaciones d \
                WHERE d.fud_id = f.id AND d.status = true) = $12::bool) \
        AND ($13::int IS NULL \
            OR (CASE WHEN trim(COALESCE(f.edad_victima, '')) ~ '^[0-9]{1,3}$' \
                THEN trim(f.edad_victima)::int ELSE NULL END) >= $13::int) \
        AND ($14::int IS NULL \
            OR (CASE WHEN trim(COALESCE(f.edad_victima, '')) ~ '^[0-9]{1,3}$' \
                THEN trim(f.edad_victima)::int ELSE NULL END) <= $14::int)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*)::bigint FROM fuds f {where_sql}"))
        .bind(buscar.as_deref())
        .bind(filtro.status)
        .bind(filtro.year)
        .bind(filtro.sexo_victima.as_deref())
        .bind(municipio_hechos.as_deref())
        .bind(filtro.tipovictima.as_deref())
        .bind(delito.as_deref())
        .bind(asesor.as_deref())
        .bind(fecha_desde.as_deref())
        .bind(fecha_hasta.as_deref())
        .bind(filtro.con_documentos)
        .bind(filtro.con_asesor)
        .bind(filtro.edad_min)
        .bind(filtro.edad_max)
        .fetch_one(&pool)
        .await
        .map_err(error_datos)?;
    let sql = format!("{FUD_SELECT} {where_sql} ORDER BY f.id DESC LIMIT $15 OFFSET $16");
    let filas: Vec<String> = sqlx::query_scalar(&sql)
        .bind(buscar.as_deref())
        .bind(filtro.status)
        .bind(filtro.year)
        .bind(filtro.sexo_victima.as_deref())
        .bind(municipio_hechos.as_deref())
        .bind(filtro.tipovictima.as_deref())
        .bind(delito.as_deref())
        .bind(asesor.as_deref())
        .bind(fecha_desde.as_deref())
        .bind(fecha_hasta.as_deref())
        .bind(filtro.con_documentos)
        .bind(filtro.con_asesor)
        .bind(filtro.edad_min)
        .bind(filtro.edad_max)
        .bind(tamano)
        .bind(offset)
        .fetch_all(&pool)
        .await
        .map_err(error_datos)?;
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": filas.into_iter().map(parsear_json).collect::<Vec<_>>(),
    }))
}

async fn detalle_fud(estado: &EstadoApp, sesion: &Sesion, id: i64) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let pool = pool_fud(estado).await?;
    let sql = "SELECT (to_jsonb(f) || jsonb_build_object(\
        'usuario_nombre', u.name, \
        'asesor_actual', (SELECT a.nombre FROM designaciones d JOIN asesores a ON a.tempid = d.asesor_id \
            WHERE d.fud_id = f.id AND d.status = true ORDER BY d.id DESC LIMIT 1), \
        'total_documentos', (SELECT count(*) FROM documentos doc WHERE doc.fud_id = f.id), \
        'documentos', COALESCE((SELECT jsonb_agg(to_jsonb(doc) ORDER BY doc.id DESC) \
            FROM documentos doc WHERE doc.fud_id = f.id), '[]'::jsonb), \
        'designacion_activa', (SELECT to_jsonb(d) FROM designaciones d \
            WHERE d.fud_id = f.id AND d.status = true ORDER BY d.id DESC LIMIT 1), \
        'registro', (SELECT b.\"REGISTRO\" FROM \"BD_\" b WHERE b.\"id\" = f.id \
            ORDER BY b.\"id_db\" DESC LIMIT 1), \
        'registro_clave', (SELECT b.\"DREGISTRO\" FROM \"BD_\" b WHERE b.\"id\" = f.id \
            ORDER BY b.\"id_db\" DESC LIMIT 1)\
    ))::text FROM fuds f LEFT JOIN users u ON u.id = f.user_id WHERE f.id = $1";
    let fila: Option<String> = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(error_datos)?;
    let mut fila = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    if let Some(documentos) = fila.get_mut("documentos").and_then(Value::as_array_mut) {
        let conexion = abrir_local(estado).ok();
        for documento in documentos.iter_mut() {
            if let Some(doc_id) = documento.get("id").and_then(valor_a_i64) {
                enriquecer_documento_archivo(conexion.as_ref(), documento, doc_id, id);
            }
        }
    }
    Ok(fila)
}

async fn crear_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud:crear")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, FUD_JSON);
    truncar_textos_fud(&mut datos);
    let user_id = usuario_fud(&pool, sesion).await?;

    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_001).await.map_err(error_datos)?;

    let year: i32 = sqlx::query_scalar("SELECT EXTRACT(YEAR FROM CURRENT_DATE)::int")
        .fetch_one(&mut *tx)
        .await
        .map_err(error_datos)?;
    let id = siguiente_id(&mut tx, "fuds").await.map_err(error_datos)?;
    let expediente = match datos.get("expediente").and_then(Value::as_i64) {
        Some(valor) if valor > 0 => valor as i32,
        _ => sqlx::query_scalar(
            "SELECT COALESCE(MAX(expediente), 0)::int + 1 FROM fuds WHERE year = $1",
        )
        .bind(year)
        .fetch_one(&mut *tx)
        .await
        .map_err(error_datos)?,
    };
    let unico = datos
        .get("unico")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{expediente:08}/{year}"));
    let duplicado: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM fuds WHERE unico = $1)")
            .bind(&unico)
            .fetch_one(&mut *tx)
            .await
            .map_err(error_datos)?;
    if duplicado {
        return Err(FudError::conflicto(format!(
            "Ya existe un FUD con el número único {unico}"
        )));
    }

    datos.insert("id".into(), json!(id));
    datos.insert("user_id".into(), json!(user_id));
    datos.insert("expediente".into(), json!(expediente));
    datos.insert("year".into(), json!(year));
    datos.insert("unico".into(), json!(unico));
    datos.insert("status".into(), json!(true));
    if datos
        .get("flujo_state_id")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        datos.insert("flujo_state_id".into(), json!(0));
    }
    if datos.get("fecha").map(Value::is_null).unwrap_or(true) {
        let fecha: String = sqlx::query_scalar("SELECT CURRENT_DATE::text")
            .fetch_one(&mut *tx)
            .await
            .map_err(error_datos)?;
        datos.insert("fecha".into(), json!(fecha));
    }

    let fila = insertar_dinamico(&mut tx, "fuds", FUD_CREATE, &datos).await?;
    tx.commit().await.map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "CREAR",
        "fud",
        id,
        json!({ "unico": fila.get("unico") }),
    );
    Ok(fila)
}

fn siguiente_expediente_disponible(mut usados: Vec<i64>) -> i64 {
    if usados.is_empty() {
        return 1;
    }
    usados.sort_unstable();
    usados.dedup();
    let mut candidato = usados[0];
    for valor in usados {
        if valor == candidato {
            candidato += 1;
        } else if valor > candidato {
            break;
        }
    }
    candidato
}

async fn duplicar_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud:crear")?;
    let pool = pool_fud(estado).await?;
    let fila_original: Option<String> =
        sqlx::query_scalar("SELECT to_jsonb(f)::text FROM fuds f WHERE f.id = $1")
            .bind(id)
            .fetch_optional(&pool)
            .await
            .map_err(error_datos)?;
    let original = fila_original
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    let mapa = original
        .as_object()
        .ok_or_else(|| FudError::interno("El FUD original no tiene datos válidos"))?;
    let user_id = usuario_fud(&pool, sesion).await?;
    let ahora = Local::now();
    let year_actual = ahora.year();
    let original_year = objeto_a_i64(mapa, "year");
    let original_expediente = objeto_a_i64(mapa, "expediente");

    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_001).await.map_err(error_datos)?;
    let (nuevo_year, nuevo_expediente, nuevo_unico, nueva_fecha) =
        if original_year.map(|year| year >= year_actual as i64).unwrap_or(false)
            && original_expediente.is_some()
        {
            let year = original_year.unwrap_or(year_actual as i64) as i32;
            let expediente = original_expediente.unwrap_or_default() as i32;
            let activos: i64 = sqlx::query_scalar(
                "SELECT count(*)::bigint FROM fuds WHERE year = $1 AND expediente = $2 AND status = true",
            )
            .bind(year)
            .bind(expediente)
            .fetch_one(&mut *tx)
            .await
            .map_err(error_datos)?;
            let unico = format!("{expediente:08}/{year}/{activos}");
            let fecha = objeto_valor_texto(mapa, "fecha").unwrap_or_default();
            (year, expediente, unico, fecha)
        } else {
            let year = year_actual;
            let usados: Vec<i64> = sqlx::query_scalar(
                "SELECT expediente::bigint FROM fuds WHERE year = $1 AND status = true AND expediente IS NOT NULL ORDER BY expediente",
            )
            .bind(year)
            .fetch_all(&mut *tx)
            .await
            .map_err(error_datos)?;
            let expediente = siguiente_expediente_disponible(usados) as i32;
            let unico = format!("{expediente:08}/{year}");
            let fecha = ahora.format("%Y-%m-%d").to_string();
            (year, expediente, unico, fecha)
        };
    let duplicado: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM fuds WHERE unico = $1)")
            .bind(&nuevo_unico)
            .fetch_one(&mut *tx)
            .await
            .map_err(error_datos)?;
    if duplicado {
        return Err(FudError::conflicto(format!(
            "Ya existe un FUD con el número único {nuevo_unico}"
        )));
    }
    let nuevo_id = siguiente_id(&mut tx, "fuds").await.map_err(error_datos)?;
    let mut datos = mapa.clone();
    truncar_textos_fud(&mut datos);
    datos.insert("id".into(), json!(nuevo_id));
    datos.insert("user_id".into(), json!(user_id));
    datos.insert("expediente".into(), json!(nuevo_expediente));
    datos.insert("year".into(), json!(nuevo_year));
    datos.insert("unico".into(), json!(nuevo_unico));
    datos.insert(
        "fecha".into(),
        if nueva_fecha.trim().is_empty() {
            Value::Null
        } else {
            json!(nueva_fecha)
        },
    );
    if datos.get("status").map(Value::is_null).unwrap_or(true) {
        datos.insert("status".into(), json!(true));
    }
    if datos
        .get("flujo_state_id")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        datos.insert("flujo_state_id".into(), json!(0));
    }
    let fila = insertar_dinamico(&mut tx, "fuds", FUD_CREATE, &datos).await?;
    tx.commit().await.map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "DUPLICAR",
        "fud",
        nuevo_id,
        json!({"origen": id, "unico": fila.get("unico")}),
    );
    Ok(fila)
}

async fn actualizar_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud:editar")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, FUD_JSON);
    truncar_textos_fud(&mut datos);

    let mut tx = pool.begin().await.map_err(error_datos)?;
    if let Some(unico) = datos.get("unico").and_then(Value::as_str) {
        let existe: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM fuds WHERE unico = $1 AND id <> $2)",
        )
        .bind(unico)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(error_datos)?;
        if existe {
            return Err(FudError::conflicto(
                "El número único ya está asignado a otro FUD",
            ));
        }
    }
    let fila = actualizar_dinamico(&mut tx, "fuds", FUD_UPDATE, id, &datos)
        .await?
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    tx.commit().await.map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "ACTUALIZAR",
        "fud",
        id,
        json!({ "unico": fila.get("unico") }),
    );
    Ok(fila)
}

fn exigir_admin_eliminar_fud(sesion: &Sesion) -> Result<(), FudError> {
    if !sesion.es_administrador() {
        return Err(FudError::prohibido(
            "Solo el administrador puede eliminar FUDs",
        ));
    }
    Ok(())
}

async fn eliminar_fud(estado: &EstadoApp, sesion: &Sesion, id: i64) -> Result<Value, FudError> {
    exigir_admin_eliminar_fud(sesion)?;
    sesion.exigir("fud:eliminar")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "UPDATE fuds SET status = false, updated_at = now() WHERE id = $1 RETURNING to_jsonb(fuds)::text",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let fila = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    auditar(
        estado,
        sesion,
        "ELIMINAR",
        "fud",
        id,
        json!({ "unico": fila.get("unico") }),
    );
    Ok(fila)
}

// ---------------------------------------------------------------------------
// Documentos del FUD
// ---------------------------------------------------------------------------

const DOCUMENTO_CREATE: &[&str] = &[
    "id",
    "name",
    "file_path",
    "fud_id",
    "user_id",
    "nombre_doc",
    "comentario",
];

const ARCHIVO_TAMANO_MAXIMO: usize = 10 * 1024 * 1024;
const ARCHIVO_MIME_PERMITIDOS: &[&str] = &[
    "application/pdf",
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
];
const ARCHIVO_MIME_ERROR: &str = "Solo se permiten archivos PDF, PNG, JPEG, WEBP o GIF";

#[derive(Debug, Clone, PartialEq, Eq)]
struct ArchivoDocumento {
    nombre: String,
    mime: String,
    contenido: Vec<u8>,
}

struct MetaArchivoDocumento {
    nombre: String,
    mime: String,
    tamano: i64,
}

fn mime_archivo_permitido(mime: &str) -> bool {
    ARCHIVO_MIME_PERMITIDOS.contains(&mime)
}

fn normalizar_mime_archivo(valor: &str) -> String {
    valor
        .split(';')
        .next()
        .unwrap_or(valor)
        .trim()
        .to_ascii_lowercase()
}

fn extension_por_mime(mime: &str) -> &'static str {
    match mime {
        "application/pdf" => ".pdf",
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/webp" => ".webp",
        "image/gif" => ".gif",
        _ => "",
    }
}

fn inferir_mime_archivo_por_nombre(nombre: &str) -> Option<&'static str> {
    let base = nombre.rsplit(['/', '\\']).next().unwrap_or(nombre);
    let (_, extension) = base.rsplit_once('.')?;
    match extension.trim().to_ascii_lowercase().as_str() {
        "pdf" => Some("application/pdf"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

fn sanitizar_nombre_archivo(nombre: &str, mime: &str) -> String {
    let base = nombre.rsplit(['/', '\\']).next().unwrap_or("");
    let limpio: String = base
        .chars()
        .filter(|caracter| !caracter.is_control() && *caracter != '"' && *caracter != '\'')
        .collect();
    let limpio = limpio.trim().trim_matches('.').trim();
    let mut resultado = if limpio.is_empty() {
        format!("documento{}", extension_por_mime(mime))
    } else {
        limpio.to_string()
    };
    if resultado.chars().count() > 200 {
        resultado = resultado.chars().take(200).collect();
    }
    resultado
}

fn separar_data_url_base64(texto: &str) -> Option<Result<(&str, &str), ()>> {
    let prefijo = texto.get(..5)?;
    if !prefijo.eq_ignore_ascii_case("data:") {
        return None;
    }
    let resto = &texto[5..];
    let Some((cabecera, datos)) = resto.split_once(',') else {
        return Some(Err(()));
    };
    let Some((mime, codificacion)) = cabecera.split_once(';') else {
        return Some(Err(()));
    };
    if !codificacion.trim().eq_ignore_ascii_case("base64") {
        return Some(Err(()));
    }
    Some(Ok((mime, datos)))
}

fn decodificar_base64_archivo(texto: &str) -> Result<(Vec<u8>, Option<String>), FudError> {
    let texto = texto.trim();
    let (cuerpo, mime_data_url) = match separar_data_url_base64(texto) {
        Some(Ok((mime, datos))) => {
            let mime = mime.trim();
            (
                datos,
                if mime.is_empty() {
                    None
                } else {
                    Some(mime.to_string())
                },
            )
        }
        Some(Err(())) => {
            return Err(FudError::inprocesable(
                "El prefijo data URL del archivo no es válido",
            ))
        }
        None => (texto, None),
    };
    let limpio: String = cuerpo
        .chars()
        .filter(|caracter| !caracter.is_whitespace())
        .collect();
    let bytes = STANDARD.decode(limpio.as_bytes()).map_err(|_| {
        FudError::inprocesable("El archivo no contiene un base64 válido")
    })?;
    Ok((bytes, mime_data_url))
}

fn validar_archivo_documento(
    datos: &Map<String, Value>,
) -> Result<Option<ArchivoDocumento>, FudError> {
    let base64_texto = match datos.get("archivo_base64") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(texto)) if texto.trim().is_empty() => return Ok(None),
        Some(Value::String(texto)) => texto.clone(),
        Some(_) => {
            return Err(FudError::inprocesable(
                "El campo archivo_base64 debe ser texto",
            ))
        }
    };
    let (contenido, mime_data_url) = decodificar_base64_archivo(&base64_texto)?;
    if contenido.is_empty() {
        return Err(FudError::inprocesable("El archivo está vacío"));
    }
    if contenido.len() > ARCHIVO_TAMANO_MAXIMO {
        return Err(FudError::inprocesable(
            "El archivo excede el tamaño máximo permitido de 10 MiB",
        ));
    }

    let nombre_bruto = datos
        .get("archivo_nombre")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mime = match datos
        .get("archivo_mime")
        .and_then(Value::as_str)
        .map(normalizar_mime_archivo)
        .filter(|mime| !mime.is_empty())
    {
        Some(mime) => {
            if !mime_archivo_permitido(&mime) {
                return Err(FudError::inprocesable(ARCHIVO_MIME_ERROR));
            }
            mime
        }
        None => {
            if let Some(inferido) = inferir_mime_archivo_por_nombre(nombre_bruto) {
                inferido.to_string()
            } else if let Some(mime) = mime_data_url
                .map(|mime| normalizar_mime_archivo(&mime))
                .filter(|mime| mime_archivo_permitido(mime))
            {
                mime
            } else {
                return Err(FudError::inprocesable(ARCHIVO_MIME_ERROR));
            }
        }
    };

    let nombre = sanitizar_nombre_archivo(nombre_bruto, &mime);
    Ok(Some(ArchivoDocumento {
        nombre,
        mime,
        contenido,
    }))
}

fn quitar_campos_archivo(datos: &mut Map<String, Value>) {
    datos.remove("archivo_base64");
    datos.remove("archivo_mime");
    datos.remove("archivo_nombre");
}

fn generar_file_path_documento(nombre: &str) -> String {
    format!("local://fud-doc/{}/{}", Uuid::new_v4(), nombre)
}

const S3_PREFIJO_DOCUMENTOS: &str = "uploads/";

fn generar_file_path_s3(fud_id: i64, nombre: &str) -> String {
    format!(
        "{S3_PREFIJO_DOCUMENTOS}{fud_id}/{}-{}",
        Uuid::new_v4(),
        nombre
    )
}

fn es_file_path_local(file_path: &str) -> bool {
    file_path
        .trim()
        .to_ascii_lowercase()
        .starts_with("local://")
}

/// Devuelve la clave S3 de un `file_path` no local y no vacío.
fn clave_s3_de_file_path(file_path: &str) -> Option<String> {
    let ruta = file_path.trim();
    if ruta.is_empty() || es_file_path_local(ruta) {
        return None;
    }
    let clave = ruta.trim_start_matches('/');
    if clave.is_empty() {
        None
    } else {
        Some(clave.to_string())
    }
}

fn agregar_clave_candidata(candidatos: &mut Vec<String>, valor: &str) {
    let limpio = valor.trim_start_matches('/');
    if !limpio.is_empty() && !candidatos.iter().any(|existente| existente == limpio) {
        candidatos.push(limpio.to_string());
    }
}

/// Replica las variantes de clave que usa Filament (`DocumentoPath.php`) para
/// localizar documentos heredados en RustFS.
///
/// Los registros históricos guardan `uploads/archivo.pdf` aunque el bucket se
/// llame `uploads` y el objeto esté en la raíz, o viceversa. Se prueban en
/// orden la ruta tal cual, la ruta sin el prefijo del bucket y la variante sin
/// `uploads/` (o con `uploads/` cuando el registro no lo incluye).
fn claves_s3_candidatas(config: &ConfigFud, file_path: &str) -> Vec<String> {
    let ruta = file_path.trim();
    if ruta.is_empty()
        || es_file_path_local(ruta)
        || ruta.contains("..")
        || ruta.contains('\\')
    {
        return Vec::new();
    }
    let mut base = ruta.trim_start_matches('/');
    if base.is_empty() {
        return Vec::new();
    }
    let mut candidatos: Vec<String> = Vec::new();
    agregar_clave_candidata(&mut candidatos, base);
    let bucket = config.s3_bucket.trim();
    if !bucket.is_empty() {
        let prefijo = format!("{bucket}/");
        if let Some(sin_bucket) = base.strip_prefix(&prefijo) {
            base = sin_bucket;
            agregar_clave_candidata(&mut candidatos, base);
        }
    }
    if let Some(sin_uploads) = base.strip_prefix(S3_PREFIJO_DOCUMENTOS) {
        agregar_clave_candidata(&mut candidatos, sin_uploads);
    } else {
        let con_uploads = format!("{S3_PREFIJO_DOCUMENTOS}{base}");
        agregar_clave_candidata(&mut candidatos, &con_uploads);
    }
    candidatos
}

/// Fija `name` y `file_path` del documento.
///
/// Si la petición incluye un archivo válido, ambos campos se generan en el
/// servidor y se ignoran por completo los valores enviados por el cliente.
/// Con S3 activo la ruta es la clave del objeto en RustFS; sin S3 se conserva
/// la ruta local `local://fud-doc/...`. Sin archivo se conserva el contrato de
/// metadatos: `file_path` es obligatorio y `name` toma el valor enviado o, en
/// su defecto, el nombre base de la ruta.
fn aplicar_metadatos_documento(
    datos: &mut Map<String, Value>,
    archivo: Option<&ArchivoDocumento>,
    fud_id: i64,
    s3_activo: bool,
) -> Result<(), FudError> {
    let (file_path, name) = match archivo {
        Some(archivo) => {
            datos.remove("name");
            datos.remove("file_path");
            let file_path = if s3_activo {
                generar_file_path_s3(fud_id, &archivo.nombre)
            } else {
                generar_file_path_documento(&archivo.nombre)
            };
            (file_path, archivo.nombre.clone())
        }
        None => {
            let file_path = datos
                .get("file_path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|valor| !valor.is_empty())
                .map(str::to_string)
                .ok_or_else(|| {
                    FudError::inprocesable("El campo file_path es obligatorio")
                })?;
            let name = datos
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|valor| !valor.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    file_path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&file_path)
                        .to_string()
                });
            (file_path, name)
        }
    };
    datos.insert("file_path".into(), json!(file_path));
    datos.insert("name".into(), json!(name));
    Ok(())
}

fn guardar_archivo_documento_online(
    estado: &EstadoApp,
    documento_id: i64,
    fud_id: i64,
    archivo: &ArchivoDocumento,
) -> Result<(), FudError> {
    let conexion = abrir_local(estado).map_err(|error| {
        FudError::interno(format!(
            "No se pudo abrir la base local para guardar el archivo del documento: {}",
            error.mensaje
        ))
    })?;
    guardar_archivo_local(&conexion, documento_id, fud_id, archivo).map_err(|error| {
        FudError::interno(format!(
            "No se pudo guardar el archivo del documento en este equipo: {}",
            error.mensaje
        ))
    })
}

fn compensar_archivo_documento_local(estado: &EstadoApp, documento_id: i64, fud_id: i64) {
    let resultado = abrir_local(estado)
        .and_then(|conexion| eliminar_archivo_local(&conexion, documento_id, fud_id));
    if let Err(error) = resultado {
        eprintln!(
            "[FUD] no se pudo compensar el archivo local del documento {documento_id}: {}",
            error.mensaje
        );
    }
}

fn guardar_archivo_local(
    conexion: &Connection,
    documento_id: i64,
    fud_id: i64,
    archivo: &ArchivoDocumento,
) -> Result<(), FudError> {
    let tamano = archivo.contenido.len() as i64;
    conexion
        .execute(
            "INSERT INTO fud_documento_archivo
                (documento_id, fud_id, nombre, mime, tamano, contenido)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(documento_id) DO UPDATE SET
                fud_id = excluded.fud_id,
                nombre = excluded.nombre,
                mime = excluded.mime,
                tamano = excluded.tamano,
                contenido = excluded.contenido,
                actualizado_en = datetime('now')",
            params![
                documento_id,
                fud_id,
                &archivo.nombre,
                &archivo.mime,
                tamano,
                archivo.contenido.as_slice(),
            ],
        )
        .map_err(error_local)?;
    Ok(())
}

fn eliminar_archivo_local(
    conexion: &Connection,
    documento_id: i64,
    fud_id: i64,
) -> Result<(), FudError> {
    conexion
        .execute(
            "DELETE FROM fud_documento_archivo
             WHERE documento_id = ?1 AND fud_id = ?2",
            params![documento_id, fud_id],
        )
        .map_err(error_local)?;
    Ok(())
}

fn meta_archivo_documento(
    conexion: &Connection,
    documento_id: i64,
    fud_id: i64,
) -> Option<MetaArchivoDocumento> {
    conexion
        .query_row(
            "SELECT nombre, mime, tamano FROM fud_documento_archivo
             WHERE documento_id = ?1 AND fud_id = ?2",
            params![documento_id, fud_id],
            |fila| {
                Ok(MetaArchivoDocumento {
                    nombre: fila.get(0)?,
                    mime: fila.get(1)?,
                    tamano: fila.get(2)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
}

fn aplicar_meta_archivo(documento: &mut Value, meta: Option<&MetaArchivoDocumento>) {
    let Some(mapa) = documento.as_object_mut() else {
        return;
    };
    match meta {
        Some(meta) => {
            mapa.insert("tiene_archivo".into(), json!(true));
            mapa.insert("archivo_mime".into(), json!(meta.mime));
            mapa.insert("archivo_tamano".into(), json!(meta.tamano));
            mapa.insert(
                "previsualizable".into(),
                json!(mime_archivo_permitido(&meta.mime)),
            );
            mapa.insert("archivo_nombre".into(), json!(meta.nombre));
        }
        None => {
            mapa.insert("tiene_archivo".into(), json!(false));
            mapa.insert("archivo_mime".into(), Value::Null);
            mapa.insert("archivo_tamano".into(), Value::Null);
            mapa.insert("previsualizable".into(), json!(false));
            mapa.insert("archivo_nombre".into(), Value::Null);
        }
    }
}

struct MetaArchivoS3 {
    nombre: String,
    mime: Option<String>,
}

fn s3_activo_en_conexion(conexion: &Connection) -> bool {
    conexion
        .query_row(
            "SELECT s3_activo FROM configuracion_fud WHERE id = 1",
            [],
            |fila| fila.get::<_, i64>(0),
        )
        .map(|valor| valor != 0)
        .unwrap_or(false)
}

fn meta_archivo_s3_desde_documento(documento: &Value) -> Option<MetaArchivoS3> {
    let mapa = documento.as_object()?;
    let file_path = objeto_texto(mapa, "file_path")?;
    let clave = clave_s3_de_file_path(file_path)?;
    let nombre = objeto_texto(mapa, "name")
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            clave
                .rsplit('/')
                .next()
                .filter(|valor| !valor.is_empty())
                .unwrap_or(&clave)
                .to_string()
        });
    let mime = inferir_mime_archivo_por_nombre(&nombre)
        .or_else(|| inferir_mime_archivo_por_nombre(&clave))
        .map(str::to_string);
    Some(MetaArchivoS3 { nombre, mime })
}

fn aplicar_meta_archivo_s3(documento: &mut Value, meta: &MetaArchivoS3) {
    let Some(mapa) = documento.as_object_mut() else {
        return;
    };
    mapa.insert("tiene_archivo".into(), json!(true));
    mapa.insert("archivo_tamano".into(), Value::Null);
    mapa.insert("archivo_nombre".into(), json!(meta.nombre));
    match &meta.mime {
        Some(mime) => {
            mapa.insert("archivo_mime".into(), json!(mime));
            mapa.insert(
                "previsualizable".into(),
                json!(mime_archivo_permitido(mime)),
            );
        }
        None => {
            mapa.insert("archivo_mime".into(), Value::Null);
            mapa.insert("previsualizable".into(), json!(false));
        }
    }
}

fn enriquecer_documento_archivo(
    conexion: Option<&Connection>,
    documento: &mut Value,
    documento_id: i64,
    fud_id: i64,
) {
    let meta = conexion.and_then(|conexion| meta_archivo_documento(conexion, documento_id, fud_id));
    if let Some(meta) = meta.as_ref() {
        aplicar_meta_archivo(documento, Some(meta));
        return;
    }
    let s3_activo = conexion.map(s3_activo_en_conexion).unwrap_or(false);
    if s3_activo {
        if let Some(meta_s3) = meta_archivo_s3_desde_documento(documento) {
            aplicar_meta_archivo_s3(documento, &meta_s3);
            return;
        }
    }
    aplicar_meta_archivo(documento, None);
}

fn enriquecer_documento_archivo_estado(
    estado: &EstadoApp,
    documento: &mut Value,
    documento_id: i64,
    fud_id: i64,
) {
    let conexion = abrir_local(estado).ok();
    enriquecer_documento_archivo(conexion.as_ref(), documento, documento_id, fud_id);
}

fn leer_archivo_local_bd(
    conexion: &Connection,
    documento_id: i64,
    fud_id: i64,
) -> Result<Option<(String, String, i64, Vec<u8>)>, FudError> {
    conexion
        .query_row(
            "SELECT nombre, mime, tamano, contenido FROM fud_documento_archivo
             WHERE documento_id = ?1 AND fud_id = ?2",
            params![documento_id, fud_id],
            |fila| {
                Ok((
                    fila.get(0)?,
                    fila.get(1)?,
                    fila.get(2)?,
                    fila.get(3)?,
                ))
            },
        )
        .optional()
        .map_err(error_local)
}

fn leer_archivo_documento_local(
    conexion: &Connection,
    sesion: &Sesion,
    fud_id: i64,
    documento_id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:leer")?;
    let Some((nombre, mime, tamano, contenido)) =
        leer_archivo_local_bd(conexion, documento_id, fud_id)?
    else {
        return Err(FudError::no_encontrado(
            "Archivo no disponible en este equipo",
        ));
    };
    Ok(json!({
        "id": documento_id,
        "fud_id": fud_id,
        "nombre": nombre,
        "mime": mime,
        "tamano": tamano,
        "contenido_base64": STANDARD.encode(&contenido),
        "previsualizable": true,
    }))
}

fn archivo_local_json(
    documento_id: i64,
    fud_id: i64,
    nombre: String,
    mime: String,
    tamano: i64,
    contenido: &[u8],
) -> Value {
    json!({
        "id": documento_id,
        "fud_id": fud_id,
        "nombre": nombre,
        "mime": mime,
        "tamano": tamano,
        "contenido_base64": STANDARD.encode(contenido),
        "previsualizable": true,
    })
}

/// Combina la metadata local del documento con la de PostgreSQL.
///
/// PostgreSQL es la fuente autoritativa cuando devuelve una fila; se conservan
/// los campos de la caché que no vengan en la fila para no perder datos de
/// apoyo (por ejemplo `name` si la columna no viniera en el JSON). Sin fila de
/// PostgreSQL se usa la caché local como respaldo offline.
fn elegir_metadatos_documento(cache: Option<Value>, pg: Option<Value>) -> Option<Value> {
    let cache = match cache {
        Some(Value::Object(mapa)) => Some(mapa),
        _ => None,
    };
    let pg = match pg {
        Some(Value::Object(mapa)) => Some(mapa),
        _ => None,
    };
    match (cache, pg) {
        (cache, Some(pg)) => {
            let mut combinado = cache.unwrap_or_default();
            for (campo, valor) in pg {
                combinado.insert(campo, valor);
            }
            Some(Value::Object(combinado))
        }
        (Some(cache), None) => Some(Value::Object(cache)),
        (None, None) => None,
    }
}

fn clave_s3_de_metadatos(mapa: &Map<String, Value>) -> Option<String> {
    objeto_texto(mapa, "file_path")
        .map(str::trim)
        .and_then(clave_s3_de_file_path)
}

fn claves_s3_de_metadatos(config: &ConfigFud, mapa: &Map<String, Value>) -> Vec<String> {
    objeto_texto(mapa, "file_path")
        .map(|ruta| claves_s3_candidatas(config, ruta))
        .unwrap_or_default()
}

/// Indica si tras un 404 de S3 conviene refrescar metadatos desde PostgreSQL.
fn debe_refrescar_documento_tras_404(es_no_encontrado: bool, metadata_de_pg: bool) -> bool {
    es_no_encontrado && !metadata_de_pg
}

/// Devuelve la nueva clave S3 cuando la metadata refrescada cambia el `file_path`.
fn clave_refrescada_tras_404(
    clave_actual: &str,
    refrescado: &Map<String, Value>,
) -> Option<String> {
    let nueva = clave_s3_de_metadatos(refrescado)?;
    (nueva != clave_actual).then_some(nueva)
}

/// Devuelve los candidatos recalculados tras refrescar la metadata, sólo si el
/// `file_path` cambió y produjo un conjunto distinto de claves a probar.
fn candidatos_refrescados_tras_404(
    config: &ConfigFud,
    candidatos_actuales: &[String],
    refrescado: &Map<String, Value>,
) -> Option<Vec<String>> {
    let clave_actual = candidatos_actuales.first()?;
    clave_refrescada_tras_404(clave_actual, refrescado)?;
    let nuevos = claves_s3_de_metadatos(config, refrescado);
    (!nuevos.is_empty() && nuevos != candidatos_actuales).then_some(nuevos)
}

/// Consulta la metadata del documento en PostgreSQL sin romper el modo offline:
/// cualquier error de conexión o consulta se traduce en `None` para usar la
/// caché local.
async fn consultar_documento_postgres(
    estado: &EstadoApp,
    documento_id: i64,
    fud_id: i64,
) -> Option<Value> {
    let offline = abrir_local(estado)
        .ok()
        .and_then(|conexion| leer_meta_fud(&conexion, "fuera_de_linea"))
        .as_deref()
        == Some("1");
    if offline {
        return None;
    }
    let pool = pool_fud(estado).await.ok()?;
    let fila: Result<Option<String>, _> = sqlx::query_scalar(
        "SELECT to_jsonb(d)::text FROM documentos d WHERE d.id = $1 AND d.fud_id = $2",
    )
    .bind(documento_id)
    .bind(fud_id)
    .fetch_optional(&pool)
    .await;
    match fila {
        Ok(Some(texto)) => match parsear_json(texto) {
            Value::Object(mapa) => Some(Value::Object(mapa)),
            _ => None,
        },
        _ => None,
    }
}

async fn obtener_archivo_documento_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    fud_id: i64,
    documento_id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:leer")?;
    let conexion = abrir_local(estado)?;
    if let Some((nombre, mime, tamano, contenido)) =
        leer_archivo_local_bd(&conexion, documento_id, fud_id)?
    {
        return Ok(archivo_local_json(
            documento_id,
            fud_id,
            nombre,
            mime,
            tamano,
            &contenido,
        ));
    }

    let config = match leer_configuracion_fud(estado) {
        Ok(config) => config,
        Err(_) => {
            return Err(FudError::no_encontrado(
                "Archivo no disponible en este equipo",
            ))
        }
    };
    if !config.s3_activo {
        return Err(FudError::no_encontrado(
            "Archivo no disponible en este equipo",
        ));
    }

    let cache_meta = leer_cache_entidad_id(&conexion, "documento", documento_id)
        .ok()
        .flatten()
        .filter(|mapa| {
            objeto_a_i64(mapa, "fud_id")
                .map(|valor| valor == fud_id)
                .unwrap_or(true)
        });
    // PostgreSQL es autoritativo aunque la caché local tenga un `file_path` con
    // forma S3 válida: los documentos heredados pueden tener una ruta obsoleta.
    let pg_meta = consultar_documento_postgres(estado, documento_id, fud_id).await;
    let metadata_de_pg = pg_meta.is_some();
    let elegido = elegir_metadatos_documento(cache_meta.map(Value::Object), pg_meta);
    let Some(Value::Object(mut mapa)) = elegido else {
        return Err(FudError::no_encontrado(
            "Archivo no disponible en este equipo",
        ));
    };
    if metadata_de_pg {
        if let Err(error) =
            guardar_cache(&conexion, "documento", documento_id, Some(fud_id), &mapa)
        {
            eprintln!(
                "[FUD] no se pudo actualizar la caché del documento {documento_id}: {}",
                error.mensaje
            );
        }
    }
    let mut candidatos = claves_s3_de_metadatos(&config, &mapa);
    if candidatos.is_empty() {
        return Err(FudError::no_encontrado(
            "Archivo no disponible en este equipo",
        ));
    }

    let mut descarga = descargar_documento_s3_candidatos(&config, &candidatos).await;
    let es_no_encontrado = matches!(&descarga, Err(error) if error.es_no_encontrado);
    if debe_refrescar_documento_tras_404(es_no_encontrado, metadata_de_pg) {
        // La ruta vino de la caché y ningún candidato existe en RustFS: una
        // sola vez se refresca la metadata desde PostgreSQL y, si cambian las
        // claves candidatas, se reintenta la descarga.
        if let Some(pg_valor) = consultar_documento_postgres(estado, documento_id, fud_id).await {
            if let Some(Value::Object(combinado)) = elegir_metadatos_documento(
                Some(Value::Object(mapa.clone())),
                Some(pg_valor),
            ) {
                if let Err(error) =
                    guardar_cache(&conexion, "documento", documento_id, Some(fud_id), &combinado)
                {
                    eprintln!(
                        "[FUD] no se pudo actualizar la caché del documento {documento_id}: {}",
                        error.mensaje
                    );
                }
                if let Some(nuevos_candidatos) =
                    candidatos_refrescados_tras_404(&config, &candidatos, &combinado)
                {
                    candidatos = nuevos_candidatos;
                    descarga = descargar_documento_s3_candidatos(&config, &candidatos).await;
                }
                mapa = combinado;
            }
        }
    }
    let descarga = descarga?;
    let clave = descarga.clave;
    let contenido = descarga.contenido;
    let content_type = descarga.content_type;
    if contenido.is_empty() {
        return Err(FudError::inprocesable(
            "El documento está vacío en RustFS (S3)",
        ));
    }
    let nombre = objeto_texto(&mapa, "name")
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            clave
                .rsplit('/')
                .next()
                .filter(|valor| !valor.is_empty())
                .unwrap_or(&clave)
                .to_string()
        });
    let mime = inferir_mime_archivo_por_nombre(&nombre)
        .or_else(|| inferir_mime_archivo_por_nombre(&clave))
        .map(str::to_string)
        .or_else(|| {
            content_type
                .map(|valor| normalizar_mime_archivo(&valor))
                .filter(|valor| !valor.is_empty())
        })
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let tamano = contenido.len() as i64;
    let archivo = ArchivoDocumento {
        nombre: nombre.clone(),
        mime: mime.clone(),
        contenido: contenido.clone(),
    };
    if let Err(error) = guardar_archivo_local(&conexion, documento_id, fud_id, &archivo) {
        eprintln!(
            "[FUD] no se pudo cachear localmente el documento {documento_id} descargado de RustFS (S3): {}",
            error.mensaje
        );
    }
    Ok(archivo_local_json(
        documento_id,
        fud_id,
        nombre,
        mime,
        tamano,
        &contenido,
    ))
}

async fn listar_documentos_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    fud_id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:leer")?;
    let pool = pool_fud(estado).await?;
    let existe: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM fuds WHERE id = $1)")
        .bind(fud_id)
        .fetch_one(&pool)
        .await
        .map_err(error_datos)?;
    if !existe {
        return Err(FudError::no_encontrado("FUD no encontrado"));
    }
    let filas: Vec<String> = sqlx::query_scalar(
        "SELECT to_jsonb(d)::text FROM documentos d WHERE d.fud_id = $1 ORDER BY d.id DESC",
    )
    .bind(fud_id)
    .fetch_all(&pool)
    .await
    .map_err(error_datos)?;
    let conexion = abrir_local(estado).ok();
    let mut elementos: Vec<Value> = filas.into_iter().map(parsear_json).collect();
    for elemento in &mut elementos {
        if let Some(doc_id) = elemento.get("id").and_then(valor_a_i64) {
            enriquecer_documento_archivo(conexion.as_ref(), elemento, doc_id, fud_id);
        }
    }
    let total = elementos.len() as i64;
    Ok(json!({
        "total": total,
        "pagina": 1,
        "tamano": total.max(1),
        "elementos": elementos,
    }))
}

async fn insertar_documento_con_archivo(
    estado: &EstadoApp,
    pool: &PgPool,
    datos: &mut Map<String, Value>,
    archivo: Option<&ArchivoDocumento>,
    fud_id: i64,
    user_id: i64,
) -> Result<(i64, Value), FudError> {
    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_004).await.map_err(error_datos)?;
    let id = siguiente_id(&mut tx, "documentos").await.map_err(error_datos)?;
    datos.insert("id".into(), json!(id));
    datos.insert("fud_id".into(), json!(fud_id));
    datos.insert("user_id".into(), json!(user_id));
    let fila = match insertar_dinamico(&mut tx, "documentos", DOCUMENTO_CREATE, datos).await {
        Ok(fila) => fila,
        Err(error) => {
            let _ = tx.rollback().await;
            return Err(error);
        }
    };
    if let Some(archivo) = archivo {
        if let Err(error) = guardar_archivo_documento_online(estado, id, fud_id, archivo) {
            let _ = tx.rollback().await;
            return Err(error);
        }
    }
    if let Err(error) = tx.commit().await {
        if archivo.is_some() {
            compensar_archivo_documento_local(estado, id, fud_id);
        }
        return Err(error_datos(error));
    }
    Ok((id, fila))
}

async fn crear_documento_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    fud_id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:crear")?;
    let pool = pool_fud(estado).await?;
    let config = leer_configuracion_fud(estado)?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let archivo = validar_archivo_documento(&datos)?;
    quitar_campos_archivo(&mut datos);
    let user_id = usuario_fud(&pool, sesion).await?;
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM fuds WHERE id = $1)")
        .bind(fud_id)
        .fetch_one(&pool)
        .await
        .map_err(error_datos)?
    {
        return Err(FudError::no_encontrado("FUD no encontrado"));
    }
    aplicar_metadatos_documento(&mut datos, archivo.as_ref(), fud_id, config.s3_activo)?;
    if datos.get("nombre_doc").map(Value::is_null).unwrap_or(true) {
        datos.insert("nombre_doc".into(), json!("DOCUMENTO"));
    }

    let clave_s3 = if config.s3_activo && archivo.is_some() {
        datos
            .get("file_path")
            .and_then(Value::as_str)
            .and_then(clave_s3_de_file_path)
    } else {
        None
    };
    if let (Some(clave), Some(archivo)) = (clave_s3.as_deref(), archivo.as_ref()) {
        // Si S3 falla no se inserta nada en PostgreSQL ni se guarda copia local.
        subir_a_s3(&config, clave, &archivo.contenido, &archivo.mime).await?;
    }

    let (id, mut fila) = match insertar_documento_con_archivo(
        estado,
        &pool,
        &mut datos,
        archivo.as_ref(),
        fud_id,
        user_id,
    )
    .await
    {
        Ok(resultado) => resultado,
        Err(error) => {
            if let Some(clave) = clave_s3.as_deref() {
                eliminar_de_s3_best_effort(&config, clave).await;
            }
            return Err(error);
        }
    };
    enriquecer_documento_archivo_estado(estado, &mut fila, id, fud_id);
    auditar(
        estado,
        sesion,
        "CREAR",
        "fud_documento",
        id,
        json!({ "fud_id": fud_id }),
    );
    Ok(fila)
}

async fn eliminar_documento_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    fud_id: i64,
    doc_id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:eliminar")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "DELETE FROM documentos WHERE id = $1 AND fud_id = $2 RETURNING to_jsonb(documentos)::text",
    )
    .bind(doc_id)
    .bind(fud_id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let mut fila = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Documento no encontrado para el FUD"))?;
    let file_path = fila
        .get("file_path")
        .and_then(Value::as_str)
        .map(str::to_string);
    let config = leer_configuracion_fud(estado).ok();
    match abrir_local(estado).and_then(|conexion| eliminar_archivo_local(&conexion, doc_id, fud_id)) {
        Ok(()) => {}
        Err(error) => eprintln!(
            "[FUD] no se pudo eliminar el archivo local del documento {doc_id}: {}",
            error.mensaje
        ),
    }
    // La eliminación en RustFS (S3) es best-effort: si falla se registra pero
    // no se revierte el borrado local/PostgreSQL ni se bloquea al usuario. Se
    // intentan todas las variantes de clave (documentos heredados); un 404 de
    // un candidato inexistente no se considera error.
    if let (Some(config), Some(file_path)) = (config.as_ref(), file_path.as_deref()) {
        if config.s3_activo {
            for clave in claves_s3_candidatas(config, file_path) {
                if let Err(error) = eliminar_de_s3(config, &clave).await {
                    eprintln!(
                        "[FUD] no se pudo eliminar el objeto S3 del documento {doc_id} ({clave}): {}",
                        error.mensaje
                    );
                }
            }
        }
    }
    // El documento ya no existe: la respuesta de borrado no debe anunciarlo
    // como previsualizable aunque conservara una ruta S3 en la fila devuelta.
    aplicar_meta_archivo(&mut fila, None);
    auditar(
        estado,
        sesion,
        "ELIMINAR",
        "fud_documento",
        doc_id,
        json!({ "fud_id": fud_id }),
    );
    Ok(fila)
}

// ---------------------------------------------------------------------------
// Asesores
// ---------------------------------------------------------------------------

const ASESOR_CREATE: &[&str] = &[
    "id",
    "nombre",
    "comentario",
    "id_user",
    "correo",
    "telefono",
    "status",
    "tempid",
    "sexo",
];
const ASESOR_UPDATE: &[&str] = &[
    "nombre",
    "comentario",
    "correo",
    "telefono",
    "status",
    "sexo",
];

async fn listar_asesores(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:leer")?;
    let pool = pool_fud(estado).await?;
    let (pagina, tamano, offset) = metadatos_lista(&filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let sexo_modo = filtro.sexo.map(SexoAsesorFiltro::como_sql);
    let where_sql = "WHERE ($1::text IS NULL \
        OR translate(lower(COALESCE(a.nombre, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(a.correo, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(a.telefono, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%') \
        AND ($2::bool IS NULL OR (CASE WHEN $2 THEN a.status = 1 ELSE a.status = 0 END)) \
        AND ($3::text IS NULL \
            OR ($3::text = 'true' AND a.sexo = true) \
            OR ($3::text = 'false' AND a.sexo = false) \
            OR ($3::text = 'null' AND a.sexo IS NULL)) \
        AND ($4::bool IS NULL OR EXISTS (SELECT 1 FROM designaciones d \
            WHERE d.asesor_id = a.tempid AND d.status = true) = $4::bool)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*)::bigint FROM asesores a {where_sql}"))
        .bind(buscar.as_deref())
        .bind(filtro.status)
        .bind(sexo_modo)
        .bind(filtro.con_designaciones)
        .fetch_one(&pool)
        .await
        .map_err(error_datos)?;
    let filas: Vec<String> = sqlx::query_scalar(&format!(
        "SELECT to_jsonb(a)::text FROM asesores a {where_sql} ORDER BY a.id DESC LIMIT $5 OFFSET $6"
    ))
    .bind(buscar.as_deref())
    .bind(filtro.status)
    .bind(sexo_modo)
    .bind(filtro.con_designaciones)
    .bind(tamano)
    .bind(offset)
    .fetch_all(&pool)
    .await
    .map_err(error_datos)?;
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": filas.into_iter().map(parsear_json).collect::<Vec<_>>(),
    }))
}

async fn detalle_asesor(estado: &EstadoApp, sesion: &Sesion, id: i64) -> Result<Value, FudError> {
    sesion.exigir("asesores:leer")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> =
        sqlx::query_scalar("SELECT to_jsonb(a)::text FROM asesores a WHERE a.id = $1")
            .bind(id)
            .fetch_optional(&pool)
            .await
            .map_err(error_datos)?;
    fila.map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Asesor no encontrado"))
}

async fn crear_asesor(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:crear")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let user_id = usuario_fud(&pool, sesion).await?;
    let nombre = datos
        .get("nombre")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .ok_or_else(|| FudError::inprocesable("El nombre del asesor es obligatorio"))?
        .to_string();

    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_002).await.map_err(error_datos)?;
    let id = siguiente_id(&mut tx, "asesores").await.map_err(error_datos)?;
    let tempid = match datos.get("tempid").and_then(Value::as_i64) {
        Some(valor) if valor > 0 => {
            let existe: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM asesores WHERE tempid = $1)")
                    .bind(valor as i32)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(error_datos)?;
            if existe {
                return Err(FudError::conflicto(
                    "El tempid ya está asignado a otro asesor",
                ));
            }
            valor
        }
        _ => sqlx::query_scalar("SELECT COALESCE(MAX(tempid), 0)::bigint + 1 FROM asesores")
            .fetch_one(&mut *tx)
            .await
            .map_err(error_datos)?,
    };
    datos.insert("id".into(), json!(id));
    datos.insert("tempid".into(), json!(tempid));
    datos.insert("nombre".into(), json!(nombre));
    datos.insert("id_user".into(), json!(user_id));
    if datos.get("status").map(Value::is_null).unwrap_or(true) {
        datos.insert("status".into(), json!(1));
    }
    let fila = insertar_dinamico(&mut tx, "asesores", ASESOR_CREATE, &datos).await?;
    tx.commit().await.map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "CREAR",
        "asesor",
        id,
        json!({ "tempid": tempid }),
    );
    Ok(fila)
}

async fn actualizar_asesor(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:editar")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    if let Some(nombre) = datos.get("nombre").and_then(Value::as_str) {
        if nombre.trim().is_empty() {
            return Err(FudError::inprocesable(
                "El nombre del asesor es obligatorio",
            ));
        }
    }
    let mut tx = pool.begin().await.map_err(error_datos)?;
    let fila = actualizar_dinamico(&mut tx, "asesores", ASESOR_UPDATE, id, &datos)
        .await?
        .ok_or_else(|| FudError::no_encontrado("Asesor no encontrado"))?;
    tx.commit().await.map_err(error_datos)?;
    auditar(estado, sesion, "ACTUALIZAR", "asesor", id, json!({}));
    Ok(fila)
}

async fn eliminar_asesor(estado: &EstadoApp, sesion: &Sesion, id: i64) -> Result<Value, FudError> {
    sesion.exigir("asesores:eliminar")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "UPDATE asesores SET status = 0, updated_at = now() WHERE id = $1 RETURNING to_jsonb(asesores)::text",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let fila = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Asesor no encontrado"))?;
    auditar(estado, sesion, "ELIMINAR", "asesor", id, json!({}));
    Ok(fila)
}

// ---------------------------------------------------------------------------
// Historial de ayudas
// ---------------------------------------------------------------------------

const HISTO_AYUDA_CREATE: &[&str] = &[
    "id",
    "fud_id",
    "fecha",
    "tipo_ayuda",
    "delegacion",
    "ambito",
    "del_otorga",
    "user_id",
    "estatus",
    "costo",
    "nombre",
    "parentesco",
    "comentario",
    "observaciones",
    "folio",
    "no_expediente_ts",
    "nombre_iniciales",
    "nombre_victima",
    "sexo",
    "edad",
    "delito",
    "municipio",
    "tipo_victima",
    "modalidad",
    "psicologa",
    "year",
    "created_at",
    "updated_at",
];

const HISTO_AYUDA_UPDATE: &[&str] = &[
    "fud_id",
    "fecha",
    "tipo_ayuda",
    "delegacion",
    "ambito",
    "del_otorga",
    "costo",
    "nombre",
    "parentesco",
    "comentario",
    "observaciones",
    "folio",
    "no_expediente_ts",
    "nombre_iniciales",
    "nombre_victima",
    "sexo",
    "edad",
    "delito",
    "municipio",
    "tipo_victima",
    "modalidad",
    "psicologa",
    "updated_at",
];

async fn listar_histo_ayudas(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let pool = pool_fud(estado).await?;
    let (pagina, tamano, offset) = metadatos_lista(&filtro);
    let patron = mensaje_buscar(filtro.buscar.as_deref())
        .map(|texto| format!("%{}%", normalizar_busqueda(texto)));
    let filtro_sql = "($1::text IS NULL \
        OR translate(lower(COALESCE(f.unico, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(f.\"folioFUD\", '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(f.nombre_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(f.apellido1_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(f.apellido2_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(btrim(regexp_replace(concat_ws(' ', COALESCE(f.nombre_victima, ''), \
                COALESCE(f.apellido1_victima, ''), COALESCE(f.apellido2_victima, '')), \
                '\\s+', ' ', 'g'))), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(h.tipo_ayuda, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(h.ambito, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(h.observaciones, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
        OR translate(lower(COALESCE(u.name, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1)";
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*)::bigint FROM histo_ayudas h LEFT JOIN fuds f ON f.id = h.fud_id LEFT JOIN users u ON u.id = h.user_id WHERE h.estatus = 'Activo' AND {filtro_sql}"
    ))
    .bind(patron.as_deref())
    .fetch_one(&pool)
    .await
    .map_err(error_datos)?;
    let filas: Vec<String> = sqlx::query_scalar(&format!(
        "SELECT (to_jsonb(h) || jsonb_build_object('fud_unico', f.unico, 'fud_folio', f.\"folioFUD\", 'victima_nombre', trim(concat_ws(' ', f.nombre_victima, f.apellido1_victima, f.apellido2_victima)), 'usuario_nombre', u.name))::text FROM histo_ayudas h LEFT JOIN fuds f ON f.id = h.fud_id LEFT JOIN users u ON u.id = h.user_id WHERE h.estatus = 'Activo' AND {filtro_sql} ORDER BY h.created_at DESC, h.id DESC LIMIT $2 OFFSET $3"
    ))
    .bind(patron.as_deref())
    .bind(tamano)
    .bind(offset)
    .fetch_all(&pool)
    .await
    .map_err(error_datos)?;
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": filas.into_iter().map(parsear_json).collect::<Vec<_>>(),
    }))
}

async fn detalle_histo_ayuda(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "SELECT (to_jsonb(h) || jsonb_build_object('fud_unico', f.unico, 'fud_folio', f.\"folioFUD\", 'victima_nombre', trim(concat_ws(' ', f.nombre_victima, f.apellido1_victima, f.apellido2_victima)), 'usuario_nombre', u.name))::text FROM histo_ayudas h LEFT JOIN fuds f ON f.id = h.fud_id LEFT JOIN users u ON u.id = h.user_id WHERE h.id = $1",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    fila.map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Ayuda no encontrada"))
}

async fn opciones_histo_ayudas(estado: &EstadoApp, sesion: &Sesion) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let pool = pool_fud(estado).await?;
    let filas = sqlx::query(
        "SELECT COALESCE(tipo, '') AS tipo, COALESCE(nombre, '') AS nombre FROM ayudas ORDER BY tipo, nombre",
    )
    .fetch_all(&pool)
    .await
    .map_err(error_datos)?;
    let ayudas: Vec<Value> = filas
        .into_iter()
        .map(|fila| {
            json!({
                "tipo": fila.get::<String, _>("tipo"),
                "nombre": fila.get::<String, _>("nombre"),
            })
        })
        .collect();
    Ok(json!({
        "delegaciones": ["CA PUE", "CA TEZ", "CA HUA", "CA IZM"],
        "ayudas": ayudas,
    }))
}

async fn buscar_fuds_histo_ayudas(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let pool = pool_fud(estado).await?;
    let patron = mensaje_buscar(filtro.buscar.as_deref())
        .map(|texto| format!("%{}%", normalizar_busqueda(texto)));
    let filas: Vec<String> = sqlx::query_scalar(
        "SELECT (to_jsonb(f) || jsonb_build_object('nombre_completo', trim(concat_ws(' ', f.nombre_victima, f.apellido1_victima, f.apellido2_victima))))::text FROM fuds f WHERE f.status = true AND ($1::text IS NULL \
         OR translate(lower(COALESCE(f.unico, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
         OR translate(lower(COALESCE(f.nombre_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
         OR translate(lower(COALESCE(f.apellido1_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
         OR translate(lower(COALESCE(f.apellido2_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1 \
         OR translate(lower(btrim(regexp_replace(concat_ws(' ', COALESCE(f.nombre_victima, ''), COALESCE(f.apellido1_victima, ''), COALESCE(f.apellido2_victima, '')), '\\s+', ' ', 'g'))), 'áéíóúüñ', 'aeiouun') ILIKE $1) ORDER BY f.id DESC LIMIT 10",
    )
    .bind(patron.as_deref())
    .fetch_all(&pool)
    .await
    .map_err(error_datos)?;
    Ok(json!({
        "elementos": filas.into_iter().map(parsear_json).collect::<Vec<_>>(),
    }))
}

async fn crear_histo_ayuda(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud:crear")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let user_id = usuario_fud(&pool, sesion).await?;
    let faltantes: Vec<&str> = ["fud_id", "fecha", "delegacion", "tipo_ayuda", "ambito"]
        .into_iter()
        .filter(|campo| {
            datos
                .get(*campo)
                .map(|valor| valor.is_null() || valor.as_str().is_some_and(|texto| texto.trim().is_empty()))
                .unwrap_or(true)
        })
        .collect();
    if !faltantes.is_empty() {
        return Err(FudError::inprocesable(format!(
            "Faltan campos obligatorios: {}",
            faltantes.join(", ")
        )));
    }
    let ahora = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_007).await.map_err(error_datos)?;
    let id = siguiente_id(&mut tx, "histo_ayudas").await.map_err(error_datos)?;
    datos.insert("id".to_string(), json!(id));
    datos.insert("user_id".to_string(), json!(user_id));
    datos.insert(
        "del_otorga".to_string(),
        datos
            .get("del_otorga")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_default()
            .into(),
    );
    datos.insert("estatus".to_string(), json!("Activo"));
    datos.insert("year".to_string(), json!(Utc::now().year()));
    datos.insert("created_at".to_string(), json!(ahora));
    datos.insert("updated_at".to_string(), json!(ahora));
    let fila = insertar_dinamico(&mut tx, "histo_ayudas", HISTO_AYUDA_CREATE, &datos).await?;
    tx.commit().await.map_err(error_datos)?;
    auditar(estado, sesion, "CREAR", "histo_ayuda", id, json!({}));
    Ok(fila)
}

async fn actualizar_histo_ayuda(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud:editar")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let ahora = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    datos.insert("updated_at".to_string(), json!(ahora));
    if !datos.contains_key("del_otorga") {
        datos.insert("del_otorga".to_string(), json!(""));
    }
    let mut tx = pool.begin().await.map_err(error_datos)?;
    let fila = actualizar_dinamico(&mut tx, "histo_ayudas", HISTO_AYUDA_UPDATE, id, &datos)
        .await?
        .ok_or_else(|| FudError::no_encontrado("Ayuda no encontrada"))?;
    tx.commit().await.map_err(error_datos)?;
    auditar(estado, sesion, "ACTUALIZAR", "histo_ayuda", id, json!({}));
    Ok(fila)
}

async fn eliminar_histo_ayuda(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud:eliminar")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "UPDATE histo_ayudas SET estatus = 'Inactivo', updated_at = now() WHERE id = $1 RETURNING to_jsonb(histo_ayudas)::text",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let fila = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Ayuda no encontrada"))?;
    auditar(estado, sesion, "ELIMINAR", "histo_ayuda", id, json!({}));
    Ok(fila)
}

// ---------------------------------------------------------------------------
// Designaciones
// ---------------------------------------------------------------------------

const DESIGNACION_CREATE: &[&str] = &[
    "id",
    "asesor_id",
    "user_id",
    "fud_id",
    "fecha",
    "status",
    "enviado",
    "NameFile",
    "reg_oficialia",
    "fecha_recepcion_saj",
    "fecha_oficio",
    "num_oficio_autoridad",
    "num_oficio_saj",
    "inst_dirige",
    "cdi_nuat_cja_toca",
    "municipio",
    "victima",
    "autoridad_respuesta",
    "asunto",
    "servidor_publico_asignado",
    "servidor_publico_reasignado",
    "firmado_por",
    "observacion",
];
const DESIGNACION_UPDATE: &[&str] = &[
    "asesor_id",
    "fecha",
    "status",
    "enviado",
    "NameFile",
    "reg_oficialia",
    "fecha_recepcion_saj",
    "fecha_oficio",
    "num_oficio_autoridad",
    "num_oficio_saj",
    "inst_dirige",
    "cdi_nuat_cja_toca",
    "municipio",
    "victima",
    "autoridad_respuesta",
    "asunto",
    "servidor_publico_asignado",
    "servidor_publico_reasignado",
    "firmado_por",
    "observacion",
];

async fn resolver_asesor(
    conn: &mut PgConnection,
    candidato: i64,
) -> Result<(i64, String), FudError> {
    let fila = sqlx::query(
        "SELECT tempid, nombre FROM asesores \
         WHERE tempid = $1 OR id = $1 \
         ORDER BY CASE WHEN tempid = $1 THEN 0 ELSE 1 END LIMIT 1",
    )
    .bind(candidato as i32)
    .fetch_optional(&mut *conn)
    .await
    .map_err(error_datos)?;
    let Some(fila) = fila else {
        return Err(FudError::inprocesable("El asesor seleccionado no existe"));
    };
    let tempid: Option<i32> = fila.try_get("tempid").map_err(error_datos)?;
    let nombre: Option<String> = fila.try_get("nombre").map_err(error_datos)?;
    let tempid = tempid
        .ok_or_else(|| FudError::inprocesable("El asesor seleccionado no tiene tempid"))?;
    Ok((tempid as i64, nombre.unwrap_or_default()))
}

const DESIGNACION_SELECT: &str = "SELECT (to_jsonb(d) || jsonb_build_object(\
    'fud_unico', f.unico, \
    'fud_folio', f.\"folioFUD\", \
    'victima_nombre', trim(concat_ws(' ', f.nombre_victima, f.apellido1_victima, f.apellido2_victima)), \
    'asesor_nombre', COALESCE(a.nombre, d.servidor_publico_asignado), \
    'usuario_nombre', u.name\
))::text FROM designaciones d \
LEFT JOIN fuds f ON f.id = d.fud_id \
LEFT JOIN asesores a ON a.tempid = d.asesor_id \
LEFT JOIN users u ON u.id = d.user_id";

const DESIGNACION_WHERE_SQL: &str = "WHERE ($1::text IS NULL \
        OR translate(lower(COALESCE(f.unico, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(f.nombre_victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(d.victima, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(btrim(regexp_replace(concat_ws(' ', COALESCE(f.nombre_victima, ''), \
                COALESCE(f.apellido1_victima, ''), COALESCE(f.apellido2_victima, '')), \
                '\\s+', ' ', 'g'))), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(a.nombre, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%' \
        OR translate(lower(COALESCE(d.servidor_publico_asignado, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $1 || '%') \
        AND ($2::bool IS NULL OR d.status = $2) \
        AND ($3::bigint IS NULL OR d.fud_id = $3) \
        AND ($4::text IS NULL OR UPPER(COALESCE(d.asunto::text, '')) = $4::text) \
        AND ($5::text IS NULL \
            OR translate(lower(COALESCE(a.nombre, d.servidor_publico_asignado, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $5 || '%') \
        AND ($6::date IS NULL OR d.fecha::date >= $6::date) \
        AND ($7::date IS NULL OR d.fecha::date <= $7::date) \
        AND ($8::bool IS NULL OR d.enviado = $8::bool)";

async fn listar_designaciones(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:leer")?;
    let pool = pool_fud(estado).await?;
    let (pagina, tamano, offset) = metadatos_lista(&filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let asesor = filtro.asesor.as_deref().map(normalizar_busqueda);
    let fecha_desde = filtro
        .fecha_desde
        .map(|fecha| fecha.format("%Y-%m-%d").to_string());
    let fecha_hasta = filtro
        .fecha_hasta
        .map(|fecha| fecha.format("%Y-%m-%d").to_string());
    let where_sql = DESIGNACION_WHERE_SQL;
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*)::bigint FROM designaciones d \
         LEFT JOIN fuds f ON f.id = d.fud_id \
         LEFT JOIN asesores a ON a.tempid = d.asesor_id {where_sql}"
    ))
    .bind(buscar.as_deref())
    .bind(filtro.status)
    .bind(filtro.fud_id)
    .bind(filtro.asunto.as_deref())
    .bind(asesor.as_deref())
    .bind(fecha_desde.as_deref())
    .bind(fecha_hasta.as_deref())
    .bind(filtro.enviado)
    .fetch_one(&pool)
    .await
    .map_err(error_datos)?;
    let sql = format!("{DESIGNACION_SELECT} {where_sql} ORDER BY d.id DESC LIMIT $9 OFFSET $10");
    let filas: Vec<String> = sqlx::query_scalar(&sql)
        .bind(buscar.as_deref())
        .bind(filtro.status)
        .bind(filtro.fud_id)
        .bind(filtro.asunto.as_deref())
        .bind(asesor.as_deref())
        .bind(fecha_desde.as_deref())
        .bind(fecha_hasta.as_deref())
        .bind(filtro.enviado)
        .bind(tamano)
        .bind(offset)
        .fetch_all(&pool)
        .await
        .map_err(error_datos)?;
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": filas.into_iter().map(parsear_json).collect::<Vec<_>>(),
    }))
}

async fn exportar_designaciones(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: &FiltroLista,
    app: &tauri::AppHandle,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:leer")?;
    let pool = pool_fud(estado).await?;
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let asesor = filtro.asesor.as_deref().map(normalizar_busqueda);
    let fecha_desde = filtro
        .fecha_desde
        .map(|fecha| fecha.format("%Y-%m-%d").to_string());
    let fecha_hasta = filtro
        .fecha_hasta
        .map(|fecha| fecha.format("%Y-%m-%d").to_string());
    let sql = format!("{DESIGNACION_SELECT} {DESIGNACION_WHERE_SQL} ORDER BY d.id DESC");
    let filas: Vec<String> = sqlx::query_scalar(&sql)
        .bind(buscar.as_deref())
        .bind(filtro.status)
        .bind(filtro.fud_id)
        .bind(filtro.asunto.as_deref())
        .bind(asesor.as_deref())
        .bind(fecha_desde.as_deref())
        .bind(fecha_hasta.as_deref())
        .bind(filtro.enviado)
        .fetch_all(&pool)
        .await
        .map_err(error_datos)?;

    let mut libro = Workbook::new();
    let hoja = libro.add_worksheet();
    hoja.set_name("Designaciones").map_err(error_excel)?;
    let encabezado = Format::new().set_bold();
    let columnas = [
        "FUD",
        "FOLIO FUD",
        "VÍCTIMA",
        "ASESOR",
        "FECHA",
        "FECHA RECEPCIÓN SAJ",
        "ASUNTO",
        "OFICIO SAJ",
        "NO. OFICIO AUTORIDAD",
        "INSTITUCIÓN DIRIGE",
        "CDI / NUAT / CJA / TOCA",
        "MUNICIPIO",
        "AUTORIDAD QUE RESPONDE",
        "FIRMADO POR",
        "REG. OFICIALÍA",
        "SERVIDOR PÚBLICO ASIGNADO",
        "ESTATUS",
        "ENVIADO",
        "OBSERVACIÓN",
        "REGISTRADO POR",
    ];
    for (indice, titulo) in columnas.iter().enumerate() {
        hoja.write_string_with_format(0, indice as u16, *titulo, &encabezado)
            .map_err(error_excel)?;
        hoja.set_column_width(indice as u16, 20)
            .map_err(error_excel)?;
    }

    let total = filas.len();
    for (indice, fila) in filas.into_iter().enumerate() {
        let objeto = parsear_json(fila);
        let Some(mapa) = objeto.as_object() else {
            continue;
        };
        let texto = |clave: &str| -> String {
            objeto_valor_texto(mapa, clave)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let victima = {
            let nombre = texto("victima_nombre");
            if nombre.is_empty() {
                texto("victima")
            } else {
                nombre
            }
        };
        let estatus = match objeto_a_bool(mapa, "status") {
            Some(true) => "Activa",
            Some(false) => "Inactiva",
            None => "",
        };
        let enviado = match objeto_a_bool(mapa, "enviado") {
            Some(true) => "Sí",
            Some(false) => "No",
            None => "",
        };
        let valores = [
            texto("fud_unico"),
            texto("fud_folio"),
            victima,
            texto("asesor_nombre"),
            fecha_recibo_dd_mm_yyyy(&texto("fecha")),
            fecha_recibo_dd_mm_yyyy(&texto("fecha_recepcion_saj")),
            texto("asunto"),
            texto("num_oficio_saj"),
            texto("num_oficio_autoridad"),
            texto("inst_dirige"),
            texto("cdi_nuat_cja_toca"),
            texto("municipio"),
            texto("autoridad_respuesta"),
            texto("firmado_por"),
            texto("reg_oficialia"),
            texto("servidor_publico_asignado"),
            estatus.to_string(),
            enviado.to_string(),
            texto("observacion"),
            texto("usuario_nombre"),
        ];
        let renglon = (indice + 1) as u32;
        for (columna, valor) in valores.iter().enumerate() {
            hoja.write_string(renglon, columna as u16, valor.as_str())
                .map_err(error_excel)?;
        }
    }

    let bytes = libro.save_to_buffer().map_err(error_excel)?;
    let nombre = format!(
        "Designaciones-{}.xlsx",
        Local::now().format("%Y%m%d-%H%M%S")
    );
    let Some(ruta) = crate::guardar_bytes_descarga(app, &nombre, &bytes)
        .await
        .map_err(FudError::interno)?
    else {
        return Ok(json!({ "ok": true, "nombre": nombre, "ruta": "" }));
    };
    auditar(
        estado,
        sesion,
        "EXPORTAR",
        "designacion",
        0,
        json!({ "archivo": &nombre, "total": total }),
    );
    Ok(json!({
        "ok": true,
        "nombre": nombre,
        "ruta": ruta,
    }))
}

async fn detalle_designacion(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:leer")?;
    let pool = pool_fud(estado).await?;
    let sql = format!("{DESIGNACION_SELECT} WHERE d.id = $1");
    let fila: Option<String> = sqlx::query_scalar(&sql)
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(error_datos)?;
    fila.map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Designación no encontrada"))
}

async fn buscar_fud_duplicado_designacion(
    conn: &mut PgConnection,
    nombre: &str,
    cdi: &str,
) -> Result<Option<String>, FudError> {
    let sql = "SELECT COALESCE(NULLIF(trim(f.unico), ''), 'FUD #' || f.id) \
        FROM fuds f \
        WHERE lower(btrim(regexp_replace(concat_ws(' ', COALESCE(f.nombre_victima, ''), \
                COALESCE(f.apellido1_victima, ''), COALESCE(f.apellido2_victima, '')), \
                '\\s+', ' ', 'g'))) \
            = lower(btrim(regexp_replace($1, '\\s+', ' ', 'g'))) \
          AND (lower(btrim(regexp_replace(COALESCE(f.carpeta_insti, ''), '\\s+', ' ', 'g'))) \
                = lower(btrim(regexp_replace($2, '\\s+', ' ', 'g'))) \
            OR lower(btrim(regexp_replace(COALESCE(f.proceso_pj, ''), '\\s+', ' ', 'g'))) \
                = lower(btrim(regexp_replace($2, '\\s+', ' ', 'g')))) \
        ORDER BY f.id DESC LIMIT 1";
    let existente: Option<String> = sqlx::query_scalar(sql)
        .bind(nombre)
        .bind(cdi)
        .fetch_optional(&mut *conn)
        .await
        .map_err(error_datos)?;
    Ok(existente)
}

fn completar_designacion_desde_fud(
    datos: &mut Map<String, Value>,
    fud: &Map<String, Value>,
) {
    let victima = [
        objeto_valor_texto(fud, "nombre_victima").unwrap_or_default(),
        objeto_valor_texto(fud, "apellido1_victima").unwrap_or_default(),
        objeto_valor_texto(fud, "apellido2_victima").unwrap_or_default(),
    ]
    .into_iter()
    .map(|parte| parte.trim().to_string())
    .filter(|parte| !parte.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    let victima_vacia = datos
        .get("victima")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .is_empty();
    if victima_vacia && !victima.is_empty() {
        datos.insert("victima".into(), json!(victima));
    }

    let cdi = objeto_valor_texto(fud, "carpeta_insti")
        .filter(|valor| !valor.trim().is_empty())
        .or_else(|| objeto_valor_texto(fud, "proceso_pj"))
        .unwrap_or_default();
    let cdi_vacio = datos
        .get("cdi_nuat_cja_toca")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .is_empty();
    if cdi_vacio && !cdi.trim().is_empty() {
        datos.insert("cdi_nuat_cja_toca".into(), json!(cdi.trim()));
    }

    let municipio = objeto_valor_texto(fud, "municipio_hechos")
        .filter(|valor| !valor.trim().is_empty())
        .or_else(|| objeto_valor_texto(fud, "municipio_victima"))
        .unwrap_or_default();
    let municipio_vacio = datos
        .get("municipio")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .is_empty();
    if municipio_vacio && !municipio.trim().is_empty() {
        datos.insert("municipio".into(), json!(municipio.trim()));
    }
}

async fn buscar_fud_por_numero(
    conn: &mut PgConnection,
    numero: &str,
) -> Result<Option<Value>, FudError> {
    let texto = numero.trim();
    if texto.is_empty() {
        return Ok(None);
    }
    let exacta: Option<String> = sqlx::query_scalar(
        "SELECT to_jsonb(f)::text FROM fuds f \
         WHERE lower(btrim(COALESCE(f.unico, ''))) = lower(btrim($1)) \
         ORDER BY f.status DESC, f.id DESC LIMIT 1",
    )
    .bind(texto)
    .fetch_optional(&mut *conn)
    .await
    .map_err(error_datos)?;
    if let Some(fila) = exacta {
        return Ok(Some(parsear_json(fila)));
    }

    let solo_digitos = texto.chars().all(|caracter| caracter.is_ascii_digit());
    let partes: Vec<&str> = texto.split('/').collect();
    let con_anio = partes.len() == 2
        && !partes[0].is_empty()
        && !partes[1].is_empty()
        && partes
            .iter()
            .all(|parte| parte.chars().all(|caracter| caracter.is_ascii_digit()));

    let coincidencias: Vec<String> = if solo_digitos {
        if let Ok(expediente) = texto.parse::<i32>() {
            sqlx::query_scalar(
                "SELECT to_jsonb(f)::text FROM fuds f WHERE f.expediente = $1 \
                 ORDER BY f.status DESC, f.id DESC LIMIT 2",
            )
            .bind(expediente)
            .fetch_all(&mut *conn)
            .await
            .map_err(error_datos)?
        } else {
            Vec::new()
        }
    } else if con_anio {
        sqlx::query_scalar(
            "SELECT to_jsonb(f)::text FROM fuds f \
             WHERE btrim(split_part(COALESCE(f.unico, ''), '/', 1)) ~ '^[0-9]+$' \
               AND ltrim(btrim(split_part(f.unico, '/', 1)), '0') = ltrim($1, '0') \
               AND btrim(split_part(f.unico, '/', 2)) = $2 \
             ORDER BY f.status DESC, f.id DESC LIMIT 2",
        )
        .bind(partes[0])
        .bind(partes[1])
        .fetch_all(&mut *conn)
        .await
        .map_err(error_datos)?
    } else {
        Vec::new()
    };

    match coincidencias.len() {
        0 => Ok(None),
        1 => Ok(Some(parsear_json(coincidencias.into_iter().next().unwrap()))),
        _ => Err(FudError::conflicto(format!(
            "Hay varios expedientes con el número {texto}; capture el número único completo (por ejemplo, 00006174/2026)."
        ))),
    }
}

fn buscar_fud_por_numero_offline(
    conexion: &Connection,
    numero: &str,
) -> Result<Option<Map<String, Value>>, FudError> {
    let texto = numero.trim();
    if texto.is_empty() {
        return Ok(None);
    }
    let buscado = texto.to_lowercase();
    let solo_digitos = buscado.chars().all(|caracter| caracter.is_ascii_digit());
    let partes: Vec<&str> = buscado.split('/').collect();
    let con_anio = partes.len() == 2
        && !partes[0].is_empty()
        && !partes[1].is_empty()
        && partes
            .iter()
            .all(|parte| parte.chars().all(|caracter| caracter.is_ascii_digit()));
    let mut por_expediente = Vec::new();
    for (_, _, fud) in leer_cache_entidad(conexion, "fud")? {
        let unico = objeto_valor_texto(&fud, "unico").unwrap_or_default();
        let unico_limpio = unico.trim().to_lowercase();
        if !unico_limpio.is_empty() && unico_limpio == buscado {
            return Ok(Some(fud));
        }
        if con_anio {
            let segmentos: Vec<&str> = unico_limpio.split('/').collect();
            if segmentos.len() >= 2
                && !segmentos[0].is_empty()
                && segmentos[0].chars().all(|caracter| caracter.is_ascii_digit())
                && segmentos[0].trim_start_matches('0') == partes[0].trim_start_matches('0')
                && segmentos[1] == partes[1]
            {
                por_expediente.push(fud);
                continue;
            }
        }
        if solo_digitos {
            if let Ok(expediente) = buscado.parse::<i64>() {
                if objeto_a_i64(&fud, "expediente") == Some(expediente) {
                    por_expediente.push(fud);
                }
            }
        }
    }
    match por_expediente.len() {
        0 => Ok(None),
        1 => Ok(por_expediente.pop()),
        _ => Err(FudError::conflicto(format!(
            "Hay varios expedientes con el número {texto}; capture el número único completo (por ejemplo, 00006174/2026)."
        ))),
    }
}

async fn crear_fud_desde_designacion(
    conn: &mut PgConnection,
    user_id: i64,
    datos: &Map<String, Value>,
) -> Result<(i64, String), FudError> {
    let victima = datos
        .get("victima")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let cdi = datos
        .get("cdi_nuat_cja_toca")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if victima.is_empty() {
        return Err(FudError::inprocesable(
            "El nombre de la víctima es obligatorio para crear el expediente",
        ));
    }
    if cdi.is_empty() {
        return Err(FudError::inprocesable(
            "Capture CDI / NUAT / CJA / TOCA para validar el expediente",
        ));
    }
    if let Some(unico) = buscar_fud_duplicado_designacion(conn, victima, cdi).await? {
        return Err(FudError::conflicto(format!(
            "Ya existe un expediente en FUDs con el mismo nombre y carpeta de investigación/proceso judicial ({unico})"
        )));
    }
    let ahora = Local::now();
    let year = ahora.year();
    let id = siguiente_id(&mut *conn, "fuds")
        .await
        .map_err(error_datos)?;
    let expediente: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(expediente), 0)::int + 1 FROM fuds WHERE year = $1",
    )
    .bind(year)
    .fetch_one(&mut *conn)
    .await
    .map_err(error_datos)?;
    let unico = format!("{expediente:08}/{year}");
    let duplicado: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM fuds WHERE unico = $1)")
            .bind(&unico)
            .fetch_one(&mut *conn)
            .await
            .map_err(error_datos)?;
    if duplicado {
        return Err(FudError::conflicto(format!(
            "Ya existe un FUD con el número único {unico}"
        )));
    }
    let fecha = datos
        .get("fecha")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| ahora.format("%Y-%m-%d").to_string());
    let texto = |campo: &str| -> Option<String> {
        datos
            .get(campo)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|valor| !valor.is_empty())
            .map(str::to_string)
    };
    let mut fud = Map::new();
    fud.insert("id".into(), json!(id));
    fud.insert("user_id".into(), json!(user_id));
    fud.insert("expediente".into(), json!(expediente));
    fud.insert("year".into(), json!(year));
    fud.insert("unico".into(), json!(unico));
    fud.insert("fecha".into(), json!(fecha));
    fud.insert("status".into(), json!(true));
    fud.insert("flujo_state_id".into(), json!(0));
    fud.insert("nombre_victima".into(), json!(victima));
    fud.insert("carpeta_insti".into(), json!(cdi));
    if let Some(municipio) = texto("municipio") {
        fud.insert("municipio_hechos".into(), json!(municipio));
    }
    if let Some(instancia) = texto("inst_dirige") {
        fud.insert("adscripcion_insti".into(), json!(instancia));
    }
    if let Some(oficio) = texto("num_oficio_autoridad") {
        fud.insert("oficio_insti".into(), json!(oficio));
    }
    truncar_textos_fud(&mut fud);
    let fila = insertar_dinamico(&mut *conn, "fuds", FUD_CREATE, &fud).await?;
    let unico_creado = fila
        .get("unico")
        .and_then(Value::as_str)
        .unwrap_or(&unico)
        .to_string();
    Ok((id, unico_creado))
}

async fn crear_designacion(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:crear")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let numero_expediente = datos
        .get("numero_expediente")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string);
    datos.remove("numero_expediente");
    let user_id = usuario_fud(&pool, sesion).await?;
    let fud_id_existente = datos
        .get("fud_id")
        .and_then(Value::as_i64)
        .filter(|valor| *valor > 0);
    let asesor_candidato = datos
        .get("asesor_id")
        .and_then(Value::as_i64)
        .filter(|valor| *valor > 0)
        .ok_or_else(|| FudError::inprocesable("El asesor es obligatorio"))?;

    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_001).await.map_err(error_datos)?;
    bloquear(&mut tx, 730_003).await.map_err(error_datos)?;
    let (fud_id, fud_creado) = match fud_id_existente {
        Some(fud_id) => {
            let existe_fud: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM fuds WHERE id = $1)")
                    .bind(fud_id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(error_datos)?;
            if !existe_fud {
                return Err(FudError::inprocesable("El FUD seleccionado no existe"));
            }
            (fud_id, None)
        }
        None => {
            if let Some(numero) = numero_expediente.as_deref() {
                let Some(fud) = buscar_fud_por_numero(&mut tx, numero).await? else {
                    return Err(FudError::no_encontrado(format!(
                        "No se encontró un expediente con el número {numero}"
                    )));
                };
                let fud_id = fud
                    .get("id")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| FudError::interno("El expediente encontrado no tiene identificador"))?;
                if let Some(mapa) = fud.as_object() {
                    completar_designacion_desde_fud(&mut datos, mapa);
                }
                (fud_id, None)
            } else {
                let (fud_id, unico) = crear_fud_desde_designacion(&mut tx, user_id, &datos).await?;
                (fud_id, Some(unico))
            }
        }
    };
    let (asesor_id, asesor_nombre) = resolver_asesor(&mut tx, asesor_candidato).await?;
    let id = siguiente_id(&mut tx, "designaciones")
        .await
        .map_err(error_datos)?;
    datos.insert("id".into(), json!(id));
    datos.insert("asesor_id".into(), json!(asesor_id));
    datos.insert("user_id".into(), json!(user_id));
    datos.insert("fud_id".into(), json!(fud_id));
    if datos.get("status").map(Value::is_null).unwrap_or(true) {
        datos.insert("status".into(), json!(true));
    }
    if datos.get("enviado").map(Value::is_null).unwrap_or(true) {
        datos.insert("enviado".into(), json!(false));
    }
    if datos.get("NameFile").map(Value::is_null).unwrap_or(true) {
        datos.insert("NameFile".into(), json!("0"));
    }
    if datos
        .get("servidor_publico_asignado")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        datos.insert("servidor_publico_asignado".into(), json!(asesor_nombre));
    }
    if datos.get("asunto").map(Value::is_null).unwrap_or(true) {
        datos.insert("asunto".into(), json!("AA"));
    }
    let fila = insertar_dinamico(&mut tx, "designaciones", DESIGNACION_CREATE, &datos).await?;
    tx.commit().await.map_err(error_datos)?;
    if let Some(unico) = fud_creado {
        auditar(
            estado,
            sesion,
            "CREAR",
            "fud",
            fud_id,
            json!({ "origen": "designacion", "unico": unico }),
        );
    }
    auditar(
        estado,
        sesion,
        "CREAR",
        "designacion",
        id,
        json!({ "fud_id": fud_id, "asesor_id": asesor_id }),
    );
    Ok(fila)
}

async fn actualizar_designacion(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:editar")?;
    let pool = pool_fud(estado).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let mut tx = pool.begin().await.map_err(error_datos)?;
    if let Some(candidato) = datos.get("asesor_id").and_then(Value::as_i64) {
        let (asesor_id, nombre) = resolver_asesor(&mut tx, candidato).await?;
        datos.insert("asesor_id".into(), json!(asesor_id));
        if datos
            .get("servidor_publico_asignado")
            .map(Value::is_null)
            .unwrap_or(true)
        {
            datos.insert("servidor_publico_asignado".into(), json!(nombre));
        }
    }
    let fila = actualizar_dinamico(&mut tx, "designaciones", DESIGNACION_UPDATE, id, &datos)
        .await?
        .ok_or_else(|| FudError::no_encontrado("Designación no encontrada"))?;
    tx.commit().await.map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "ACTUALIZAR",
        "designacion",
        id,
        json!({}),
    );
    Ok(fila)
}

async fn eliminar_designacion(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:eliminar")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "UPDATE designaciones SET status = false, updated_at = now() WHERE id = $1 \
         RETURNING to_jsonb(designaciones)::text",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let fila = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Designación no encontrada"))?;
    auditar(
        estado,
        sesion,
        "ELIMINAR",
        "designacion",
        id,
        json!({}),
    );
    Ok(fila)
}

// ---------------------------------------------------------------------------
// Registros (tabla BD_)
// ---------------------------------------------------------------------------

async fn asegurar_tabla_registros(pool: &PgPool) -> Result<(), FudError> {
    let existe: bool = sqlx::query_scalar("SELECT to_regclass('\"BD_\"') IS NOT NULL")
        .fetch_one(pool)
        .await
        .map_err(error_datos)?;
    if !existe {
        return Err(FudError::inprocesable(
            "La base FUD no contiene la tabla BD_ (Registro)",
        ));
    }
    Ok(())
}

fn expresion_filtro_columna_registro(columna: &str) -> Option<String> {
    if !REGISTRO_FILTRO_COLUMNAS.contains(&columna) {
        return None;
    }
    Some(match columna {
        "registro" => "CASE WHEN b.\"REGISTRO\" IS NOT NULL AND b.\"REGISTRO\" > 0 \
            THEN lpad(b.\"REGISTRO\"::text, 5, '0') || CASE WHEN COALESCE(b.\"DREGISTRO\", '') = '' \
                THEN '' ELSE '/' || b.\"DREGISTRO\" END ELSE '' END"
            .to_string(),
        "tipodevictima" => "CASE b.\"tipodevictima\" WHEN 1 THEN 'Víctima Directa' \
            WHEN 2 THEN 'Víctima Indirecta' WHEN 3 THEN 'Víctima Potencial' \
            ELSE COALESCE(b.\"tipodevictima\"::text, '') END || ' ' || COALESCE(b.\"tipodevictima\"::text, '')"
            .to_string(),
        otra => format!("COALESCE(b.{}::text, '')", ident(otra)),
    })
}

fn condiciones_columnas_registro(
    filtro: &FiltroRegistros,
    indice_inicial: usize,
) -> (String, Vec<String>) {
    let mut claves: Vec<&String> = filtro.columnas.keys().collect();
    claves.sort();
    let mut sql = String::new();
    let mut valores = Vec::new();
    for clave in claves {
        let Some(expresion) = expresion_filtro_columna_registro(clave) else {
            continue;
        };
        let valor = filtro
            .columnas
            .get(clave)
            .map(|texto| texto.trim())
            .unwrap_or("");
        if valor.is_empty() {
            continue;
        }
        let posicion = indice_inicial + valores.len();
        sql.push_str(&format!(
            " AND translate(lower(COALESCE({expresion}, '')), 'áéíóúüñ', 'aeiouun') ILIKE ${posicion}"
        ));
        valores.push(format!("%{}%", normalizar_busqueda(valor)));
    }
    (sql, valores)
}

async fn listar_registros(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: FiltroRegistros,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:leer")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let (pagina, tamano, offset) = metadatos_registros(&filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref())
        .map(|valor| format!("%{}%", normalizar_busqueda(valor)));
    let busqueda_sql = REGISTRO_BUSQUEDA
        .iter()
        .map(|columna| {
            format!(
                "translate(lower(COALESCE(b.{}::text, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1",
                ident(columna)
            )
        })
        .collect::<Vec<_>>()
        .join(" OR ");
    let info_gob = mensaje_buscar(filtro.info_gob.as_deref()).map(normalizar_busqueda);
    let municipio = mensaje_buscar(filtro.municipio.as_deref()).map(normalizar_busqueda);
    let controlr = filtro.controlr.or(filtro.year);
    let (extra_sql, extra_valores) = condiciones_columnas_registro(&filtro, 11);
    let where_sql = format!(
        "WHERE ($1::text IS NULL OR ({busqueda_sql})) \
         AND ($2::bool IS NULL OR (($2::bool = true AND b.\"REGISTRO\" IS NOT NULL AND b.\"REGISTRO\" > 0) \
              OR ($2::bool = false AND (b.\"REGISTRO\" IS NULL OR b.\"REGISTRO\" = 0)))) \
         AND ($3::int IS NULL OR b.\"CONTROLR\" = $3) \
         AND ($4::int IS NULL OR b.\"tipodevictima\" = $4) \
         AND ($5::text IS NULL OR lower(COALESCE(b.\"sexocol2\", '')) = lower($5::text)) \
         AND ($6::text IS NULL OR translate(lower(COALESCE(b.\"info_gob\"::text, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $6 || '%') \
         AND ($7::text IS NULL OR translate(lower(COALESCE(b.\"MUNICIPIO\"::text, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $7 || '%') \
         AND ($8::bigint IS NULL OR b.\"numeroexpediente\" >= $8) \
         AND ($9::bigint IS NULL OR b.\"numeroexpediente\" <= $9) \
         AND ($10::int IS NULL OR b.\"AnioExpediente\" = $10){extra_sql}"
    );
    let sql_conteo = format!("SELECT count(*)::bigint FROM \"BD_\" b {where_sql}");
    let mut consulta_conteo = sqlx::query_scalar(&sql_conteo);
    consulta_conteo = consulta_conteo
        .bind(buscar.as_deref())
        .bind(filtro.con_registro)
        .bind(controlr)
        .bind(filtro.tipodevictima)
        .bind(filtro.sexo.as_deref())
        .bind(info_gob.as_deref())
        .bind(municipio.as_deref())
        .bind(filtro.numeroexpediente_desde)
        .bind(filtro.numeroexpediente_hasta)
        .bind(filtro.anio_expediente);
    for valor in &extra_valores {
        consulta_conteo = consulta_conteo.bind(valor.as_str());
    }
    let total: i64 = consulta_conteo
        .fetch_one(&pool)
        .await
        .map_err(error_datos)?;
    let posicion_limite = 11 + extra_valores.len();
    let posicion_offset = posicion_limite + 1;
    let sql = format!(
        "SELECT to_jsonb(b)::text FROM \"BD_\" b {where_sql} \
         ORDER BY b.\"id_db\" DESC LIMIT ${posicion_limite} OFFSET ${posicion_offset}"
    );
    let mut consulta = sqlx::query_scalar(&sql);
    consulta = consulta
        .bind(buscar.as_deref())
        .bind(filtro.con_registro)
        .bind(controlr)
        .bind(filtro.tipodevictima)
        .bind(filtro.sexo.as_deref())
        .bind(info_gob.as_deref())
        .bind(municipio.as_deref())
        .bind(filtro.numeroexpediente_desde)
        .bind(filtro.numeroexpediente_hasta)
        .bind(filtro.anio_expediente);
    for valor in &extra_valores {
        consulta = consulta.bind(valor.as_str());
    }
    let filas: Vec<String> = consulta
        .bind(tamano)
        .bind(offset)
        .fetch_all(&pool)
        .await
        .map_err(error_datos)?;
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": filas.into_iter().map(parsear_json).collect::<Vec<_>>(),
    }))
}

async fn exportar_registros(
    estado: &EstadoApp,
    sesion: &Sesion,
    filtro: &FiltroRegistros,
    app: &tauri::AppHandle,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:leer")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let buscar = mensaje_buscar(filtro.buscar.as_deref())
        .map(|valor| format!("%{}%", normalizar_busqueda(valor)));
    let busqueda_sql = REGISTRO_BUSQUEDA
        .iter()
        .map(|columna| {
            format!(
                "translate(lower(COALESCE(b.{}::text, '')), 'áéíóúüñ', 'aeiouun') ILIKE $1",
                ident(columna)
            )
        })
        .collect::<Vec<_>>()
        .join(" OR ");
    let info_gob = mensaje_buscar(filtro.info_gob.as_deref()).map(normalizar_busqueda);
    let municipio = mensaje_buscar(filtro.municipio.as_deref()).map(normalizar_busqueda);
    let controlr = filtro.controlr.or(filtro.year);
    let (extra_sql, extra_valores) = condiciones_columnas_registro(filtro, 11);
    let where_sql = format!(
        "WHERE ($1::text IS NULL OR ({busqueda_sql})) \
         AND ($2::bool IS NULL OR (($2::bool = true AND b.\"REGISTRO\" IS NOT NULL AND b.\"REGISTRO\" > 0) \
              OR ($2::bool = false AND (b.\"REGISTRO\" IS NULL OR b.\"REGISTRO\" = 0)))) \
         AND ($3::int IS NULL OR b.\"CONTROLR\" = $3) \
         AND ($4::int IS NULL OR b.\"tipodevictima\" = $4) \
         AND ($5::text IS NULL OR lower(COALESCE(b.\"sexocol2\", '')) = lower($5::text)) \
         AND ($6::text IS NULL OR translate(lower(COALESCE(b.\"info_gob\"::text, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $6 || '%') \
         AND ($7::text IS NULL OR translate(lower(COALESCE(b.\"MUNICIPIO\"::text, '')), 'áéíóúüñ', 'aeiouun') ILIKE '%' || $7 || '%') \
         AND ($8::bigint IS NULL OR b.\"numeroexpediente\" >= $8) \
         AND ($9::bigint IS NULL OR b.\"numeroexpediente\" <= $9) \
         AND ($10::int IS NULL OR b.\"AnioExpediente\" = $10){extra_sql}"
    );
    let sql = format!(
        "SELECT to_jsonb(b)::text FROM \"BD_\" b {where_sql} ORDER BY b.\"id_db\" DESC"
    );
    let mut consulta = sqlx::query_scalar(&sql);
    consulta = consulta
        .bind(buscar.as_deref())
        .bind(filtro.con_registro)
        .bind(controlr)
        .bind(filtro.tipodevictima)
        .bind(filtro.sexo.as_deref())
        .bind(info_gob.as_deref())
        .bind(municipio.as_deref())
        .bind(filtro.numeroexpediente_desde)
        .bind(filtro.numeroexpediente_hasta)
        .bind(filtro.anio_expediente);
    for valor in &extra_valores {
        consulta = consulta.bind(valor.as_str());
    }
    let filas: Vec<String> = consulta
        .fetch_all(&pool)
        .await
        .map_err(error_datos)?;
    let mut libro = Workbook::new();
    let hoja = libro.add_worksheet();
    hoja.set_name("Registro").map_err(error_excel)?;
    let encabezado = Format::new().set_bold();
    let columnas = [
        "ID",
        "Registro",
        "Folio FUD",
        "Víctima",
        "Control R",
        "Hojas",
        "RENAVI",
        "BANAVIM",
        "CURP",
        "Sexo",
        "Tipo de víctima",
        "Delito",
        "Solicitante",
        "Registro (clave)",
        "Info. gobierno",
        "Dependencia",
        "Sem",
        "Municipio",
        "ID FUD",
        "No. expediente",
        "Año expediente",
        "DH",
        "Edad",
    ];
    for (indice, titulo) in columnas.iter().enumerate() {
        hoja.write_string_with_format(0, indice as u16, *titulo, &encabezado)
            .map_err(error_excel)?;
        hoja.set_column_width(indice as u16, 20)
            .map_err(error_excel)?;
    }
    let total = filas.len();
    for (indice, fila) in filas.into_iter().enumerate() {
        let objeto = parsear_json(fila);
        let Some(mapa) = objeto.as_object() else {
            continue;
        };
        let texto = |clave: &str| -> String {
            objeto_valor_texto(mapa, clave)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let registro = objeto_a_i64(mapa, "REGISTRO").unwrap_or(0);
        let dregistro = texto("DREGISTRO");
        let registro_texto = if registro > 0 {
            if dregistro.is_empty() {
                format!("{registro:05}")
            } else {
                format!("{registro:05}/{dregistro}")
            }
        } else {
            String::new()
        };
        let tipo_victima = match objeto_a_i64(mapa, "tipodevictima") {
            Some(1) => "Víctima Directa",
            Some(2) => "Víctima Indirecta",
            Some(3) => "Víctima Potencial",
            _ => "",
        };
        let valores = [
            texto("id_db"),
            registro_texto,
            texto("FolioFUD"),
            texto("nombrevictima"),
            texto("CONTROLR"),
            texto("HOJAS"),
            texto("RENAVI"),
            texto("CEDAVIM"),
            texto("tt"),
            texto("sexocol2"),
            tipo_victima.to_string(),
            texto("delitovictima"),
            texto("nombredelfamiliar"),
            dregistro,
            texto("info_gob"),
            texto("DEPENDENCIA"),
            texto("sem"),
            texto("MUNICIPIO"),
            texto("id"),
            texto("numeroexpediente"),
            texto("AnioExpediente"),
            texto("DH"),
            texto("EDAD"),
        ];
        let renglon = (indice + 1) as u32;
        for (columna, valor) in valores.iter().enumerate() {
            hoja.write_string(renglon, columna as u16, valor.as_str())
                .map_err(error_excel)?;
        }
    }
    let bytes = libro.save_to_buffer().map_err(error_excel)?;
    let nombre = format!("Registros-{}.xlsx", Local::now().format("%Y%m%d-%H%M%S"));
    let Some(ruta) = crate::guardar_bytes_descarga(app, &nombre, &bytes)
        .await
        .map_err(FudError::interno)?
    else {
        return Ok(json!({ "ok": true, "nombre": nombre, "ruta": "" }));
    };
    auditar(
        estado,
        sesion,
        "EXPORTAR",
        "registro",
        0,
        json!({"archivo": &nombre, "total": total}),
    );
    Ok(json!({
        "ok": true,
        "nombre": nombre,
        "ruta": ruta,
    }))
}

async fn detalle_registro(
    estado: &EstadoApp,
    sesion: &Sesion,
    id_db: i64,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:leer")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "SELECT to_jsonb(b)::text FROM \"BD_\" b WHERE b.\"id_db\" = $1",
    )
    .bind(id_db)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let mut registro = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    let fud_id = registro
        .as_object()
        .and_then(|objeto| objeto_a_i64(objeto, "id"));
    let seguimientos = match fud_id {
        Some(fud_id) => {
            let resultado = sqlx::query_scalar::<_, String>(
                "SELECT COALESCE(jsonb_agg(jsonb_build_object(
                        'id', s.id,
                        'fecha', s.fecha,
                        'tipo', s.tipo,
                        'comentario', s.comentario,
                        'adscrip', s.adscrip,
                        'usuario_nombre', u.name
                    ) ORDER BY s.fecha DESC NULLS LAST, s.id DESC), '[]'::jsonb)::text
                 FROM seguimientos s
                 LEFT JOIN users u ON u.id = s.user_id
                 WHERE s.fud_id = $1",
            )
            .bind(fud_id)
            .fetch_one(&pool)
            .await;
            match resultado {
                Ok(texto) => parsear_json(texto),
                Err(error) => {
                    eprintln!(
                        "[FUD] no se pudieron cargar los seguimientos del registro {id_db}: {error}"
                    );
                    json!([])
                }
            }
        }
        None => json!([]),
    };
    if let Some(objeto) = registro.as_object_mut() {
        objeto.insert("seguimientos".into(), seguimientos);
    }
    Ok(registro)
}

async fn crear_registro(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:crear")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    preparar_datos_registro(&mut datos, sesion, true)?;
    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_005).await.map_err(error_datos)?;
    let id_db = siguiente_id_bd(&mut tx).await.map_err(error_datos)?;
    datos.insert("id_db".into(), json!(id_db));
    let fila = insertar_dinamico(&mut tx, "\"BD_\"", REGISTRO_COLUMNAS, &datos).await?;
    tx.commit().await.map_err(error_datos)?;
    auditar(estado, sesion, "CREAR", "registro", id_db, json!({}));
    Ok(fila)
}

async fn agregar_fud_a_registro(
    estado: &EstadoApp,
    sesion: &Sesion,
    fud_id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    sesion.exigir_modulo_registro("registros:crear")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "SELECT to_jsonb(f)::text FROM fuds f WHERE f.id = $1",
    )
    .bind(fud_id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let fud = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    let mapa = fud
        .as_object()
        .ok_or_else(|| FudError::interno("El FUD consultado no tiene datos válidos"))?;
    let texto = |clave: &str| {
        objeto_valor_texto(mapa, clave)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let curp = texto("curp_victima");
    let folio = texto("unico");
    let nombre_victima = normalizar_espacios_curp(&format!(
        "{} {} {}",
        texto("nombre_victima"),
        texto("apellido1_victima"),
        texto("apellido2_victima")
    ));
    let nombre_solicitante = normalizar_espacios_curp(&format!(
        "{} {} {}",
        texto("nombre_solicitante"),
        texto("apellido1_solicitante"),
        texto("apellido2_solicitante")
    ));
    let tipodevictima = objeto_a_i64(mapa, "tipovictima");
    let edad = objeto_a_i64(mapa, "edad_victima");
    let ahora = Local::now();
    let year = ahora.year();
    let meses = [
        "ENE", "FEB", "MAR", "ABR", "MAY", "JUN", "JUL", "AGO", "SEP", "OCT", "NOV", "DIC",
    ];
    let info_gob = meses[(ahora.month() - 1) as usize];

    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_005).await.map_err(error_datos)?;
    let duplicado: bool = if folio.is_empty() {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM \"BD_\" WHERE \"id\" = $1)")
            .bind(fud_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(error_datos)?
    } else {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM \"BD_\" WHERE \"FolioFUD\" = $1)",
        )
        .bind(&folio)
        .fetch_one(&mut *tx)
        .await
        .map_err(error_datos)?
    };
    if duplicado {
        return Err(FudError::conflicto(
            "El expediente ya está en el registro",
        ));
    }
    let id_db = siguiente_id_bd(&mut tx).await.map_err(error_datos)?;
    let numeroexpediente: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(\"numeroexpediente\"), 0)::bigint + 1 FROM \"BD_\" WHERE \"AnioExpediente\" = $1",
    )
    .bind(year)
    .fetch_one(&mut *tx)
    .await
    .map_err(error_datos)?;

    let mut datos = Map::new();
    datos.insert("id_db".into(), json!(id_db));
    datos.insert("id".into(), json!(fud_id));
    datos.insert("tt".into(), json!(curp));
    datos.insert("FolioFUD".into(), json!(folio));
    datos.insert("nombrevictima".into(), json!(nombre_victima));
    datos.insert("sexocol2".into(), json!(texto("sexo_victima")));
    if let Some(tipo) = tipodevictima {
        datos.insert("tipodevictima".into(), json!(tipo));
    }
    datos.insert(
        "tipvictima".into(),
        json!(if tipodevictima == Some(1) {
            "Víctima Directa"
        } else {
            "Víctima Indirecta"
        }),
    );
    if let Some(edad) = edad {
        datos.insert("EDAD".into(), json!(edad));
    }
    datos.insert("info_gob".into(), json!(info_gob));
    datos.insert("CONTROLR".into(), json!(year));
    datos.insert("AnioExpediente".into(), json!(year));
    datos.insert("numeroexpediente".into(), json!(numeroexpediente));
    datos.insert("DEPENDENCIA".into(), json!("Puebla"));
    datos.insert("nombredelfamiliar".into(), json!(nombre_solicitante));

    let proceso_pj = texto("proceso_pj");
    if !proceso_pj.is_empty() {
        datos.insert("carpetadb".into(), json!(proceso_pj));
        datos.insert("MinisterioPublico".into(), json!(texto("juez_pj")));
        datos.insert("delitovictima".into(), json!(texto("delito_proceso_pj")));
        datos.insert("oficiomp".into(), json!(texto("oficio_pj")));
        datos.insert("fechaoficiomp".into(), json!(texto("fecha_oficio_pj")));
        datos.insert(
            "unidadespecializada".into(),
            json!(texto("adscripcion_proceso_pj")),
        );
    }
    let carpeta_insti = texto("carpeta_insti");
    if !carpeta_insti.is_empty() {
        datos.insert("carpetadb".into(), json!(carpeta_insti));
        datos.insert(
            "MinisterioPublico".into(),
            json!(texto("ministeriopublico_insti")),
        );
        datos.insert("delitovictima".into(), json!(texto("delito_insti")));
        datos.insert("oficiomp".into(), json!(texto("oficio_insti")));
        datos.insert("fechaoficiomp".into(), json!(texto("fecha_insti")));
        datos.insert(
            "unidadespecializada".into(),
            json!(texto("adscripcion_insti")),
        );
    }
    let expediente_dh = texto("expediente_dh");
    if !expediente_dh.is_empty() {
        datos.insert("carpetadb".into(), json!(expediente_dh));
        datos.insert("MinisterioPublico".into(), json!(texto("solicitante_dh")));
        datos.insert("delitovictima".into(), Value::Null);
        datos.insert("oficiomp".into(), json!(texto("oficio_dh")));
        datos.insert(
            "fechaoficiomp".into(),
            json!(texto("fecha_competencia_dh")),
        );
        datos.insert(
            "unidadespecializada".into(),
            json!(texto("organismo_solicitante_dh")),
        );
    }

    let fila = insertar_dinamico(&mut tx, "\"BD_\"", REGISTRO_COLUMNAS, &datos).await?;
    tx.commit().await.map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "CREAR",
        "registro",
        id_db,
        json!({"fud_id": fud_id, "unico": folio}),
    );
    Ok(fila)
}

async fn actualizar_registro(
    estado: &EstadoApp,
    sesion: &Sesion,
    id_db: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:editar")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    preparar_datos_registro(&mut datos, sesion, false)?;
    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_005).await.map_err(error_datos)?;
    let fila = actualizar_registro_bd(&mut tx, id_db, &datos)
        .await?
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    tx.commit().await.map_err(error_datos)?;
    auditar(estado, sesion, "ACTUALIZAR", "registro", id_db, json!({}));
    Ok(fila)
}

fn exigir_admin_eliminar_registro(sesion: &Sesion) -> Result<(), FudError> {
    if !sesion.es_administrador() {
        return Err(FudError::prohibido(
            "Solo el administrador puede eliminar registros",
        ));
    }
    Ok(())
}

async fn eliminar_registro(
    estado: &EstadoApp,
    sesion: &Sesion,
    id_db: i64,
) -> Result<Value, FudError> {
    exigir_admin_eliminar_registro(sesion)?;
    sesion.exigir_modulo_registro("registros:eliminar")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "DELETE FROM \"BD_\" AS t WHERE t.\"id_db\" = $1 RETURNING to_jsonb(t)::text",
    )
    .bind(id_db)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let fila = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    auditar(estado, sesion, "ELIMINAR", "registro", id_db, json!({}));
    Ok(fila)
}

fn grupos_registro(edad: Option<i64>, sexo: Option<&str>) -> String {
    let edad = match edad {
        Some(valor) => valor,
        None => return "-----".to_string(),
    };
    let sexo = sexo.unwrap_or("").trim();
    if sexo.is_empty() {
        return "-----".to_string();
    }
    let hombre = sexo == "Hombre";
    let resultado = if edad < 12 {
        if hombre {
            "niño"
        } else {
            "niña"
        }
    } else if edad < 18 {
        if hombre {
            "adolescente H"
        } else {
            "adolescente M"
        }
    } else if edad < 60 {
        if hombre {
            "adulto H"
        } else {
            "adulto M"
        }
    } else if hombre {
        "3a Edad H"
    } else {
        "3a Edad M"
    };
    resultado.to_string()
}

async fn resumen_registros(estado: &EstadoApp, sesion: &Sesion) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:leer")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let ahora = Local::now();
    let anio = ahora.year();
    let mes = ahora.month() as i64;
    let like_renavi = format!("%{anio}-%");
    let registros: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM \"BD_\" b WHERE b.\"REGISTRO\" IS NOT NULL AND b.\"REGISTRO\" >= 0 AND b.\"CONTROLR\" = $1",
    )
    .bind(anio)
    .fetch_one(&pool)
    .await
    .map_err(error_datos)?;
    let renavi: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM \"BD_\" b WHERE b.\"RENAVI\" LIKE $1",
    )
    .bind(like_renavi.as_str())
    .fetch_one(&pool)
    .await
    .map_err(error_datos)?;
    let banavim: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM \"BD_\" b WHERE b.\"CEDAVIM\" LIKE $1",
    )
    .bind(like_renavi.as_str())
    .fetch_one(&pool)
    .await
    .map_err(error_datos)?;
    let solicitudes: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM \"BD_\" b WHERE b.\"AnioExpediente\" = $1",
    )
    .bind(anio)
    .fetch_one(&pool)
    .await
    .map_err(error_datos)?;
    let meta_registros = 125 * mes;
    let meta_renavi = 115 * mes;
    let meta_banavim = 90 * mes;
    let meta_solicitudes = 130 * mes;
    Ok(json!({
        "anio": anio,
        "mes": mes,
        "elementos": [
            {"clave": "registros", "titulo": anio.to_string(), "valor": registros, "meta": meta_registros},
            {"clave": "renavi", "titulo": "RENAVI", "valor": renavi, "meta": meta_renavi},
            {"clave": "banavim", "titulo": "BANAVIM", "valor": banavim, "meta": meta_banavim},
            {"clave": "solicitudes", "titulo": "SOLICITUDES", "valor": solicitudes, "meta": meta_solicitudes}
        ]
    }))
}

async fn generar_registro(
    estado: &EstadoApp,
    sesion: &Sesion,
    id_db: i64,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:editar")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let mut tx = pool.begin().await.map_err(error_datos)?;
    bloquear(&mut tx, 730_006).await.map_err(error_datos)?;
    let fila: Option<String> = sqlx::query_scalar(
        "SELECT to_jsonb(b)::text FROM \"BD_\" b WHERE b.\"id_db\" = $1 FOR UPDATE",
    )
    .bind(id_db)
    .fetch_optional(&mut *tx)
    .await
    .map_err(error_datos)?;
    let objeto = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    let texto = |clave: &str| -> String {
        match objeto.get(clave) {
            Some(Value::String(valor)) => valor.trim().to_string(),
            Some(Value::Number(valor)) => valor.to_string(),
            _ => String::new(),
        }
    };
    let registro_actual = objeto.get("REGISTRO").and_then(Value::as_i64).unwrap_or(0);
    if !texto("memodireccion").is_empty()
        || !texto("oficio_reg").is_empty()
        || registro_actual != 0
    {
        return Err(FudError::conflicto(
            "El expediente ya tiene un Registro, Memo y Oficio generados. No se puede generar nuevamente.",
        ));
    }
    let tt = texto("tt");
    let nombrevictima = texto("nombrevictima");
    let mut registro_final = objeto.get("REGISTRO").and_then(Value::as_i64);
    let mut dregistro_final = objeto
        .get("DREGISTRO")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let mut copio = false;
    if !tt.is_empty() {
        if let Some(fila_copia) = sqlx::query(
            "SELECT b.\"REGISTRO\", b.\"DREGISTRO\" FROM \"BD_\" b WHERE b.\"tt\" = $1 AND b.\"REGISTRO\" IS NOT NULL LIMIT 1",
        )
        .bind(&tt)
        .fetch_optional(&mut *tx)
        .await
        .map_err(error_datos)?
        {
            registro_final = fila_copia.try_get("REGISTRO").map_err(error_datos)?;
            dregistro_final = fila_copia.try_get("DREGISTRO").map_err(error_datos)?;
            copio = true;
        }
    }
    let tt_mayus = tt.to_uppercase();
    if !copio
        && !nombrevictima.is_empty()
        && (tt_mayus.contains("XEXX010101MNEXXX")
            || tt_mayus.contains("XEXX010101HNEXXX"))
    {
        if let Some(fila_copia) = sqlx::query(
            "SELECT b.\"REGISTRO\", b.\"DREGISTRO\" FROM \"BD_\" b WHERE b.\"nombrevictima\" = $1 AND b.\"REGISTRO\" IS NOT NULL LIMIT 1",
        )
        .bind(&nombrevictima)
        .fetch_optional(&mut *tx)
        .await
        .map_err(error_datos)?
        {
            registro_final = fila_copia.try_get("REGISTRO").map_err(error_datos)?;
            dregistro_final = fila_copia.try_get("DREGISTRO").map_err(error_datos)?;
        }
    }
    let destinatario_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM destinatarios WHERE area_departamento = 'DAIV' ORDER BY id LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(error_datos)?;
    let destinatario_id = destinatario_id.ok_or_else(|| {
        FudError::inprocesable("No existe un destinatario configurado para el área DAIV.")
    })?;
    let usuario_id = usuario_fud_conn(&mut tx, sesion).await?;
    let usuario = sqlx::query("SELECT name, adscripcion FROM users WHERE id = $1")
        .bind(usuario_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(error_datos)?;
    let realizo: String = usuario.try_get("name").map_err(error_datos)?;
    let adscrip: i32 = usuario.try_get("adscripcion").map_err(error_datos)?;
    let ahora = Local::now();
    let anio = ahora.year();
    let anio_txt = anio.to_string();
    let fecha_txt = ahora.format("%Y-%m-%d").to_string();
    let fecha_reg = ahora.format("%d/%m/%Y").to_string();
    let asunto = format!("Registro de víctima: {nombrevictima}");
    let max_memo: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(CAST(numero_memo AS INTEGER)), 0)::bigint FROM memos WHERE year = $1 AND numero_memo IS NOT NULL",
    )
    .bind(&anio_txt)
    .fetch_one(&mut *tx)
    .await
    .map_err(error_datos)?;
    let numero_memo = max_memo + 1;
    let numero_memo_txt = numero_memo.to_string();
    let memo_id: i64 = sqlx::query_scalar(
        "INSERT INTO memos (numero_memo, year, asunto, realizo, comentario, fecha, status, pros, tamano_hoja, user_id, adscrip, ubicacion, nomenclatura_id, created_at, updated_at) VALUES ($1, $2, $3, $4, '', $5::date, true, 'Pendientes_de_Firma', 'Carta', $6, $7, 'Expediente de Registro', NULL, NOW(), NOW()) RETURNING id",
    )
    .bind(&numero_memo_txt)
    .bind(&anio_txt)
    .bind(&asunto)
    .bind(&realizo)
    .bind(&fecha_txt)
    .bind(usuario_id)
    .bind(adscrip)
    .fetch_one(&mut *tx)
    .await
    .map_err(error_datos)?;
    sqlx::query(
        "INSERT INTO destinatario_memo (memo_id, destinatario_id, created_at, updated_at) VALUES ($1, $2, NOW(), NOW())",
    )
    .bind(memo_id)
    .bind(destinatario_id)
    .execute(&mut *tx)
    .await
    .map_err(error_datos)?;
    let max_oficio: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(CAST(numero_oficio AS INTEGER)), 0)::bigint FROM oficios WHERE year = $1 AND numero_oficio IS NOT NULL",
    )
    .bind(&anio_txt)
    .fetch_one(&mut *tx)
    .await
    .map_err(error_datos)?;
    let numero_oficio = max_oficio + 1;
    let numero_oficio_txt = numero_oficio.to_string();
    let oficio_id: i64 = sqlx::query_scalar(
        "INSERT INTO oficios (numero_oficio, year, asunto, realizo, comentario, fecha, status, destinatario_id, user_id, adscrip, nomenclatura_id, created_at, updated_at) VALUES ($1, $2, $3, $4, '', $5::date, true, $6, $7, $8, NULL, NOW(), NOW()) RETURNING id",
    )
    .bind(&numero_oficio_txt)
    .bind(&anio_txt)
    .bind(&asunto)
    .bind(&realizo)
    .bind(&fecha_txt)
    .bind(destinatario_id)
    .bind(usuario_id)
    .bind(adscrip)
    .fetch_one(&mut *tx)
    .await
    .map_err(error_datos)?;
    let memodireccion = format!("CEEAVI/DREV/{:05}/{}", numero_memo, anio);
    let oficio_reg = format!("CEEAVIPUE/DREV/{:05}/{}", numero_oficio, anio);
    let grupos_e = grupos_registro(
        objeto.get("EDAD").and_then(Value::as_i64),
        objeto.get("sexocol2").and_then(Value::as_str),
    );
    sqlx::query(
        "UPDATE \"BD_\" SET \"REGISTRO\" = $1, \"DREGISTRO\" = $2, \"memodireccion\" = $3, \"oficio_reg\" = $4, \"FECHAREGISTRO\" = $5, \"grupos_e\" = $6, \"CONTROLR\" = $7 WHERE \"id_db\" = $8",
    )
    .bind(registro_final)
    .bind(dregistro_final.as_deref())
    .bind(&memodireccion)
    .bind(&oficio_reg)
    .bind(&fecha_reg)
    .bind(&grupos_e)
    .bind(anio)
    .bind(id_db)
    .execute(&mut *tx)
    .await
    .map_err(error_datos)?;
    tx.commit().await.map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "GENERAR_REGISTRO",
        "registro",
        id_db,
        json!({"memo": numero_memo, "oficio": numero_oficio}),
    );
    Ok(json!({
        "id_db": id_db,
        "memo": {"id": memo_id, "numero": numero_memo_txt.clone(), "folio": memodireccion.clone()},
        "oficio": {"id": oficio_id, "numero": numero_oficio_txt.clone(), "folio": oficio_reg.clone()},
        "memodireccion": memodireccion,
        "oficio_reg": oficio_reg,
        "FECHAREGISTRO": fecha_reg,
        "grupos_e": grupos_e,
        "CONTROLR": anio,
        "REGISTRO": registro_final,
        "DREGISTRO": dregistro_final
    }))
}

// ---------------------------------------------------------------------------
// Configuración de la base FUD (solo administrador), guardada en SQLCipher
// ---------------------------------------------------------------------------

fn region_s3_por_omision() -> String {
    "us-east-1".to_string()
}

fn path_style_por_omision() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfigFud {
    host: String,
    port: i32,
    database: String,
    usuario: String,
    password: String,
    ssl_mode: String,
    activo: bool,
    s3_endpoint: String,
    s3_bucket: String,
    s3_access_key: String,
    s3_secret_key: String,
    s3_region: String,
    s3_path_style: bool,
    s3_activo: bool,
}

#[derive(Deserialize)]
struct ConfigFudEntrada {
    #[serde(default)]
    host: String,
    #[serde(default)]
    port: i32,
    #[serde(default)]
    database: String,
    #[serde(default)]
    usuario: String,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    ssl_mode: String,
    #[serde(default)]
    activo: bool,
    #[serde(default)]
    s3_endpoint: String,
    #[serde(default)]
    s3_bucket: String,
    #[serde(default)]
    s3_access_key: String,
    /// Si se omite, es nulo o viene vacío se conserva el secreto guardado.
    #[serde(default)]
    s3_secret_key: Option<String>,
    #[serde(default = "region_s3_por_omision")]
    s3_region: String,
    #[serde(default = "path_style_por_omision")]
    s3_path_style: bool,
    #[serde(default)]
    s3_activo: bool,
}

fn leer_configuracion_fud(estado: &EstadoApp) -> Result<ConfigFud, FudError> {
    let conexion = abrir(estado).map_err(|error| {
        FudError::interno(format!("No se pudo abrir la base local: {error}"))
    })?;
    conexion
        .query_row(
            "SELECT host, port, \"database\", usuario, password, ssl_mode, activo, \
                    s3_endpoint, s3_bucket, s3_access_key, s3_secret_key, s3_region, \
                    s3_path_style, s3_activo \
             FROM configuracion_fud WHERE id = 1",
            [],
            |fila| {
                let activo: i64 = fila.get(6)?;
                let path_style: i64 = fila.get(12)?;
                let s3_activo: i64 = fila.get(13)?;
                Ok(ConfigFud {
                    host: fila.get(0)?,
                    port: fila.get(1)?,
                    database: fila.get(2)?,
                    usuario: fila.get(3)?,
                    password: fila.get(4)?,
                    ssl_mode: fila.get(5)?,
                    activo: activo != 0,
                    s3_endpoint: fila.get(7)?,
                    s3_bucket: fila.get(8)?,
                    s3_access_key: fila.get(9)?,
                    s3_secret_key: fila.get(10)?,
                    s3_region: fila.get(11)?,
                    s3_path_style: path_style != 0,
                    s3_activo: s3_activo != 0,
                })
            },
        )
        .map_err(|error| {
            FudError::interno(format!("No se pudo leer la configuración FUD local: {error}"))
        })
}

fn guardar_configuracion_local(estado: &EstadoApp, config: &ConfigFud) -> Result<(), FudError> {
    let conexion = abrir(estado).map_err(|error| {
        FudError::interno(format!("No se pudo abrir la base local: {error}"))
    })?;
    conexion
        .execute(
            "INSERT INTO configuracion_fud \
                (id, host, port, \"database\", usuario, password, ssl_mode, activo, \
                 s3_endpoint, s3_bucket, s3_access_key, s3_secret_key, s3_region, \
                 s3_path_style, s3_activo, actualizado_en) \
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, \
                     strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) \
             ON CONFLICT(id) DO UPDATE SET \
                host = excluded.host, port = excluded.port, \"database\" = excluded.\"database\", \
                usuario = excluded.usuario, password = excluded.password, \
                ssl_mode = excluded.ssl_mode, activo = excluded.activo, \
                s3_endpoint = excluded.s3_endpoint, s3_bucket = excluded.s3_bucket, \
                s3_access_key = excluded.s3_access_key, s3_secret_key = excluded.s3_secret_key, \
                s3_region = excluded.s3_region, s3_path_style = excluded.s3_path_style, \
                s3_activo = excluded.s3_activo, actualizado_en = excluded.actualizado_en",
            params![
                &config.host,
                config.port,
                &config.database,
                &config.usuario,
                &config.password,
                &config.ssl_mode,
                if config.activo { 1_i64 } else { 0_i64 },
                &config.s3_endpoint,
                &config.s3_bucket,
                &config.s3_access_key,
                &config.s3_secret_key,
                &config.s3_region,
                if config.s3_path_style { 1_i64 } else { 0_i64 },
                if config.s3_activo { 1_i64 } else { 0_i64 },
            ],
        )
        .map_err(|error| {
            FudError::interno(format!("No se pudo guardar la configuración FUD local: {error}"))
        })?;
    Ok(())
}

fn exigir_admin_fud(sesion: &Sesion) -> Result<(), FudError> {
    sesion.exigir("admin:integraciones")?;
    if !sesion.es_administrador() {
        return Err(FudError::prohibido(
            "Solo el administrador puede configurar la base de datos FUD",
        ));
    }
    Ok(())
}

fn construir_url_fud(config: &ConfigFud) -> Result<String, FudError> {
    let host = config.host.trim();
    let database = config.database.trim();
    let usuario = config.usuario.trim();
    if host.is_empty()
        || host
            .chars()
            .any(|caracter| caracter.is_whitespace() || caracter == '/')
        || host.chars().count() > 255
    {
        return Err(FudError::inprocesable(
            "El host de la base FUD es obligatorio y no debe contener espacios ni diagonales",
        ));
    }
    if !(1..=65_535).contains(&config.port) {
        return Err(FudError::inprocesable(
            "El puerto de la base FUD debe estar entre 1 y 65535",
        ));
    }
    if database.is_empty()
        || database
            .chars()
            .any(|caracter| caracter.is_whitespace() || caracter == '/')
        || usuario.is_empty()
    {
        return Err(FudError::inprocesable(
            "La base de datos y el usuario FUD son obligatorios",
        ));
    }
    let mut url = url::Url::parse("postgres://localhost")
        .map_err(|_| FudError::interno("No se pudo construir la URL de la base FUD"))?;
    url.set_host(Some(host))
        .map_err(|_| FudError::inprocesable("El host de la base FUD no es válido"))?;
    url.set_port(Some(config.port as u16))
        .map_err(|_| FudError::inprocesable("El puerto de la base FUD no es válido"))?;
    url.set_username(usuario)
        .map_err(|_| FudError::inprocesable("El usuario de la base FUD no es válido"))?;
    if config.password.is_empty() {
        let _ = url.set_password(None);
    } else {
        url.set_password(Some(&config.password))
            .map_err(|_| FudError::inprocesable("La contraseña de la base FUD no es válida"))?;
    }
    url.set_path(&format!("/{database}"));
    url.query_pairs_mut().append_pair("sslmode", &config.ssl_mode);
    Ok(url.to_string())
}

const TIMEOUT_CONEXION_FUD: Duration = if cfg!(test) {
    Duration::from_millis(700)
} else {
    Duration::from_secs(5)
};

async fn conectar_url_fud(url: &str) -> Result<PgPool, FudError> {
    let opciones = PgConnectOptions::from_str(url).map_err(|error| {
        FudError::inprocesable(format!("Cadena de conexión FUD inválida: {error}"))
    })?;
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(TIMEOUT_CONEXION_FUD)
        .connect_with(opciones)
        .await
        .map_err(|error| {
            if es_error_conexion_sqlx(&error) {
                FudError::sin_conexion(format!("No se pudo conectar a la base FUD: {error}"))
            } else {
                FudError::inprocesable(format!("No se pudo conectar a la base FUD: {error}"))
            }
        })?;
    for tabla in ["fuds", "designaciones", "asesores", "documentos"] {
        sqlx::query(&format!("SELECT 1 FROM {tabla} LIMIT 1"))
            .execute(&pool)
            .await
            .map_err(|error| {
                if es_error_conexion_sqlx(&error) {
                    FudError::sin_conexion(format!(
                        "No se pudo conectar a la base FUD: {error}"
                    ))
                } else {
                    FudError::inprocesable(format!(
                        "La base FUD conectada no contiene la tabla requerida {tabla}: {error}"
                    ))
                }
            })?;
    }
    if let Err(error) = sqlx::query(
        "ALTER TABLE designaciones ADD COLUMN IF NOT EXISTS fecha_oficio TEXT",
    )
    .execute(&pool)
    .await
    {
        eprintln!("[FUD] no se pudo asegurar la columna fecha_oficio en designaciones: {error}");
    }
    Ok(pool)
}

async fn conectar_configuracion_fud(config: &ConfigFud) -> Result<PgPool, FudError> {
    let url = construir_url_fud(config)?;
    conectar_url_fud(&url).await
}

fn secreto_s3_efectivo(entrada: Option<String>, existente: &str) -> String {
    match entrada {
        Some(valor) if !valor.trim().is_empty() => valor,
        _ => existente.to_string(),
    }
}

fn normalizar_region_s3(valor: &str) -> String {
    let region = valor.trim().to_ascii_lowercase();
    if region.is_empty() {
        region_s3_por_omision()
    } else {
        region
    }
}

fn validar_s3(config: &ConfigFud, exigir_completa: bool) -> Result<(), FudError> {
    let endpoint = config.s3_endpoint.trim();
    if endpoint.is_empty() {
        if exigir_completa {
            return Err(FudError::inprocesable(
                "El endpoint de RustFS (S3) es obligatorio",
            ));
        }
    } else {
        if endpoint.chars().count() > 500
            || endpoint
                .chars()
                .any(|caracter| caracter.is_whitespace() || caracter.is_control())
        {
            return Err(FudError::inprocesable(
                "El endpoint de RustFS (S3) no es válido",
            ));
        }
        let url = url::Url::parse(endpoint).map_err(|_| {
            FudError::inprocesable("El endpoint de RustFS (S3) no es una URL válida")
        })?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().map(str::is_empty).unwrap_or(true)
        {
            return Err(FudError::inprocesable(
                "El endpoint de RustFS (S3) debe ser una URL http o https con host",
            ));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(FudError::inprocesable(
                "El endpoint de RustFS (S3) no debe incluir credenciales",
            ));
        }
    }
    let bucket = config.s3_bucket.trim();
    if bucket.is_empty() {
        if exigir_completa {
            return Err(FudError::inprocesable(
                "El bucket de RustFS (S3) es obligatorio",
            ));
        }
    } else if bucket.chars().count() > 255
        || bucket
            .chars()
            .any(|caracter| caracter.is_whitespace() || caracter == '/')
    {
        return Err(FudError::inprocesable(
            "El bucket de RustFS (S3) no es válido",
        ));
    }
    let access_key = config.s3_access_key.trim();
    if access_key.is_empty() {
        if exigir_completa {
            return Err(FudError::inprocesable(
                "La clave de acceso de RustFS (S3) es obligatoria",
            ));
        }
    } else if access_key.chars().count() > 512 {
        return Err(FudError::inprocesable(
            "La clave de acceso de RustFS (S3) no es válida",
        ));
    }
    if config.s3_secret_key.trim().is_empty() && exigir_completa {
        return Err(FudError::inprocesable(
            "La clave secreta de RustFS (S3) es obligatoria",
        ));
    }
    if config.s3_region.is_empty()
        || config.s3_region.chars().count() > 64
        || !config
            .s3_region
            .chars()
            .all(|caracter| caracter.is_ascii_alphanumeric() || caracter == '-')
    {
        return Err(FudError::inprocesable(
            "La región de RustFS (S3) no es válida",
        ));
    }
    Ok(())
}

fn normalizar_configuracion_fud(
    entrada: ConfigFudEntrada,
    password_existente: &str,
    s3_secret_existente: &str,
) -> Result<ConfigFud, FudError> {
    let host = entrada.host.trim().to_string();
    let database = entrada.database.trim().to_string();
    let usuario = entrada.usuario.trim().to_string();
    let ssl_mode = entrada.ssl_mode.trim().to_ascii_lowercase();
    if !matches!(
        ssl_mode.as_str(),
        "disable" | "prefer" | "require" | "verify-ca" | "verify-full"
    ) {
        return Err(FudError::inprocesable(
            "El modo SSL debe ser disable, prefer, require, verify-ca o verify-full",
        ));
    }
    let password = match entrada.password {
        Some(valor) => valor,
        None => password_existente.to_string(),
    };
    let config = ConfigFud {
        host,
        port: entrada.port,
        database,
        usuario,
        password,
        ssl_mode,
        activo: entrada.activo,
        s3_endpoint: entrada.s3_endpoint.trim().to_string(),
        s3_bucket: entrada.s3_bucket.trim().to_string(),
        s3_access_key: entrada.s3_access_key.trim().to_string(),
        s3_secret_key: secreto_s3_efectivo(entrada.s3_secret_key, s3_secret_existente),
        s3_region: normalizar_region_s3(&entrada.s3_region),
        s3_path_style: entrada.s3_path_style,
        s3_activo: entrada.s3_activo,
    };
    // Valida host, puerto, base, usuario y, si está activo, RustFS antes de tocar la base.
    construir_url_fud(&config)?;
    validar_s3(&config, config.s3_activo)?;
    Ok(config)
}

/// Normaliza SÓLO la sección S3 para probar la conexión antes de activar o
/// guardar; conserva los datos PostgreSQL ya guardados y el secreto previo si
/// la petición no trae uno nuevo.
fn normalizar_configuracion_s3(
    entrada: ConfigFudEntrada,
    actual: &ConfigFud,
) -> Result<ConfigFud, FudError> {
    let mut config = actual.clone();
    config.s3_endpoint = entrada.s3_endpoint.trim().to_string();
    config.s3_bucket = entrada.s3_bucket.trim().to_string();
    config.s3_access_key = entrada.s3_access_key.trim().to_string();
    config.s3_secret_key = secreto_s3_efectivo(entrada.s3_secret_key, &actual.s3_secret_key);
    config.s3_region = normalizar_region_s3(&entrada.s3_region);
    config.s3_path_style = entrada.s3_path_style;
    config.s3_activo = entrada.s3_activo;
    validar_s3(&config, true)?;
    Ok(config)
}

fn configuracion_fud_json(config: &ConfigFud, conectado: bool, origen: &str) -> Value {
    json!({
        "host": config.host,
        "port": config.port,
        "database": config.database,
        "usuario": config.usuario,
        "ssl_mode": config.ssl_mode,
        "activo": config.activo,
        "password_configurado": !config.password.is_empty(),
        "conectado": conectado,
        "origen": origen,
        "s3_endpoint": config.s3_endpoint,
        "s3_bucket": config.s3_bucket,
        "s3_access_key": config.s3_access_key,
        "s3_region": config.s3_region,
        "s3_path_style": config.s3_path_style,
        "s3_activo": config.s3_activo,
        "s3_secret_configurado": !config.s3_secret_key.trim().is_empty(),
    })
}

fn origen_fud(config: &ConfigFud, conectado: bool) -> &'static str {
    if conectado && config.activo {
        "configuracion"
    } else {
        "ninguno"
    }
}

async fn obtener_configuracion_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
) -> Result<Value, FudError> {
    exigir_admin_fud(sesion)?;
    let config = leer_configuracion_fud(estado)?;
    let mut conectado = false;
    if let Some(pool) = estado.fud_db.read().await.clone() {
        if sqlx::query("SELECT 1").execute(&pool).await.is_ok() {
            conectado = true;
        } else {
            // El pool guardado quedó obsoleto: se descarta para no reportar una conexión falsa.
            reemplazar_pool(estado, None).await;
        }
    }
    if !conectado && config.activo {
        match conectar_configuracion_fud(&config).await {
            Ok(pool) => {
                let mut guardia = estado.fud_db.write().await;
                if guardia.is_none() {
                    *guardia = Some(pool);
                }
                conectado = true;
            }
            Err(error) => {
                eprintln!(
                    "[FUD] configuración activa pero sin conexión: {}",
                    error.mensaje
                );
                conectado = false;
            }
        }
    }
    let origen = origen_fud(&config, conectado);
    Ok(configuracion_fud_json(&config, conectado, origen))
}

async fn probar_configuracion_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    exigir_admin_fud(sesion)?;
    let entrada = cuerpo_config(cuerpo)?;
    let actual = leer_configuracion_fud(estado)?;
    let config = normalizar_configuracion_fud(entrada, &actual.password, &actual.s3_secret_key)?;
    let pool = conectar_configuracion_fud(&config).await?;
    pool.close().await;
    Ok(json!({
        "ok": true,
        "mensaje": "Conexión correcta con la base de datos FUD",
    }))
}

async fn probar_configuracion_s3(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    exigir_admin_fud(sesion)?;
    let entrada = cuerpo_config(cuerpo)?;
    let actual = leer_configuracion_fud(estado)?;
    let config = normalizar_configuracion_s3(entrada, &actual)?;
    probar_s3(&config).await?;
    Ok(json!({
        "ok": true,
        "mensaje": "Conexión con RustFS (S3) correcta",
    }))
}

async fn guardar_configuracion_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    exigir_admin_fud(sesion)?;
    let entrada = cuerpo_config(cuerpo)?;
    let actual = leer_configuracion_fud(estado)?;
    let config = normalizar_configuracion_fud(entrada, &actual.password, &actual.s3_secret_key)?;
    if config.s3_activo {
        probar_s3(&config).await?;
    }
    let nuevo_pool = if config.activo {
        Some(conectar_configuracion_fud(&config).await?)
    } else {
        None
    };
    let conectado = nuevo_pool.is_some();

    guardar_configuracion_local(estado, &config)?;
    reemplazar_pool(estado, nuevo_pool).await;

    auditar(
        estado,
        sesion,
        "ACTUALIZAR",
        "configuracion_fud",
        1,
        json!({
            "host": config.host,
            "port": config.port,
            "database": config.database,
            "usuario": config.usuario,
            "ssl_mode": config.ssl_mode,
            "activo": config.activo,
            "s3_endpoint": config.s3_endpoint,
            "s3_bucket": config.s3_bucket,
            "s3_access_key": config.s3_access_key,
            "s3_region": config.s3_region,
            "s3_path_style": config.s3_path_style,
            "s3_activo": config.s3_activo,
        }),
    );

    let origen = origen_fud(&config, conectado);
    Ok(configuracion_fud_json(&config, conectado, origen))
}

// ---------------------------------------------------------------------------
// Cliente S3 mínimo (RustFS / MinIO) con AWS Signature Version 4
// ---------------------------------------------------------------------------

const S3_ALGORITMO: &str = "AWS4-HMAC-SHA256";
const S3_SERVICIO: &str = "s3";
const S3_TIMEOUT_PRUEBA: Duration = Duration::from_secs(10);
const S3_TIMEOUT_OBJETOS: Duration = Duration::from_secs(30);

fn s3_percent_encode(texto: &str, conservar_diagonal: bool) -> String {
    let mut salida = String::with_capacity(texto.len());
    for byte in texto.as_bytes() {
        let permitido = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~')
            || (conservar_diagonal && *byte == b'/');
        if permitido {
            salida.push(*byte as char);
        } else {
            salida.push_str(&format!("%{:02X}", byte));
        }
    }
    salida
}

struct ObjetivoS3 {
    url: String,
    host: String,
    ruta_canonica: String,
    consulta_canonica: String,
}

fn s3_objetivo(
    config: &ConfigFud,
    clave: Option<&str>,
    consulta: &[(&str, &str)],
) -> Result<ObjetivoS3, FudError> {
    let endpoint = url::Url::parse(config.s3_endpoint.trim()).map_err(|_| {
        FudError::inprocesable("El endpoint de RustFS (S3) no es una URL válida")
    })?;
    let esquema = endpoint.scheme();
    if !matches!(esquema, "http" | "https") {
        return Err(FudError::inprocesable(
            "El endpoint de RustFS (S3) debe ser una URL http o https con host",
        ));
    }
    let host_base = endpoint.host_str().filter(|valor| !valor.is_empty()).ok_or_else(|| {
        FudError::inprocesable("El endpoint de RustFS (S3) debe ser una URL http o https con host")
    })?;
    let puerto = endpoint.port();
    let base_path = endpoint.path().trim_end_matches('/').to_string();
    let bucket = config.s3_bucket.trim();
    let bucket_codificado = s3_percent_encode(bucket, false);
    let autoridad_base = match puerto {
        Some(puerto) => format!("{host_base}:{puerto}"),
        None => host_base.to_string(),
    };
    let (host, ruta_canonica) = if config.s3_path_style {
        let ruta = match clave {
            Some(clave) => {
                let clave_codificada = s3_percent_encode(clave.trim_start_matches('/'), true);
                format!("{base_path}/{bucket_codificado}/{clave_codificada}")
            }
            None => format!("{base_path}/{bucket_codificado}"),
        };
        (autoridad_base, ruta)
    } else {
        let host_virtual = match puerto {
            Some(puerto) => format!("{bucket}.{host_base}:{puerto}"),
            None => format!("{bucket}.{host_base}"),
        };
        let ruta = match clave {
            Some(clave) => {
                let clave_codificada = s3_percent_encode(clave.trim_start_matches('/'), true);
                format!("{base_path}/{clave_codificada}")
            }
            None => format!("{base_path}/"),
        };
        (host_virtual, ruta)
    };
    let mut pares: Vec<(String, String)> = consulta
        .iter()
        .map(|(nombre, valor)| {
            (
                s3_percent_encode(nombre, false),
                s3_percent_encode(valor, false),
            )
        })
        .collect();
    pares.sort();
    let consulta_canonica = pares
        .iter()
        .map(|(nombre, valor)| format!("{nombre}={valor}"))
        .collect::<Vec<_>>()
        .join("&");
    let url = if consulta_canonica.is_empty() {
        format!("{esquema}://{host}{ruta_canonica}")
    } else {
        format!("{esquema}://{host}{ruta_canonica}?{consulta_canonica}")
    };
    Ok(ObjetivoS3 {
        url,
        host,
        ruta_canonica,
        consulta_canonica,
    })
}

fn s3_url_bucket(config: &ConfigFud, consulta: &[(&str, &str)]) -> Result<ObjetivoS3, FudError> {
    s3_objetivo(config, None, consulta)
}

fn s3_url_objeto(config: &ConfigFud, clave: &str) -> Result<ObjetivoS3, FudError> {
    s3_objetivo(config, Some(clave), &[])
}

fn s3_hmac_sha256(clave: &[u8], datos: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(clave)
        .expect("HMAC-SHA256 acepta claves de cualquier longitud");
    mac.update(datos);
    mac.finalize().into_bytes().to_vec()
}

fn s3_hash_hex(datos: &[u8]) -> String {
    hex::encode(Sha256::digest(datos))
}

fn s3_derivar_clave(secreto: &str, fecha: &str, region: &str, servicio: &str) -> Vec<u8> {
    let k_fecha = s3_hmac_sha256(format!("AWS4{secreto}").as_bytes(), fecha.as_bytes());
    let k_region = s3_hmac_sha256(&k_fecha, region.as_bytes());
    let k_servicio = s3_hmac_sha256(&k_region, servicio.as_bytes());
    s3_hmac_sha256(&k_servicio, b"aws4_request")
}

fn s3_canonical_request(
    metodo: &str,
    ruta_canonica: &str,
    consulta_canonica: &str,
    encabezados: &[(String, String)],
    payload_hash: &str,
) -> (String, String) {
    let mut ordenados: Vec<(String, String)> = encabezados
        .iter()
        .map(|(nombre, valor)| {
            (
                nombre.trim().to_ascii_lowercase(),
                valor.trim().to_string(),
            )
        })
        .collect();
    ordenados.sort_by(|a, b| a.0.cmp(&b.0));
    let firmados = ordenados
        .iter()
        .map(|(nombre, _)| nombre.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let lineas = ordenados
        .iter()
        .map(|(nombre, valor)| format!("{nombre}:{valor}\n"))
        .collect::<String>();
    let canonico = format!(
        "{metodo}\n{ruta_canonica}\n{consulta_canonica}\n{lineas}\n{firmados}\n{payload_hash}"
    );
    (canonico, firmados)
}

fn s3_string_to_sign(amz_date: &str, region: &str, canonical_request: &str) -> (String, String) {
    let fecha = amz_date.get(..8).unwrap_or(amz_date);
    let scope = format!("{fecha}/{region}/{S3_SERVICIO}/aws4_request");
    let hash = s3_hash_hex(canonical_request.as_bytes());
    let string_to_sign = format!("{S3_ALGORITMO}\n{amz_date}\n{scope}\n{hash}");
    (string_to_sign, scope)
}

fn s3_authorization(
    access_key: &str,
    secret_key: &str,
    region: &str,
    amz_date: &str,
    signed_headers: &str,
    canonical_request: &str,
) -> String {
    let (string_to_sign, scope) = s3_string_to_sign(amz_date, region, canonical_request);
    let fecha = amz_date.get(..8).unwrap_or(amz_date);
    let clave = s3_derivar_clave(secret_key, fecha, region, S3_SERVICIO);
    let firma = hex::encode(s3_hmac_sha256(&clave, string_to_sign.as_bytes()));
    format!(
        "{S3_ALGORITMO} Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={firma}"
    )
}

fn s3_firmar_solicitud(
    config: &ConfigFud,
    metodo: &str,
    objetivo: &ObjetivoS3,
    payload: &[u8],
    content_type: Option<&str>,
    amz_date: &str,
) -> Vec<(String, String)> {
    let payload_hash = s3_hash_hex(payload);
    let mut encabezados: Vec<(String, String)> = vec![
        ("host".to_string(), objetivo.host.clone()),
        ("x-amz-content-sha256".to_string(), payload_hash.clone()),
        ("x-amz-date".to_string(), amz_date.to_string()),
    ];
    if let Some(content_type) = content_type {
        encabezados.push(("content-type".to_string(), content_type.to_string()));
    }
    let (canonico, firmados) = s3_canonical_request(
        metodo,
        &objetivo.ruta_canonica,
        &objetivo.consulta_canonica,
        &encabezados,
        &payload_hash,
    );
    let autorizacion = s3_authorization(
        &config.s3_access_key,
        &config.s3_secret_key,
        &config.s3_region,
        amz_date,
        &firmados,
        &canonico,
    );
    encabezados.push(("authorization".to_string(), autorizacion));
    encabezados
}

async fn s3_enviar(
    config: &ConfigFud,
    metodo: &str,
    objetivo: ObjetivoS3,
    cuerpo: Option<Vec<u8>>,
    content_type: Option<&str>,
    timeout: Duration,
) -> Result<reqwest::Response, FudError> {
    let cliente = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|error| {
            FudError::interno(format!(
                "No se pudo inicializar el cliente HTTP para RustFS (S3): {error}"
            ))
        })?;
    let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let payload: &[u8] = cuerpo.as_deref().unwrap_or(&[]);
    let encabezados = s3_firmar_solicitud(config, metodo, &objetivo, payload, content_type, &amz_date);
    let metodo_http = reqwest::Method::from_bytes(metodo.as_bytes())
        .map_err(|_| FudError::interno("Método HTTP inválido para RustFS (S3)"))?;
    let mut solicitud = cliente.request(metodo_http, &objetivo.url);
    for (nombre, valor) in &encabezados {
        solicitud = solicitud.header(nombre.as_str(), valor.as_str());
    }
    if let Some(cuerpo) = cuerpo {
        solicitud = solicitud.body(cuerpo);
    }
    solicitud.send().await.map_err(|error| {
        if error.is_timeout() {
            FudError::inprocesable("Tiempo de espera agotado al conectar con RustFS (S3)")
        } else {
            FudError::inprocesable(format!(
                "No se pudo conectar con RustFS (S3): {error}"
            ))
        }
    })
}

async fn probar_s3(config: &ConfigFud) -> Result<(), FudError> {
    let objetivo = s3_url_bucket(config, &[])?;
    let respuesta = s3_enviar(
        config,
        "HEAD",
        objetivo,
        None,
        None,
        S3_TIMEOUT_PRUEBA,
    )
    .await?;
    let estado = respuesta.status();
    if estado.is_success() {
        return Ok(());
    }
    match estado.as_u16() {
        403 => Err(FudError::inprocesable(
            "RustFS (S3) rechazó las credenciales o el acceso al bucket (HTTP 403)",
        )),
        404 => Err(FudError::inprocesable(
            "El bucket configurado no existe en RustFS (S3) (HTTP 404)",
        )),
        _ => Err(FudError::inprocesable(format!(
            "RustFS (S3) respondió con error HTTP {}",
            estado.as_u16()
        ))),
    }
}

async fn subir_a_s3(
    config: &ConfigFud,
    clave: &str,
    bytes: &[u8],
    mime: &str,
) -> Result<(), FudError> {
    let objetivo = s3_url_objeto(config, clave)?;
    let respuesta = s3_enviar(
        config,
        "PUT",
        objetivo,
        Some(bytes.to_vec()),
        Some(mime),
        S3_TIMEOUT_OBJETOS,
    )
    .await?;
    let estado = respuesta.status();
    if estado.is_success() {
        return Ok(());
    }
    match estado.as_u16() {
        403 => Err(FudError::inprocesable(
            "RustFS (S3) rechazó la carga del documento (HTTP 403)",
        )),
        _ => Err(FudError::inprocesable(format!(
            "No se pudo guardar el documento en RustFS (S3): HTTP {}",
            estado.as_u16()
        ))),
    }
}

const LIMITE_CUERPO_ERROR_S3: usize = 4096;
const LIMITE_MENSAJE_ERROR_S3: usize = 200;
const LIMITE_CODIGO_ERROR_S3: usize = 80;

fn truncar_chars(texto: &str, maximo: usize) -> String {
    if texto.chars().count() <= maximo {
        return texto.to_string();
    }
    let mut salida: String = texto.chars().take(maximo).collect();
    salida.push('…');
    salida
}

fn decodificar_entidades_xml(texto: &str) -> String {
    texto
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Extrae el texto de una etiqueta XML sencilla del cuerpo de error de S3.
///
/// Tolera prefijos de espacio de nombres (`<ns:Code>`), atributos y espacios
/// internos. No pretende ser un parser XML completo.
fn extraer_etiqueta_xml(xml: &str, etiqueta: &str) -> Option<String> {
    let mut resto = xml;
    while let Some(inicio) = resto.find('<') {
        let despues = &resto[inicio + 1..];
        if despues.starts_with('/') || despues.starts_with('!') || despues.starts_with('?') {
            resto = despues;
            continue;
        }
        let Some(fin) = despues.find('>') else { break };
        let cabecera = &despues[..fin];
        let nombre = cabecera
            .split(|caracter: char| caracter.is_whitespace() || caracter == '/')
            .next()
            .unwrap_or("");
        let nombre_local = nombre.rsplit(':').next().unwrap_or(nombre);
        let resto_etiqueta = &despues[fin + 1..];
        if nombre_local != etiqueta {
            resto = resto_etiqueta;
            continue;
        }
        if cabecera.trim_end().ends_with('/') {
            return Some(String::new());
        }
        let Some(cierre) = resto_etiqueta.find("</") else {
            break;
        };
        let contenido = resto_etiqueta[..cierre].trim();
        let contenido = contenido
            .strip_prefix("<![CDATA[")
            .and_then(|valor| valor.strip_suffix("]]>"))
            .unwrap_or(contenido);
        return Some(
            decodificar_entidades_xml(contenido)
                .trim()
                .to_string(),
        );
    }
    None
}

/// Elimina credenciales conocidas del texto antes de exponerlo en errores.
fn sanitizar_texto_s3(texto: &str, config: &ConfigFud) -> String {
    let mut salida = texto.trim().to_string();
    for secreto in [
        config.s3_secret_key.trim(),
        config.s3_access_key.trim(),
        config.password.trim(),
    ] {
        if !secreto.is_empty() {
            salida = salida.replace(secreto, "***");
        }
    }
    salida
}

fn codigo_error_s3(cuerpo: &str, config: &ConfigFud) -> Option<String> {
    let codigo = extraer_etiqueta_xml(cuerpo, "Code")?;
    let saneado = sanitizar_texto_s3(&codigo, config);
    let limpio = saneado.trim();
    if limpio.is_empty() {
        return None;
    }
    Some(truncar_chars(limpio, LIMITE_CODIGO_ERROR_S3))
}

fn mensaje_error_s3_util(cuerpo: &str, config: &ConfigFud) -> Option<String> {
    let mensaje = extraer_etiqueta_xml(cuerpo, "Message")?;
    let saneado = sanitizar_texto_s3(&mensaje, config);
    let limpio = saneado.trim();
    if limpio.is_empty() {
        return None;
    }
    Some(truncar_chars(limpio, LIMITE_MENSAJE_ERROR_S3))
}

fn detalle_error_s3(cuerpo: &str, config: &ConfigFud) -> Option<String> {
    let codigo = codigo_error_s3(cuerpo, config);
    let mensaje = mensaje_error_s3_util(cuerpo, config);
    match (codigo, mensaje) {
        (None, None) => None,
        (Some(codigo), None) => Some(format!("Código S3: {codigo}")),
        (None, Some(mensaje)) => Some(mensaje),
        (Some(codigo), Some(mensaje)) => Some(format!("Código S3: {codigo}: {mensaje}")),
    }
}

fn mensaje_descarga_s3_404(config: &ConfigFud, clave: &str, cuerpo: &str) -> String {
    let bucket = config.s3_bucket.trim();
    let codigo = codigo_error_s3(cuerpo, config).unwrap_or_default();
    if codigo.eq_ignore_ascii_case("NoSuchBucket") {
        return format!(
            "El bucket «{bucket}» no existe o no está accesible en RustFS (S3). Verifique el nombre del bucket."
        );
    }
    let mut mensaje = format!(
        "El documento no existe en RustFS (S3): bucket «{bucket}», clave «{clave}»."
    );
    if !codigo.is_empty() && !codigo.eq_ignore_ascii_case("NoSuchKey") {
        mensaje.push_str(&format!(" Código S3: {codigo}."));
    }
    if let Some(aviso) = mensaje_error_s3_util(cuerpo, config) {
        mensaje.push_str(&format!(" ({aviso})"));
    }
    mensaje
}

fn error_s3_es_bucket_inexistente(cuerpo: &str, config: &ConfigFud) -> bool {
    codigo_error_s3(cuerpo, config)
        .map(|codigo| codigo.eq_ignore_ascii_case("NoSuchBucket"))
        .unwrap_or(false)
}

fn mensaje_descarga_s3_candidatos_agotados(
    config: &ConfigFud,
    claves: &[String],
    detalle: Option<&str>,
) -> String {
    let bucket = config.s3_bucket.trim();
    let probadas = claves
        .iter()
        .map(|clave| format!("«{clave}»"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut mensaje = format!(
        "El documento no existe en RustFS (S3): bucket «{bucket}», claves probadas: {probadas}."
    );
    if let Some(detalle) = detalle {
        let saneado = sanitizar_texto_s3(detalle, config);
        let limpio = saneado.trim();
        if !limpio.is_empty() {
            let acotado = truncar_chars(limpio, LIMITE_MENSAJE_ERROR_S3);
            mensaje.push_str(&format!(" ({acotado})"));
        }
    }
    mensaje
}

async fn leer_cuerpo_error_s3(mut respuesta: reqwest::Response, limite: usize) -> String {
    let mut buffer: Vec<u8> = Vec::new();
    while buffer.len() < limite {
        match respuesta.chunk().await {
            Ok(Some(parte)) => {
                let restante = limite - buffer.len();
                let tomar = parte.len().min(restante);
                buffer.extend_from_slice(&parte[..tomar]);
                if tomar < parte.len() {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buffer).into_owned()
}

async fn descargar_de_s3(
    config: &ConfigFud,
    clave: &str,
) -> Result<(Vec<u8>, Option<String>), FudError> {
    let objetivo = s3_url_objeto(config, clave)?;
    let respuesta = s3_enviar(
        config,
        "GET",
        objetivo,
        None,
        None,
        S3_TIMEOUT_OBJETOS,
    )
    .await?;
    let estado = respuesta.status();
    if estado.as_u16() == 404 {
        let cuerpo = leer_cuerpo_error_s3(respuesta, LIMITE_CUERPO_ERROR_S3).await;
        if error_s3_es_bucket_inexistente(&cuerpo, config) {
            // El bucket no existe o no es accesible: probar otras claves no
            // ayuda, se propaga el error sin agotar candidatos.
            return Err(FudError::inprocesable(mensaje_descarga_s3_404(
                config, clave, &cuerpo,
            )));
        }
        return Err(FudError::no_encontrado_s3(
            mensaje_descarga_s3_404(config, clave, &cuerpo),
            detalle_error_s3(&cuerpo, config),
        ));
    }
    if !estado.is_success() {
        let cuerpo = leer_cuerpo_error_s3(respuesta, LIMITE_CUERPO_ERROR_S3).await;
        let mut mensaje = format!(
            "No se pudo descargar el documento desde RustFS (S3): HTTP {}",
            estado.as_u16()
        );
        if let Some(detalle) = detalle_error_s3(&cuerpo, config) {
            mensaje.push_str(&format!(" ({detalle})"));
        }
        return Err(FudError::inprocesable(mensaje));
    }
    let content_type = respuesta
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|valor| valor.to_str().ok())
        .map(normalizar_mime_archivo)
        .filter(|valor| !valor.is_empty());
    let bytes = respuesta
        .bytes()
        .await
        .map_err(|error| {
            FudError::inprocesable(format!(
                "No se pudo leer el documento desde RustFS (S3): {error}"
            ))
        })?
        .to_vec();
    Ok((bytes, content_type))
}

struct DescargaDocumentoS3 {
    clave: String,
    contenido: Vec<u8>,
    content_type: Option<String>,
}

/// Intenta descargar un documento probando las claves candidatas en orden.
///
/// Un 404/`NoSuchKey` pasa al siguiente candidato; cualquier otro error
/// (`NoSuchBucket`, 403, red) se propaga de inmediato.
async fn descargar_documento_s3_candidatos(
    config: &ConfigFud,
    candidatos: &[String],
) -> Result<DescargaDocumentoS3, FudError> {
    let mut detalle: Option<String> = None;
    for clave in candidatos {
        match descargar_de_s3(config, clave).await {
            Ok((contenido, content_type)) => {
                return Ok(DescargaDocumentoS3 {
                    clave: clave.clone(),
                    contenido,
                    content_type,
                });
            }
            Err(error) if error.es_no_encontrado => {
                if error.detalle_s3.is_some() {
                    detalle = error.detalle_s3;
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(FudError::no_encontrado(
        mensaje_descarga_s3_candidatos_agotados(config, candidatos, detalle.as_deref()),
    ))
}

async fn eliminar_de_s3(config: &ConfigFud, clave: &str) -> Result<(), FudError> {
    let objetivo = s3_url_objeto(config, clave)?;
    let respuesta = s3_enviar(
        config,
        "DELETE",
        objetivo,
        None,
        None,
        S3_TIMEOUT_OBJETOS,
    )
    .await?;
    let estado = respuesta.status();
    if estado.is_success() || estado.as_u16() == 404 {
        return Ok(());
    }
    match estado.as_u16() {
        403 => Err(FudError::inprocesable(
            "RustFS (S3) rechazó la eliminación del documento (HTTP 403)",
        )),
        _ => Err(FudError::inprocesable(format!(
            "No se pudo eliminar el documento en RustFS (S3): HTTP {}",
            estado.as_u16()
        ))),
    }
}

/// Eliminación best-effort usada en compensaciones y borrados: nunca bloquea
/// la operación principal; sólo registra el fallo sin incluir secretos.
async fn eliminar_de_s3_best_effort(config: &ConfigFud, clave: &str) {
    if let Err(error) = eliminar_de_s3(config, clave).await {
        eprintln!(
            "[FUD] no se pudo eliminar el objeto S3 {clave}: {}",
            error.mensaje
        );
    }
}

// ---------------------------------------------------------------------------
// Enrutamiento local (mismo contrato que la API anterior)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum RutaFud {
    Fuds(FiltroLista),
    Fud(i64),
    FudPdf(i64),
    FudRegistro(i64),
    FudDuplicar(i64),
    FudDocumentos(i64),
    FudDocumento(i64, i64),
    FudDocumentoArchivo(i64, i64),
    Asesores(FiltroLista),
    Asesor(i64),
    HistoAyudas(FiltroLista),
    HistoAyuda(i64),
    HistoAyudaRecibo(i64),
    HistoAyudasOpciones,
    HistoAyudasFuds(FiltroLista),
    Designaciones(FiltroLista),
    Designacion(i64),
    DesignacionWord(i64),
    DesignacionesExportar(FiltroLista),
    Registros(FiltroRegistros),
    Registro(i64),
    RegistrosResumen,
    RegistrosExportar(FiltroRegistros),
    GenerarRegistro(i64),
    RegistroFormato(i64, FormatoRegistro),
    Configuracion,
    ConfiguracionProbar,
    ConfiguracionS3Probar,
    Sincronizacion,
    Sincronizar,
}

fn parsear_numero<T: FromStr>(campo: &str, valor: &str) -> Result<T, FudError> {
    valor.parse::<T>().map_err(|_| {
        FudError::solicitud_invalida(format!("Parámetros inválidos: {campo}"))
    })
}

fn parsear_booleano(campo: &str, valor: &str) -> Result<bool, FudError> {
    match valor.to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(FudError::solicitud_invalida(format!(
            "Parámetros inválidos: {campo}"
        ))),
    }
}

fn parsear_fecha_filtro(campo: &str, valor: &str) -> Result<NaiveDate, FudError> {
    NaiveDate::parse_from_str(valor, "%Y-%m-%d").map_err(|_| {
        FudError::inprocesable(format!(
            "Fecha inválida en {campo}: se esperaba el formato YYYY-MM-DD"
        ))
    })
}

fn parsear_edad_filtro(campo: &str, valor: &str) -> Result<i32, FudError> {
    let mensaje = || FudError::inprocesable(format!("{campo} debe ser un número entero entre 0 y 150"));
    let numero = valor.trim().parse::<i32>().map_err(|_| mensaje())?;
    if !(0..=150).contains(&numero) {
        return Err(mensaje());
    }
    Ok(numero)
}

fn texto_filtro(valor: &str) -> Option<String> {
    let valor = valor.trim();
    if valor.is_empty() {
        None
    } else {
        Some(valor.to_string())
    }
}

fn parsear_filtro(consulta: Option<&str>) -> Result<FiltroLista, FudError> {
    let mut filtro = FiltroLista::default();
    let Some(consulta) = consulta else {
        return Ok(filtro);
    };
    for (clave, valor) in url::form_urlencoded::parse(consulta.as_bytes()) {
        let valor = valor.trim();
        match clave.as_ref() {
            "buscar" => filtro.buscar = texto_filtro(valor),
            "status" => {
                filtro.status = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_booleano("status", valor)?)
                }
            }
            "year" => {
                filtro.year = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_numero("year", valor)?)
                }
            }
            "pagina" => {
                filtro.pagina = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_numero("pagina", valor)?)
                }
            }
            "tamano" => {
                filtro.tamano = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_numero("tamano", valor)?)
                }
            }
            "fud_id" => {
                filtro.fud_id = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_numero("fud_id", valor)?)
                }
            }
            "sexo_victima" => filtro.sexo_victima = texto_filtro(valor),
            "municipio_hechos" => filtro.municipio_hechos = texto_filtro(valor),
            "tipovictima" => filtro.tipovictima = texto_filtro(valor),
            "delito" => filtro.delito = texto_filtro(valor),
            "asesor" => filtro.asesor = texto_filtro(valor),
            "fecha_desde" => {
                filtro.fecha_desde = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_fecha_filtro("fecha_desde", valor)?)
                }
            }
            "fecha_hasta" => {
                filtro.fecha_hasta = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_fecha_filtro("fecha_hasta", valor)?)
                }
            }
            "con_documentos" => {
                filtro.con_documentos = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_booleano("con_documentos", valor)?)
                }
            }
            "con_asesor" => {
                filtro.con_asesor = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_booleano("con_asesor", valor)?)
                }
            }
            "edad_min" => {
                filtro.edad_min = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_edad_filtro("edad_min", valor)?)
                }
            }
            "edad_max" => {
                filtro.edad_max = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_edad_filtro("edad_max", valor)?)
                }
            }
            "asunto" => {
                if valor.is_empty() {
                    filtro.asunto = None;
                } else {
                    let asunto = valor.to_ascii_uppercase();
                    if asunto != "AA" && asunto != "RA" {
                        return Err(FudError::solicitud_invalida(
                            "Parámetros inválidos: asunto",
                        ));
                    }
                    filtro.asunto = Some(asunto);
                }
            }
            "enviado" => {
                filtro.enviado = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_booleano("enviado", valor)?)
                }
            }
            "con_designaciones" => {
                filtro.con_designaciones = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_booleano("con_designaciones", valor)?)
                }
            }
            "sexo" => {
                if valor.is_empty() {
                    filtro.sexo = None;
                } else {
                    filtro.sexo = Some(match valor.to_ascii_lowercase().as_str() {
                        "hombre" | "true" | "1" => SexoAsesorFiltro::Verdadero,
                        "mujer" | "false" | "0" => SexoAsesorFiltro::Falso,
                        "sin_definir" => SexoAsesorFiltro::Nulo,
                        _ => {
                            return Err(FudError::solicitud_invalida(
                                "Parámetros inválidos: sexo",
                            ))
                        }
                    });
                }
            }
            _ => {}
        }
    }
    if let (Some(minima), Some(maxima)) = (filtro.edad_min, filtro.edad_max) {
        if minima > maxima {
            return Err(FudError::inprocesable(
                "La edad mínima no puede ser mayor que la edad máxima",
            ));
        }
    }
    Ok(filtro)
}

fn parsear_filtro_registros(consulta: Option<&str>) -> Result<FiltroRegistros, FudError> {
    let mut filtro = FiltroRegistros::default();
    let Some(consulta) = consulta else {
        return Ok(filtro);
    };
    for (clave, valor) in url::form_urlencoded::parse(consulta.as_bytes()) {
        let valor = valor.trim();
        match clave.as_ref() {
            "buscar" => filtro.buscar = texto_filtro(valor),
            "con_registro" => {
                filtro.con_registro = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_booleano("con_registro", valor)?)
                }
            }
            "year" => {
                if valor.is_empty() {
                    filtro.year = None;
                } else {
                    let year: i32 = parsear_numero("year", valor)?;
                    if !(1900..=9999).contains(&year) {
                        return Err(FudError::solicitud_invalida(
                            "Parámetros inválidos: year",
                        ));
                    }
                    filtro.year = Some(year);
                }
            }
            "info_gob" => filtro.info_gob = texto_filtro(valor),
            "municipio" => filtro.municipio = texto_filtro(valor),
            "controlr" => {
                filtro.controlr = if valor.is_empty() {
                    None
                } else {
                    let controlr: i32 = parsear_numero("controlr", valor)?;
                    if !(1900..=9999).contains(&controlr) {
                        return Err(FudError::solicitud_invalida(
                            "Parámetros inválidos: controlr",
                        ));
                    }
                    Some(controlr)
                };
            }
            "anio_expediente" => {
                filtro.anio_expediente = if valor.is_empty() {
                    None
                } else {
                    let anio: i32 = parsear_numero("anio_expediente", valor)?;
                    if !(1900..=9999).contains(&anio) {
                        return Err(FudError::solicitud_invalida(
                            "Parámetros inválidos: anio_expediente",
                        ));
                    }
                    Some(anio)
                };
            }
            "numeroexpediente_desde" => {
                filtro.numeroexpediente_desde = if valor.is_empty() {
                    None
                } else {
                    let numero: i64 = parsear_numero("numeroexpediente_desde", valor)?;
                    if numero < 0 {
                        return Err(FudError::solicitud_invalida(
                            "Parámetros inválidos: numeroexpediente_desde",
                        ));
                    }
                    Some(numero)
                };
            }
            "numeroexpediente_hasta" => {
                filtro.numeroexpediente_hasta = if valor.is_empty() {
                    None
                } else {
                    let numero: i64 = parsear_numero("numeroexpediente_hasta", valor)?;
                    if numero < 0 {
                        return Err(FudError::solicitud_invalida(
                            "Parámetros inválidos: numeroexpediente_hasta",
                        ));
                    }
                    Some(numero)
                };
            }
            "tipodevictima" => {
                if valor.is_empty() {
                    filtro.tipodevictima = None;
                } else {
                    let tipo: i32 = parsear_numero("tipodevictima", valor)?;
                    if !(1..=3).contains(&tipo) {
                        return Err(FudError::solicitud_invalida(
                            "Parámetros inválidos: tipodevictima",
                        ));
                    }
                    filtro.tipodevictima = Some(tipo);
                }
            }
            "sexo" => {
                if valor.is_empty() {
                    filtro.sexo = None;
                } else {
                    filtro.sexo = Some(match valor.to_ascii_lowercase().as_str() {
                        "hombre" => "Hombre".to_string(),
                        "mujer" => "Mujer".to_string(),
                        _ => {
                            return Err(FudError::solicitud_invalida(
                                "Parámetros inválidos: sexo",
                            ))
                        }
                    });
                }
            }
            "pagina" => {
                filtro.pagina = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_numero("pagina", valor)?)
                }
            }
            "tamano" => {
                filtro.tamano = if valor.is_empty() {
                    None
                } else {
                    Some(parsear_numero("tamano", valor)?)
                }
            }
            otra if otra.starts_with("col_") => {
                let columna = &otra[4..];
                if !REGISTRO_FILTRO_COLUMNAS.contains(&columna) {
                    return Err(FudError::solicitud_invalida(format!(
                        "Parámetros inválidos: {otra}"
                    )));
                }
                if let Some(texto) = texto_filtro(valor) {
                    filtro.columnas.insert(columna.to_string(), texto);
                } else {
                    filtro.columnas.remove(columna);
                }
            }
            _ => {}
        }
    }
    if let (Some(desde), Some(hasta)) = (
        filtro.numeroexpediente_desde,
        filtro.numeroexpediente_hasta,
    ) {
        if desde > hasta {
            return Err(FudError::solicitud_invalida(
                "Parámetros inválidos: rango de número de expediente",
            ));
        }
    }
    Ok(filtro)
}

fn parsear_id(valor: &str) -> Result<i64, FudError> {
    parsear_numero("id", valor)
}

fn interpretar_ruta(ruta: &str) -> Result<RutaFud, FudError> {
    let ruta = ruta.trim();
    if !ruta.starts_with("/api/v1/")
        || ruta.contains("..")
        || ruta.contains('\\')
        || ruta.contains('#')
    {
        return Err(FudError::solicitud_invalida("Ruta no permitida"));
    }
    let (camino, consulta) = match ruta.split_once('?') {
        Some((camino, consulta)) => (camino, Some(consulta)),
        None => (ruta, None),
    };
    let camino = camino.trim_end_matches('/');
    let segmentos: Vec<&str> = camino.split('/').filter(|s| !s.is_empty()).collect();
    match segmentos.as_slice() {
        ["api", "v1", "fuds"] => Ok(RutaFud::Fuds(parsear_filtro(consulta)?)),
        ["api", "v1", "fuds", id] => Ok(RutaFud::Fud(parsear_id(id)?)),
        ["api", "v1", "fuds", id, "pdf"] => Ok(RutaFud::FudPdf(parsear_id(id)?)),
        ["api", "v1", "fuds", id, "registro"] => Ok(RutaFud::FudRegistro(parsear_id(id)?)),
        ["api", "v1", "fuds", id, "duplicar"] => Ok(RutaFud::FudDuplicar(parsear_id(id)?)),
        ["api", "v1", "fuds", id, "documentos"] => {
            Ok(RutaFud::FudDocumentos(parsear_id(id)?))
        }
        ["api", "v1", "fuds", id, "documentos", doc_id, "archivo"] => {
            Ok(RutaFud::FudDocumentoArchivo(
                parsear_id(id)?,
                parsear_id(doc_id)?,
            ))
        }
        ["api", "v1", "fuds", id, "documentos", doc_id] => {
            Ok(RutaFud::FudDocumento(parsear_id(id)?, parsear_id(doc_id)?))
        }
        ["api", "v1", "asesores"] => Ok(RutaFud::Asesores(parsear_filtro(consulta)?)),
        ["api", "v1", "asesores", id] => Ok(RutaFud::Asesor(parsear_id(id)?)),
        ["api", "v1", "designaciones"] => {
            Ok(RutaFud::Designaciones(parsear_filtro(consulta)?))
        }
        ["api", "v1", "designaciones", "exportar"] => {
            Ok(RutaFud::DesignacionesExportar(parsear_filtro(consulta)?))
        }
        ["api", "v1", "designaciones", id] => Ok(RutaFud::Designacion(parsear_id(id)?)),
        ["api", "v1", "designaciones", id, "word"] => {
            Ok(RutaFud::DesignacionWord(parsear_id(id)?))
        }
        ["api", "v1", "registros"] => {
            Ok(RutaFud::Registros(parsear_filtro_registros(consulta)?))
        }
        ["api", "v1", "registros", "resumen"] => Ok(RutaFud::RegistrosResumen),
        ["api", "v1", "registros", "exportar"] => Ok(RutaFud::RegistrosExportar(
            parsear_filtro_registros(consulta)?,
        )),
        ["api", "v1", "registros", id, "generar"] => {
            Ok(RutaFud::GenerarRegistro(parsear_id(id)?))
        }
        ["api", "v1", "registros", id, "formato", tipo] => Ok(RutaFud::RegistroFormato(
            parsear_id(id)?,
            parsear_formato_registro(tipo)?,
        )),
        ["api", "v1", "registros", id] => Ok(RutaFud::Registro(parsear_id(id)?)),
        ["api", "v1", "histo-ayudas"] => Ok(RutaFud::HistoAyudas(parsear_filtro(consulta)?)),
        ["api", "v1", "histo-ayudas", "opciones"] => Ok(RutaFud::HistoAyudasOpciones),
        ["api", "v1", "histo-ayudas", "fuds"] => {
            Ok(RutaFud::HistoAyudasFuds(parsear_filtro(consulta)?))
        }
        ["api", "v1", "histo-ayudas", id, "recibo"] => {
            Ok(RutaFud::HistoAyudaRecibo(parsear_id(id)?))
        }
        ["api", "v1", "histo-ayudas", id] => Ok(RutaFud::HistoAyuda(parsear_id(id)?)),
        ["api", "v1", "fud", "configuracion"] => Ok(RutaFud::Configuracion),
        ["api", "v1", "fud", "configuracion", "probar"] => Ok(RutaFud::ConfiguracionProbar),
        ["api", "v1", "fud", "configuracion", "s3", "probar"] => {
            Ok(RutaFud::ConfiguracionS3Probar)
        }
        ["api", "v1", "fud", "sincronizacion"] => Ok(RutaFud::Sincronizacion),
        ["api", "v1", "fud", "sincronizar"] => Ok(RutaFud::Sincronizar),
        _ => Err(FudError::no_encontrado("Ruta no encontrada")),
    }
}

// ---------------------------------------------------------------------------
// Caché local, outbox offline y sincronización
// ---------------------------------------------------------------------------

static CANDADO_SYNC_FUD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn error_local(error: rusqlite::Error) -> FudError {
    FudError::interno(format!("No se pudo acceder a la caché local FUD: {error}"))
}

fn valor_a_i64(valor: &Value) -> Option<i64> {
    match valor {
        Value::Number(numero) => numero
            .as_i64()
            .or_else(|| numero.as_f64().map(|valor| valor as i64)),
        Value::String(texto) => texto.trim().parse().ok(),
        Value::Bool(valor) => Some(if *valor { 1 } else { 0 }),
        _ => None,
    }
}

fn objeto_a_i64(mapa: &Map<String, Value>, campo: &str) -> Option<i64> {
    mapa.get(campo).and_then(valor_a_i64)
}

fn objeto_a_bool(mapa: &Map<String, Value>, campo: &str) -> Option<bool> {
    match mapa.get(campo) {
        Some(Value::Bool(valor)) => Some(*valor),
        Some(Value::Number(numero)) => numero
            .as_i64()
            .map(|valor| valor != 0)
            .or_else(|| numero.as_f64().map(|valor| valor != 0.0)),
        Some(Value::String(texto)) => match texto.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn objeto_texto<'a>(mapa: &'a Map<String, Value>, campo: &str) -> Option<&'a str> {
    mapa.get(campo).and_then(Value::as_str)
}

fn paginar(elementos: Vec<Value>, offset: i64, tamano: i64) -> Vec<Value> {
    if offset < 0 || tamano <= 0 {
        return Vec::new();
    }
    let inicio = offset as usize;
    if inicio >= elementos.len() {
        return Vec::new();
    }
    elementos.into_iter().skip(inicio).take(tamano as usize).collect()
}

fn leer_cache_entidad(
    conexion: &Connection,
    entidad: &str,
) -> Result<Vec<(i64, Option<i64>, Map<String, Value>)>, FudError> {
    let mut sentencia = conexion
        .prepare("SELECT id, padre_id, datos FROM fud_cache WHERE entidad = ?1 ORDER BY id DESC")
        .map_err(error_local)?;
    let filas = sentencia
        .query_map([entidad], |fila| {
            let id: i64 = fila.get(0)?;
            let padre: Option<i64> = fila.get(1)?;
            let datos: String = fila.get(2)?;
            Ok((id, padre, datos))
        })
        .map_err(error_local)?;
    let mut salida = Vec::new();
    for fila in filas {
        let (id, padre, datos) = fila.map_err(error_local)?;
        let mut objeto = match serde_json::from_str::<Value>(&datos) {
            Ok(Value::Object(mapa)) => mapa,
            _ => Map::new(),
        };
        objeto.insert("id".into(), json!(id));
        if entidad == "documento" && !objeto.contains_key("fud_id") {
            if let Some(padre) = padre {
                objeto.insert("fud_id".into(), json!(padre));
            }
        }
        salida.push((id, padre, objeto));
    }
    Ok(salida)
}

fn leer_cache_entidad_id(
    conexion: &Connection,
    entidad: &str,
    id: i64,
) -> Result<Option<Map<String, Value>>, FudError> {
    let datos: Option<String> = conexion
        .query_row(
            "SELECT datos FROM fud_cache WHERE entidad = ?1 AND id = ?2",
            params![entidad, id],
            |fila| fila.get(0),
        )
        .optional()
        .map_err(error_local)?;
    let Some(datos) = datos else {
        return Ok(None);
    };
    let mut objeto = match serde_json::from_str::<Value>(&datos) {
        Ok(Value::Object(mapa)) => mapa,
        _ => Map::new(),
    };
    objeto.insert("id".into(), json!(id));
    Ok(Some(objeto))
}

fn guardar_cache(
    conexion: &Connection,
    entidad: &str,
    id: i64,
    padre_id: Option<i64>,
    objeto: &Map<String, Value>,
) -> Result<(), FudError> {
    let mut copia = objeto.clone();
    copia.insert("id".into(), json!(id));
    let datos = Value::Object(copia).to_string();
    conexion
        .execute(
            "INSERT INTO fud_cache(entidad, id, padre_id, datos, actualizado_en)
             VALUES (?1, ?2, ?3, ?4, datetime('now'))
             ON CONFLICT(entidad, id) DO UPDATE SET
                padre_id = excluded.padre_id,
                datos = excluded.datos,
                actualizado_en = excluded.actualizado_en",
            params![entidad, id, padre_id, datos],
        )
        .map_err(error_local)?;
    Ok(())
}

fn guardar_cache_registro(
    conexion: &Connection,
    id_db: i64,
    objeto: &Map<String, Value>,
) -> Result<(), FudError> {
    let mut copia = objeto.clone();
    copia.insert("id_db".into(), json!(id_db));
    let datos = Value::Object(copia).to_string();
    conexion
        .execute(
            "INSERT INTO fud_cache(entidad, id, padre_id, datos, actualizado_en)
             VALUES ('registro', ?1, NULL, ?2, datetime('now'))
             ON CONFLICT(entidad, id) DO UPDATE SET
                padre_id = NULL,
                datos = excluded.datos,
                actualizado_en = excluded.actualizado_en",
            params![id_db, datos],
        )
        .map_err(error_local)?;
    Ok(())
}

fn leer_cache_registro(
    conexion: &Connection,
    id_db: i64,
) -> Result<Option<Map<String, Value>>, FudError> {
    let datos: Option<String> = conexion
        .query_row(
            "SELECT datos FROM fud_cache WHERE entidad = 'registro' AND id = ?1",
            [id_db],
            |fila| fila.get(0),
        )
        .optional()
        .map_err(error_local)?;
    let Some(datos) = datos else {
        return Ok(None);
    };
    let mut objeto = match serde_json::from_str::<Value>(&datos) {
        Ok(Value::Object(mapa)) => mapa,
        _ => Map::new(),
    };
    objeto.insert("id_db".into(), json!(id_db));
    Ok(Some(objeto))
}

fn leer_cache_registros(conexion: &Connection) -> Result<Vec<Map<String, Value>>, FudError> {
    let mut sentencia = conexion
        .prepare("SELECT id, datos FROM fud_cache WHERE entidad = 'registro' ORDER BY id DESC")
        .map_err(error_local)?;
    let filas = sentencia
        .query_map([], |fila| {
            let id: i64 = fila.get(0)?;
            let datos: String = fila.get(1)?;
            Ok((id, datos))
        })
        .map_err(error_local)?;
    let mut salida = Vec::new();
    for fila in filas {
        let (id, datos) = fila.map_err(error_local)?;
        let mut objeto = match serde_json::from_str::<Value>(&datos) {
            Ok(Value::Object(mapa)) => mapa,
            _ => Map::new(),
        };
        objeto.insert("id_db".into(), json!(id));
        salida.push(objeto);
    }
    Ok(salida)
}

fn borrar_cache(conexion: &Connection, entidad: &str, id: i64) -> Result<(), FudError> {
    conexion
        .execute(
            "DELETE FROM fud_cache WHERE entidad = ?1 AND id = ?2",
            params![entidad, id],
        )
        .map_err(error_local)?;
    Ok(())
}

fn siguiente_id_temporal(conexion: &Connection, entidad: &str) -> Result<i64, FudError> {
    let minimo: Option<i64> = conexion
        .query_row(
            "SELECT MIN(id) FROM fud_cache WHERE entidad = ?1 AND id < 0",
            [entidad],
            |fila| fila.get::<_, Option<i64>>(0),
        )
        .map_err(error_local)?;
    match minimo {
        Some(valor) if valor < 0 => Ok(valor - 1),
        _ => Ok(-1),
    }
}

fn encolar_operacion(
    conexion: &Connection,
    sesion: &Sesion,
    metodo: &str,
    ruta: &str,
    cuerpo: Option<&Map<String, Value>>,
    entidad: &str,
    temp_id: Option<i64>,
) -> Result<(), FudError> {
    let operacion_id = Uuid::new_v4().to_string();
    let cuerpo_texto = cuerpo.map(|mapa| Value::Object(mapa.clone()).to_string());
    conexion
        .execute(
            "INSERT INTO fud_outbox
                (operacion_id, usuario_id, correo, nombre, metodo, ruta, cuerpo,
                 entidad, temp_id, estado, intentos, creado_en, actualizado_en)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'PENDIENTE', 0,
                     datetime('now'), datetime('now'))",
            params![
                operacion_id,
                &sesion.usuario_id,
                &sesion.correo,
                &sesion.nombre,
                metodo,
                ruta,
                cuerpo_texto,
                entidad,
                temp_id,
            ],
        )
        .map_err(error_local)?;
    Ok(())
}

fn leer_meta_fud(conexion: &Connection, clave: &str) -> Option<String> {
    conexion
        .query_row(
            "SELECT valor FROM fud_sync_meta WHERE clave = ?1",
            [clave],
            |fila| fila.get(0),
        )
        .optional()
        .ok()
        .flatten()
}

fn escribir_meta_fud(conexion: &Connection, clave: &str, valor: &str) -> Result<(), FudError> {
    conexion
        .execute(
            "INSERT INTO fud_sync_meta(clave, valor) VALUES (?1, ?2)
             ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
            params![clave, valor],
        )
        .map_err(error_local)?;
    Ok(())
}

fn abrir_local(estado: &EstadoApp) -> Result<Connection, FudError> {
    abrir(estado).map_err(|error| FudError::interno(format!("No se pudo abrir la base local: {error}")))
}

fn limpiar_bandera_offline_best_effort(estado: &EstadoApp) {
    let resultado = (|| -> Result<(), FudError> {
        let conexion = abrir_local(estado)?;
        escribir_meta_fud(&conexion, "fuera_de_linea", "0")?;
        escribir_meta_fud(&conexion, "ultimo_error", "")?;
        Ok(())
    })();
    if let Err(error) = resultado {
        eprintln!("[FUD] no se pudo limpiar la bandera offline: {}", error.mensaje);
    }
}

fn marcar_fuera_de_linea_best_effort(estado: &EstadoApp, mensaje: &str) {
    let resultado = (|| -> Result<(), FudError> {
        let conexion = abrir_local(estado)?;
        escribir_meta_fud(&conexion, "fuera_de_linea", "1")?;
        escribir_meta_fud(&conexion, "ultimo_error", mensaje)?;
        Ok(())
    })();
    if let Err(error) = resultado {
        eprintln!("[FUD] no se pudo marcar el modo offline: {}", error.mensaje);
    }
}

fn contar_documentos_cache(conexion: &Connection, fud_id: i64) -> Result<i64, FudError> {
    let mut total = 0_i64;
    for (_id, padre, objeto) in leer_cache_entidad(conexion, "documento")? {
        if padre == Some(fud_id) || objeto_a_i64(&objeto, "fud_id") == Some(fud_id) {
            total += 1;
        }
    }
    Ok(total)
}

fn actualizar_total_documentos_cache(
    conexion: &Connection,
    fud_id: i64,
) -> Result<(), FudError> {
    if let Some(mut fud) = leer_cache_entidad_id(conexion, "fud", fud_id)? {
        let total = contar_documentos_cache(conexion, fud_id)?;
        fud.insert("total_documentos".into(), json!(total));
        guardar_cache(conexion, "fud", fud_id, None, &fud)?;
    }
    Ok(())
}

fn nombre_victima_fud(fud: &Map<String, Value>) -> String {
    ["nombre_victima", "apellido1_victima", "apellido2_victima"]
        .iter()
        .filter_map(|campo| objeto_texto(fud, campo).map(str::trim))
        .filter(|valor| !valor.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn resolver_asesor_cache(
    conexion: &Connection,
    candidato: i64,
) -> Result<Option<(i64, String, Map<String, Value>)>, FudError> {
    let asesores = leer_cache_entidad(conexion, "asesor")?;
    let mut encontrado: Option<(i64, Map<String, Value>)> = None;
    for (id_cache, _padre, objeto) in &asesores {
        if objeto_a_i64(objeto, "tempid") == Some(candidato) {
            encontrado = Some((*id_cache, objeto.clone()));
            break;
        }
    }
    if encontrado.is_none() {
        for (id_cache, _padre, objeto) in &asesores {
            let id_objeto = objeto_a_i64(objeto, "id").unwrap_or(*id_cache);
            if id_objeto == candidato {
                encontrado = Some((*id_cache, objeto.clone()));
                break;
            }
        }
    }
    let Some((id_cache, objeto)) = encontrado else {
        return Ok(None);
    };
    let tempid = objeto_a_i64(&objeto, "tempid")
        .or_else(|| objeto_a_i64(&objeto, "id"))
        .unwrap_or(id_cache);
    let nombre = objeto_texto(&objeto, "nombre")
        .unwrap_or("")
        .to_string();
    Ok(Some((tempid, nombre, objeto)))
}

fn asesor_nombre_cache(conexion: &Connection, asesor_id: i64) -> Result<Option<String>, FudError> {
    Ok(resolver_asesor_cache(conexion, asesor_id)?.map(|(_, nombre, _)| nombre))
}

fn designaciones_de_fud_cache(
    conexion: &Connection,
    fud_id: i64,
) -> Result<Vec<(i64, Map<String, Value>)>, FudError> {
    let mut salida = Vec::new();
    for (id, padre, objeto) in leer_cache_entidad(conexion, "designacion")? {
        if padre == Some(fud_id) || objeto_a_i64(&objeto, "fud_id") == Some(fud_id) {
            salida.push((id, objeto));
        }
    }
    salida.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(salida)
}

fn enriquecer_fud_offline(
    conexion: &Connection,
    id: i64,
    mut objeto: Map<String, Value>,
) -> Result<Map<String, Value>, FudError> {
    let total = contar_documentos_cache(conexion, id)?;
    objeto.insert("total_documentos".into(), json!(total));
    let designaciones = designaciones_de_fud_cache(conexion, id)?;
    let asesor_actual = if designaciones.is_empty() {
        objeto.get("asesor_actual").cloned().unwrap_or(Value::Null)
    } else {
        let activa = designaciones
            .iter()
            .filter(|(_, designacion)| objeto_a_bool(designacion, "status") == Some(true))
            .max_by_key(|item| item.0);
        match activa {
            Some((_, designacion)) => {
                let mut nombre = Value::Null;
                if let Some(asesor_id) = objeto_a_i64(designacion, "asesor_id") {
                    if let Some(valor) = asesor_nombre_cache(conexion, asesor_id)? {
                        nombre = json!(valor);
                    }
                }
                if nombre.is_null() {
                    if let Some(valor) = objeto_texto(designacion, "asesor_nombre") {
                        nombre = json!(valor);
                    } else if let Some(valor) = objeto_texto(designacion, "servidor_publico_asignado") {
                        nombre = json!(valor);
                    }
                }
                nombre
            }
            None => Value::Null,
        }
    };
    objeto.insert("asesor_actual".into(), asesor_actual);
    if !objeto.contains_key("usuario_nombre") {
        objeto.insert("usuario_nombre".into(), Value::Null);
    }
    let registro = leer_cache_registros(conexion)?
        .into_iter()
        .filter(|registro| objeto_a_i64(registro, "id") == Some(id))
        .max_by_key(|registro| objeto_a_i64(registro, "id_db").unwrap_or(0));
    objeto.insert(
        "registro".into(),
        registro
            .as_ref()
            .and_then(|fila| objeto_a_i64(fila, "REGISTRO"))
            .filter(|valor| *valor > 0)
            .map(|valor| json!(valor))
            .unwrap_or(Value::Null),
    );
    objeto.insert(
        "registro_clave".into(),
        registro
            .as_ref()
            .and_then(|fila| objeto_texto(fila, "DREGISTRO"))
            .map(|valor| Value::String(valor.to_string()))
            .unwrap_or(Value::Null),
    );
    Ok(objeto)
}

fn enriquecer_designacion_offline(
    conexion: &Connection,
    mut objeto: Map<String, Value>,
) -> Result<Map<String, Value>, FudError> {
    if let Some(fud_id) = objeto_a_i64(&objeto, "fud_id") {
        if let Some(fud) = leer_cache_entidad_id(conexion, "fud", fud_id)? {
            objeto.insert(
                "fud_unico".into(),
                fud.get("unico").cloned().unwrap_or(Value::Null),
            );
            objeto.insert(
                "fud_folio".into(),
                fud.get("folioFUD").cloned().unwrap_or(Value::Null),
            );
            objeto.insert("victima_nombre".into(), json!(nombre_victima_fud(&fud)));
        }
    }
    let nombre_asesor = if let Some(asesor_id) = objeto_a_i64(&objeto, "asesor_id") {
        asesor_nombre_cache(conexion, asesor_id)?
    } else {
        None
    };
    if let Some(nombre) = nombre_asesor {
        objeto.insert("asesor_nombre".into(), json!(nombre));
    } else if objeto
        .get("asesor_nombre")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        if let Some(valor) = objeto.get("servidor_publico_asignado").cloned() {
            objeto.insert("asesor_nombre".into(), valor);
        }
    }
    if !objeto.contains_key("usuario_nombre") {
        objeto.insert("usuario_nombre".into(), Value::Null);
    }
    Ok(objeto)
}

// ---------------------------------------------------------------------------
// Lecturas offline desde la caché local
// ---------------------------------------------------------------------------

fn objeto_valor_texto(mapa: &Map<String, Value>, campo: &str) -> Option<String> {
    match mapa.get(campo) {
        Some(Value::String(texto)) => Some(texto.clone()),
        Some(Value::Number(numero)) => Some(numero.to_string()),
        Some(Value::Bool(valor)) => Some(valor.to_string()),
        _ => None,
    }
}

fn contiene_parcial(texto: &str, aguja: &str) -> bool {
    normalizar_busqueda(texto).contains(&normalizar_busqueda(aguja))
}

fn fecha_iso_cache(mapa: &Map<String, Value>, campo: &str) -> Option<NaiveDate> {
    let texto = objeto_texto(mapa, campo)?.trim();
    let dia = texto.get(..10)?;
    NaiveDate::parse_from_str(dia, "%Y-%m-%d").ok()
}

fn edad_victima_cache(mapa: &Map<String, Value>) -> Option<i32> {
    let texto = match mapa.get("edad_victima")? {
        Value::String(texto) => texto.trim().to_string(),
        Value::Number(numero) => {
            if let Some(entero) = numero.as_i64() {
                entero.to_string()
            } else {
                let flotante = numero.as_f64()?;
                if flotante.fract() == 0.0 && flotante.is_finite() {
                    format!("{}", flotante as i64)
                } else {
                    return None;
                }
            }
        }
        _ => return None,
    };
    if texto.is_empty() || !texto.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let edad = texto.parse::<i32>().ok()?;
    (0..=150).contains(&edad).then_some(edad)
}

fn designacion_activa_fud(
    conexion: &Connection,
    fud_id: i64,
) -> Result<Option<Map<String, Value>>, FudError> {
    Ok(designaciones_de_fud_cache(conexion, fud_id)?
        .into_iter()
        .find(|(_, designacion)| objeto_a_bool(designacion, "status") == Some(true))
        .map(|(_, designacion)| designacion))
}

fn nombre_asesor_designacion_offline(mapa: &Map<String, Value>) -> String {
    match mapa.get("asesor_nombre") {
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Null) | None => {
            objeto_valor_texto(mapa, "servidor_publico_asignado").unwrap_or_default()
        }
        _ => String::new(),
    }
}

fn listar_fuds_offline(
    conexion: &Connection,
    sesion: &Sesion,
    filtro: &FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let (pagina, tamano, offset) = metadatos_lista(filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let sexo_victima = filtro
        .sexo_victima
        .as_deref()
        .map(|valor| valor.trim().to_lowercase());
    let municipio_hechos = filtro
        .municipio_hechos
        .as_deref()
        .map(|valor| valor.trim().to_lowercase());
    let delito = filtro
        .delito
        .as_deref()
        .map(|valor| valor.trim().to_lowercase());
    let asesor = filtro
        .asesor
        .as_deref()
        .map(|valor| valor.trim().to_lowercase());
    let campos = [
        "unico",
        "folioFUD",
        "nombre_victima",
        "apellido1_victima",
        "apellido2_victima",
        "curp_victima",
        "carpeta_insti",
    ];
    let mut elementos = Vec::new();
    for (id, _padre, objeto) in leer_cache_entidad(conexion, "fud")? {
        let objeto = enriquecer_fud_offline(conexion, id, objeto)?;
        if let Some(aguja) = &buscar {
            let coincide = campos.iter().any(|campo| {
                objeto_texto(&objeto, campo)
                    .map(|texto| contiene_parcial(&texto, aguja))
                    .unwrap_or(false)
            }) || normalizar_busqueda(&nombre_victima_fud(&objeto)).contains(aguja);
            if !coincide {
                continue;
            }
        }
        if let Some(estado) = filtro.status {
            if objeto_a_bool(&objeto, "status") != Some(estado) {
                continue;
            }
        }
        if let Some(year) = filtro.year {
            if objeto_a_i64(&objeto, "year") != Some(year as i64) {
                continue;
            }
        }
        if filtro.edad_min.is_some() || filtro.edad_max.is_some() {
            let Some(edad) = edad_victima_cache(&objeto) else {
                continue;
            };
            if filtro.edad_min.is_some_and(|minima| edad < minima) {
                continue;
            }
            if filtro.edad_max.is_some_and(|maxima| edad > maxima) {
                continue;
            }
        }
        if let Some(aguja) = &sexo_victima {
            let valor = objeto_valor_texto(&objeto, "sexo_victima")
                .map(|texto| texto.trim().to_lowercase());
            if valor.as_deref() != Some(aguja.as_str()) {
                continue;
            }
        }
        if let Some(aguja) = &municipio_hechos {
            let coincide = objeto_valor_texto(&objeto, "municipio_hechos")
                .map(|texto| contiene_parcial(&texto, aguja))
                .unwrap_or(false);
            if !coincide {
                continue;
            }
        }
        if let Some(valor) = filtro.tipovictima.as_deref().map(str::trim) {
            let actual = objeto_valor_texto(&objeto, "tipovictima")
                .map(|texto| texto.trim().to_string());
            if actual.as_deref() != Some(valor) {
                continue;
            }
        }
        if let Some(aguja) = &delito {
            let coincide = ["delito_insti", "delito_proceso_pj"].iter().any(|campo| {
                objeto_valor_texto(&objeto, campo)
                    .map(|texto| contiene_parcial(&texto, aguja))
                    .unwrap_or(false)
            });
            if !coincide {
                continue;
            }
        }
        if let Some(aguja) = &asesor {
            let mut coincide = false;
            if let Some(designacion) = designacion_activa_fud(conexion, id)? {
                if let Some(asesor_id) = objeto_a_i64(&designacion, "asesor_id") {
                    if let Some(nombre) = asesor_nombre_cache(conexion, asesor_id)? {
                        if contiene_parcial(&nombre, aguja) {
                            coincide = true;
                        }
                    }
                }
                if !coincide {
                    coincide = ["asesor_nombre", "servidor_publico_asignado"]
                        .iter()
                        .any(|campo| {
                            objeto_valor_texto(&designacion, campo)
                                .map(|texto| contiene_parcial(&texto, aguja))
                                .unwrap_or(false)
                        });
                }
            }
            if !coincide {
                continue;
            }
        }
        if let Some(desde) = filtro.fecha_desde {
            match fecha_iso_cache(&objeto, "fecha") {
                Some(fecha) if fecha >= desde => {}
                _ => continue,
            }
        }
        if let Some(hasta) = filtro.fecha_hasta {
            match fecha_iso_cache(&objeto, "fecha") {
                Some(fecha) if fecha <= hasta => {}
                _ => continue,
            }
        }
        if let Some(con_documentos) = filtro.con_documentos {
            let tiene = objeto_a_i64(&objeto, "total_documentos").unwrap_or(0) > 0;
            if tiene != con_documentos {
                continue;
            }
        }
        if let Some(con_asesor) = filtro.con_asesor {
            let tiene = designaciones_de_fud_cache(conexion, id)?
                .iter()
                .any(|(_, designacion)| objeto_a_bool(designacion, "status") == Some(true));
            if tiene != con_asesor {
                continue;
            }
        }
        elementos.push(Value::Object(objeto));
    }
    elementos.sort_by(|a, b| {
        let id_a = a.get("id").and_then(valor_a_i64).unwrap_or(0);
        let id_b = b.get("id").and_then(valor_a_i64).unwrap_or(0);
        id_b.cmp(&id_a)
    });
    let total = elementos.len() as i64;
    let pagina_elementos = paginar(elementos, offset, tamano);
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": pagina_elementos,
    }))
}

fn detalle_fud_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let objeto = leer_cache_entidad_id(conexion, "fud", id)?
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    let mut objeto = enriquecer_fud_offline(conexion, id, objeto)?;
    let mut documentos = Vec::new();
    for (doc_id, padre, mut documento) in leer_cache_entidad(conexion, "documento")? {
        if padre == Some(id) || objeto_a_i64(&documento, "fud_id") == Some(id) {
            documento.insert("id".into(), json!(doc_id));
            if !documento.contains_key("fud_id") {
                documento.insert("fud_id".into(), json!(id));
            }
            let mut documento = Value::Object(documento);
            enriquecer_documento_archivo(Some(conexion), &mut documento, doc_id, id);
            completar_created_at_documento(conexion, doc_id, &mut documento);
            documentos.push(documento);
        }
    }
    let designaciones = designaciones_de_fud_cache(conexion, id)?;
    let activa = designaciones
        .iter()
        .filter(|(_, designacion)| objeto_a_bool(designacion, "status") == Some(true))
        .max_by_key(|item| item.0);
    let designacion_activa = match activa {
        Some((_, designacion)) => Value::Object(designacion.clone()),
        None => Value::Null,
    };
    objeto.insert("documentos".into(), Value::Array(documentos));
    objeto.insert("designacion_activa".into(), designacion_activa);
    Ok(Value::Object(objeto))
}

fn listar_asesores_offline(
    conexion: &Connection,
    sesion: &Sesion,
    filtro: &FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:leer")?;
    let (pagina, tamano, offset) = metadatos_lista(filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let designaciones = if filtro.con_designaciones.is_some() {
        leer_cache_entidad(conexion, "designacion")?
    } else {
        Vec::new()
    };
    let mut elementos = Vec::new();
    for (_id, _padre, objeto) in leer_cache_entidad(conexion, "asesor")? {
        if let Some(aguja) = &buscar {
            let coincide = ["nombre", "correo", "telefono"].iter().any(|campo| {
                objeto_texto(&objeto, campo)
                    .map(|texto| contiene_parcial(&texto, aguja))
                    .unwrap_or(false)
            });
            if !coincide {
                continue;
            }
        }
        if let Some(estado) = filtro.status {
            let valor = objeto_a_i64(&objeto, "status")
                .map(|valor| valor != 0)
                .or_else(|| objeto_a_bool(&objeto, "status"));
            if valor != Some(estado) {
                continue;
            }
        }
        if let Some(sexo) = filtro.sexo {
            let coincide = match sexo {
                SexoAsesorFiltro::Verdadero => objeto_a_bool(&objeto, "sexo") == Some(true),
                SexoAsesorFiltro::Falso => objeto_a_bool(&objeto, "sexo") == Some(false),
                SexoAsesorFiltro::Nulo => {
                    matches!(objeto.get("sexo"), None | Some(Value::Null))
                }
            };
            if !coincide {
                continue;
            }
        }
        if let Some(con_designaciones) = filtro.con_designaciones {
            let tempid = objeto_a_i64(&objeto, "tempid");
            let tiene = tempid
                .map(|tempid| {
                    designaciones.iter().any(|(_, _, designacion)| {
                        objeto_a_bool(designacion, "status") == Some(true)
                            && objeto_a_i64(designacion, "asesor_id") == Some(tempid)
                    })
                })
                .unwrap_or(false);
            if tiene != con_designaciones {
                continue;
            }
        }
        elementos.push(Value::Object(objeto));
    }
    elementos.sort_by(|a, b| {
        let id_a = a.get("id").and_then(valor_a_i64).unwrap_or(0);
        let id_b = b.get("id").and_then(valor_a_i64).unwrap_or(0);
        id_b.cmp(&id_a)
    });
    let total = elementos.len() as i64;
    let pagina_elementos = paginar(elementos, offset, tamano);
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": pagina_elementos,
    }))
}

fn detalle_asesor_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:leer")?;
    let objeto = leer_cache_entidad_id(conexion, "asesor", id)?
        .ok_or_else(|| FudError::no_encontrado("Asesor no encontrado"))?;
    Ok(Value::Object(objeto))
}

fn listar_designaciones_offline(
    conexion: &Connection,
    sesion: &Sesion,
    filtro: &FiltroLista,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:leer")?;
    let (pagina, tamano, offset) = metadatos_lista(filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let asesor = filtro
        .asesor
        .as_deref()
        .map(normalizar_busqueda);
    let mut elementos = Vec::new();
    for (_id, _padre, objeto) in leer_cache_entidad(conexion, "designacion")? {
        let objeto = enriquecer_designacion_offline(conexion, objeto)?;
        if let Some(aguja) = &buscar {
            let coincide = [
                "fud_unico",
                "victima_nombre",
                "victima",
                "asesor_nombre",
                "servidor_publico_asignado",
            ]
            .iter()
            .any(|campo| {
                objeto_texto(&objeto, campo)
                    .map(|texto| contiene_parcial(&texto, aguja))
                    .unwrap_or(false)
            });
            if !coincide {
                continue;
            }
        }
        if let Some(estado) = filtro.status {
            if objeto_a_bool(&objeto, "status") != Some(estado) {
                continue;
            }
        }
        if let Some(fud_id) = filtro.fud_id {
            if objeto_a_i64(&objeto, "fud_id") != Some(fud_id) {
                continue;
            }
        }
        if let Some(atributo) = filtro.asunto.as_deref() {
            let actual = objeto_valor_texto(&objeto, "asunto")
                .map(|texto| texto.trim().to_ascii_uppercase());
            let esperado = atributo.to_ascii_uppercase();
            if actual.as_deref() != Some(esperado.as_str()) {
                continue;
            }
        }
        if let Some(aguja) = &asesor {
            let nombre = nombre_asesor_designacion_offline(&objeto);
            if !contiene_parcial(&nombre, aguja) {
                continue;
            }
        }
        if let Some(desde) = filtro.fecha_desde {
            match fecha_iso_cache(&objeto, "fecha") {
                Some(fecha) if fecha >= desde => {}
                _ => continue,
            }
        }
        if let Some(hasta) = filtro.fecha_hasta {
            match fecha_iso_cache(&objeto, "fecha") {
                Some(fecha) if fecha <= hasta => {}
                _ => continue,
            }
        }
        if let Some(enviado) = filtro.enviado {
            if objeto_a_bool(&objeto, "enviado") != Some(enviado) {
                continue;
            }
        }
        elementos.push(Value::Object(objeto));
    }
    elementos.sort_by(|a, b| {
        let id_a = a.get("id").and_then(valor_a_i64).unwrap_or(0);
        let id_b = b.get("id").and_then(valor_a_i64).unwrap_or(0);
        id_b.cmp(&id_a)
    });
    let total = elementos.len() as i64;
    let pagina_elementos = paginar(elementos, offset, tamano);
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": pagina_elementos,
    }))
}

fn detalle_designacion_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:leer")?;
    let objeto = leer_cache_entidad_id(conexion, "designacion", id)?
        .ok_or_else(|| FudError::no_encontrado("Designación no encontrada"))?;
    let objeto = enriquecer_designacion_offline(conexion, objeto)?;
    Ok(Value::Object(objeto))
}

fn registro_coincide_busqueda(objeto: &Map<String, Value>, aguja: &str) -> bool {
    REGISTRO_BUSQUEDA.iter().any(|campo| {
        objeto_valor_texto(objeto, campo)
            .map(|texto| contiene_parcial(&texto, aguja))
            .unwrap_or(false)
    })
}

fn valor_columna_registro_offline(objeto: &Map<String, Value>, columna: &str) -> String {
    match columna {
        "registro" => {
            let registro = objeto_a_i64(objeto, "REGISTRO").unwrap_or(0);
            if registro <= 0 {
                return String::new();
            }
            let base = format!("{registro:05}");
            let clave = objeto_valor_texto(objeto, "DREGISTRO").unwrap_or_default();
            let clave = clave.trim();
            if clave.is_empty() {
                base
            } else {
                format!("{base}/{clave}")
            }
        }
        "tipodevictima" => {
            let texto = objeto_valor_texto(objeto, "tipodevictima").unwrap_or_default();
            let truncado = texto.trim();
            let etiqueta = truncado
                .parse::<i64>()
                .ok()
                .and_then(tipo_victima_texto)
                .unwrap_or("");
            if etiqueta.is_empty() {
                texto
            } else {
                format!("{etiqueta} {truncado}")
            }
        }
        otra => objeto_valor_texto(objeto, otra).unwrap_or_default(),
    }
}

fn listar_registros_offline(
    conexion: &Connection,
    sesion: &Sesion,
    filtro: &FiltroRegistros,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:leer")?;
    let (pagina, tamano, offset) = metadatos_registros(filtro);
    let buscar = mensaje_buscar(filtro.buscar.as_deref()).map(normalizar_busqueda);
    let sexo = filtro
        .sexo
        .as_deref()
        .map(|valor| valor.trim().to_lowercase());
    let info_gob = filtro
        .info_gob
        .as_deref()
        .map(str::trim)
        .filter(|valor| !valor.is_empty());
    let municipio = filtro
        .municipio
        .as_deref()
        .map(str::trim)
        .filter(|valor| !valor.is_empty());
    let controlr = filtro.controlr.or(filtro.year);
    let mut elementos = Vec::new();
    for objeto in leer_cache_registros(conexion)? {
        if let Some(aguja) = &buscar {
            if !registro_coincide_busqueda(&objeto, aguja) {
                continue;
            }
        }
        if let Some(con_registro) = filtro.con_registro {
            let tiene = objeto_a_i64(&objeto, "REGISTRO")
                .map(|valor| valor > 0)
                .unwrap_or(false);
            if tiene != con_registro {
                continue;
            }
        }
        if let Some(year) = controlr {
            if objeto_a_i64(&objeto, "CONTROLR") != Some(year as i64) {
                continue;
            }
        }
        if let Some(aguja) = info_gob {
            let actual = objeto_valor_texto(&objeto, "info_gob").unwrap_or_default();
            if !contiene_parcial(&actual, aguja) {
                continue;
            }
        }
        if let Some(aguja) = municipio {
            let actual = objeto_valor_texto(&objeto, "MUNICIPIO").unwrap_or_default();
            if !contiene_parcial(&actual, aguja) {
                continue;
            }
        }
        if let Some(anio) = filtro.anio_expediente {
            if objeto_a_i64(&objeto, "AnioExpediente") != Some(anio as i64) {
                continue;
            }
        }
        if let Some(desde) = filtro.numeroexpediente_desde {
            match objeto_a_i64(&objeto, "numeroexpediente") {
                Some(valor) if valor >= desde => {}
                _ => continue,
            }
        }
        if let Some(hasta) = filtro.numeroexpediente_hasta {
            match objeto_a_i64(&objeto, "numeroexpediente") {
                Some(valor) if valor <= hasta => {}
                _ => continue,
            }
        }
        if let Some(tipo) = filtro.tipodevictima {
            if objeto_a_i64(&objeto, "tipodevictima") != Some(tipo as i64) {
                continue;
            }
        }
        if let Some(aguja) = &sexo {
            let actual = objeto_valor_texto(&objeto, "sexocol2")
                .map(|texto| texto.trim().to_lowercase());
            if actual.as_deref() != Some(aguja.as_str()) {
                continue;
            }
        }
        let mut coincide_columnas = true;
        for (columna, esperado) in &filtro.columnas {
            if !REGISTRO_FILTRO_COLUMNAS.contains(&columna.as_str()) {
                continue;
            }
            let esperado = esperado.trim();
            if esperado.is_empty() {
                continue;
            }
            let actual = valor_columna_registro_offline(&objeto, columna);
            if !contiene_parcial(&actual, esperado) {
                coincide_columnas = false;
                break;
            }
        }
        if !coincide_columnas {
            continue;
        }
        elementos.push(Value::Object(objeto));
    }
    elementos.sort_by(|a, b| {
        let id_a = a.get("id_db").and_then(valor_a_i64).unwrap_or(0);
        let id_b = b.get("id_db").and_then(valor_a_i64).unwrap_or(0);
        id_b.cmp(&id_a)
    });
    let total = elementos.len() as i64;
    let pagina_elementos = paginar(elementos, offset, tamano);
    Ok(json!({
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
        "elementos": pagina_elementos,
    }))
}

fn detalle_registro_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id_db: i64,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:leer")?;
    let mut objeto = leer_cache_registro(conexion, id_db)?
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    if !objeto.contains_key("seguimientos") {
        objeto.insert("seguimientos".into(), json!([]));
    }
    Ok(Value::Object(objeto))
}

fn crear_registro_offline(
    conexion: &Connection,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:crear")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    preparar_datos_registro(&mut datos, sesion, true)?;
    let id_db = siguiente_id_temporal(conexion, "registro")?;
    let mut local = datos.clone();
    local.insert("id_db".into(), json!(id_db));
    guardar_cache_registro(conexion, id_db, &local)?;
    encolar_operacion(
        conexion,
        sesion,
        "POST",
        "/api/v1/registros",
        Some(&datos),
        "registro",
        Some(id_db),
    )?;
    auditar_conn(
        conexion,
        sesion,
        "CREAR",
        "registro",
        id_db,
        json!({ "offline": true }),
    );
    Ok(Value::Object(local))
}

fn actualizar_registro_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id_db: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:editar")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    preparar_datos_registro(&mut datos, sesion, false)?;
    let mut objeto = leer_cache_registro(conexion, id_db)?
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    for (campo, valor) in &datos {
        objeto.insert(campo.clone(), valor.clone());
    }
    guardar_cache_registro(conexion, id_db, &objeto)?;
    encolar_operacion(
        conexion,
        sesion,
        "PUT",
        &format!("/api/v1/registros/{id_db}"),
        Some(&datos),
        "registro",
        if id_db < 0 { Some(id_db) } else { None },
    )?;
    auditar_conn(
        conexion,
        sesion,
        "ACTUALIZAR",
        "registro",
        id_db,
        json!({ "offline": true }),
    );
    Ok(Value::Object(objeto))
}

fn eliminar_registro_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id_db: i64,
) -> Result<Value, FudError> {
    exigir_admin_eliminar_registro(sesion)?;
    sesion.exigir_modulo_registro("registros:eliminar")?;
    let objeto = leer_cache_registro(conexion, id_db)?
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    borrar_cache(conexion, "registro", id_db)?;
    encolar_operacion(
        conexion,
        sesion,
        "DELETE",
        &format!("/api/v1/registros/{id_db}"),
        None,
        "registro",
        if id_db < 0 { Some(id_db) } else { None },
    )?;
    auditar_conn(
        conexion,
        sesion,
        "ELIMINAR",
        "registro",
        id_db,
        json!({ "offline": true }),
    );
    Ok(Value::Object(objeto))
}

fn actualizado_en_cache_documento(conexion: &Connection, id: i64) -> Option<String> {
    let valor: Option<String> = conexion
        .query_row(
            "SELECT actualizado_en FROM fud_cache WHERE entidad = 'documento' AND id = ?1",
            [id],
            |fila| fila.get(0),
        )
        .optional()
        .ok()
        .flatten();
    normalizar_timestamp_cache(valor.as_deref())
}

fn normalizar_timestamp_cache(valor: Option<&str>) -> Option<String> {
    let texto = valor?.trim();
    if texto.is_empty() {
        return None;
    }
    if texto.contains('T') {
        return Some(texto.to_string());
    }
    let normalizado = texto.replacen(' ', "T", 1);
    Some(format!("{normalizado}Z"))
}

fn completar_created_at_documento(conexion: &Connection, doc_id: i64, documento: &mut Value) {
    let Some(objeto) = documento.as_object_mut() else {
        return;
    };
    let tiene_created_at = objeto
        .get("created_at")
        .and_then(Value::as_str)
        .map(|valor| !valor.trim().is_empty())
        .unwrap_or(false);
    if tiene_created_at {
        return;
    }
    if let Some(actualizado) = actualizado_en_cache_documento(conexion, doc_id) {
        objeto.insert("created_at".into(), json!(actualizado));
    }
}

fn listar_documentos_fud_offline(
    conexion: &Connection,
    sesion: &Sesion,
    fud_id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:leer")?;
    if leer_cache_entidad_id(conexion, "fud", fud_id)?.is_none() {
        return Err(FudError::no_encontrado("FUD no encontrado"));
    }
    let mut elementos = Vec::new();
    for (doc_id, padre, mut objeto) in leer_cache_entidad(conexion, "documento")? {
        if padre == Some(fud_id) || objeto_a_i64(&objeto, "fud_id") == Some(fud_id) {
            objeto.insert("id".into(), json!(doc_id));
            if !objeto.contains_key("fud_id") {
                objeto.insert("fud_id".into(), json!(fud_id));
            }
            let mut documento = Value::Object(objeto);
            enriquecer_documento_archivo(Some(conexion), &mut documento, doc_id, fud_id);
            completar_created_at_documento(conexion, doc_id, &mut documento);
            elementos.push(documento);
        }
    }
    elementos.sort_by(|a, b| {
        let id_a = a.get("id").and_then(valor_a_i64).unwrap_or(0);
        let id_b = b.get("id").and_then(valor_a_i64).unwrap_or(0);
        id_b.cmp(&id_a)
    });
    let total = elementos.len() as i64;
    Ok(json!({
        "total": total,
        "pagina": 1,
        "tamano": total.max(1),
        "elementos": elementos,
    }))
}

// ---------------------------------------------------------------------------
// Mutaciones offline (caché local + outbox)
// ---------------------------------------------------------------------------

fn crear_fud_offline(
    conexion: &Connection,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud:crear")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, FUD_JSON);
    truncar_textos_fud(&mut datos);
    let original = datos.clone();

    let unico_explicito = original
        .get("unico")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string);
    let existentes = leer_cache_entidad(conexion, "fud")?;
    if let Some(unico) = &unico_explicito {
        let duplicado = existentes.iter().any(|(_, _, objeto)| {
            objeto_texto(objeto, "unico").map(str::trim) == Some(unico.as_str())
        });
        if duplicado {
            return Err(FudError::conflicto(format!(
                "Ya existe un FUD con el número único {unico}"
            )));
        }
    }

    let id = siguiente_id_temporal(conexion, "fud")?;
    let ahora = Local::now();
    let year = ahora.year();
    let fecha_hoy = ahora.format("%Y-%m-%d").to_string();
    let max_expediente = existentes
        .iter()
        .filter_map(|(_, _, objeto)| {
            let year_objeto = objeto_a_i64(objeto, "year")?;
            if year_objeto == year as i64 {
                objeto_a_i64(objeto, "expediente")
            } else {
                None
            }
        })
        .max()
        .unwrap_or(0);
    let expediente = match original.get("expediente").and_then(valor_a_i64) {
        Some(valor) if valor > 0 => valor,
        _ => max_expediente + 1,
    };
    let unico = unico_explicito
        .clone()
        .unwrap_or_else(|| format!("{expediente:08}/{year}"));

    let mut payload = original.clone();
    payload.remove("id");
    payload.remove("user_id");
    payload.remove("year");
    payload.remove("status");
    payload.remove("flujo_state_id");
    if payload
        .get("expediente")
        .and_then(valor_a_i64)
        .map(|valor| valor > 0)
        != Some(true)
    {
        payload.remove("expediente");
    }
    if unico_explicito.is_none() {
        payload.remove("unico");
    }
    if payload.get("fecha").map(Value::is_null).unwrap_or(true) {
        payload.remove("fecha");
    }

    let mut local = original.clone();
    local.insert("id".into(), json!(id));
    local.insert("user_id".into(), json!(0));
    local.insert("expediente".into(), json!(expediente));
    local.insert("year".into(), json!(year));
    local.insert("unico".into(), json!(unico));
    local.insert("status".into(), json!(true));
    if local
        .get("flujo_state_id")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        local.insert("flujo_state_id".into(), json!(0));
    }
    if local.get("fecha").map(Value::is_null).unwrap_or(true) {
        local.insert("fecha".into(), json!(fecha_hoy));
    }
    local.insert("usuario_nombre".into(), json!(sesion.nombre));
    local.insert("total_documentos".into(), json!(0));
    local
        .entry("asesor_actual".to_string())
        .or_insert(Value::Null);

    guardar_cache(conexion, "fud", id, None, &local)?;
    encolar_operacion(
        conexion,
        sesion,
        "POST",
        "/api/v1/fuds",
        Some(&payload),
        "fud",
        Some(id),
    )?;
    auditar_conn(
        conexion,
        sesion,
        "CREAR",
        "fud",
        id,
        json!({ "unico": local.get("unico"), "offline": true }),
    );
    Ok(Value::Object(local))
}

fn actualizar_fud_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud:editar")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, FUD_JSON);
    truncar_textos_fud(&mut datos);
    let mut objeto = leer_cache_entidad_id(conexion, "fud", id)?
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;

    let mut permitidos = filtrar_mapa(&datos, FUD_UPDATE);
    permitidos.remove("status");
    for prohibido in ["id", "user_id", "expediente", "year", "unico"] {
        permitidos.remove(prohibido);
    }
    if permitidos.is_empty() {
        return Err(FudError::inprocesable("No hay campos para actualizar"));
    }
    for (campo, valor) in permitidos {
        objeto.insert(campo, valor);
    }
    guardar_cache(conexion, "fud", id, None, &objeto)?;

    let mut payload = datos.clone();
    for campo in ["id", "user_id", "expediente", "year", "unico", "status"] {
        payload.remove(campo);
    }
    encolar_operacion(
        conexion,
        sesion,
        "PUT",
        &format!("/api/v1/fuds/{id}"),
        Some(&payload),
        "fud",
        if id < 0 { Some(id) } else { None },
    )?;
    auditar_conn(
        conexion,
        sesion,
        "ACTUALIZAR",
        "fud",
        id,
        json!({ "unico": objeto.get("unico"), "offline": true }),
    );
    Ok(Value::Object(objeto))
}

fn eliminar_fud_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    exigir_admin_eliminar_fud(sesion)?;
    sesion.exigir("fud:eliminar")?;
    let mut objeto = leer_cache_entidad_id(conexion, "fud", id)?
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    objeto.insert("status".into(), json!(false));
    guardar_cache(conexion, "fud", id, None, &objeto)?;
    encolar_operacion(
        conexion,
        sesion,
        "DELETE",
        &format!("/api/v1/fuds/{id}"),
        None,
        "fud",
        if id < 0 { Some(id) } else { None },
    )?;
    auditar_conn(
        conexion,
        sesion,
        "ELIMINAR",
        "fud",
        id,
        json!({ "unico": objeto.get("unico"), "offline": true }),
    );
    Ok(Value::Object(objeto))
}

fn crear_asesor_offline(
    conexion: &Connection,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:crear")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let original = datos.clone();
    let nombre = original
        .get("nombre")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .ok_or_else(|| FudError::inprocesable("El nombre del asesor es obligatorio"))?
        .to_string();

    let id = siguiente_id_temporal(conexion, "asesor")?;
    let tempid_cliente = original
        .get("tempid")
        .and_then(valor_a_i64)
        .filter(|valor| *valor > 0);
    let tempid = match tempid_cliente {
        Some(valor) => {
            let existentes = leer_cache_entidad(conexion, "asesor")?;
            if existentes
                .iter()
                .any(|(_, _, objeto)| objeto_a_i64(objeto, "tempid") == Some(valor))
            {
                return Err(FudError::conflicto(
                    "El tempid ya está asignado a otro asesor",
                ));
            }
            valor
        }
        None => id,
    };

    let mut payload = original.clone();
    payload.remove("id");
    payload.remove("id_user");
    payload.insert("nombre".into(), json!(nombre));
    if tempid_cliente.is_none() {
        payload.remove("tempid");
    }

    let mut local = original.clone();
    local.insert("id".into(), json!(id));
    local.insert("tempid".into(), json!(tempid));
    local.insert("nombre".into(), json!(nombre));
    local.insert("id_user".into(), json!(0));
    if local.get("status").map(Value::is_null).unwrap_or(true) {
        local.insert("status".into(), json!(1));
    }

    guardar_cache(conexion, "asesor", id, None, &local)?;
    encolar_operacion(
        conexion,
        sesion,
        "POST",
        "/api/v1/asesores",
        Some(&payload),
        "asesor",
        Some(id),
    )?;
    auditar_conn(
        conexion,
        sesion,
        "CREAR",
        "asesor",
        id,
        json!({ "tempid": tempid, "offline": true }),
    );
    Ok(Value::Object(local))
}

fn actualizar_asesor_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:editar")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    if let Some(nombre) = datos.get("nombre").and_then(Value::as_str) {
        if nombre.trim().is_empty() {
            return Err(FudError::inprocesable(
                "El nombre del asesor es obligatorio",
            ));
        }
    }
    let mut objeto = leer_cache_entidad_id(conexion, "asesor", id)?
        .ok_or_else(|| FudError::no_encontrado("Asesor no encontrado"))?;
    let permitidos = filtrar_mapa(&datos, ASESOR_UPDATE);
    if permitidos.is_empty() {
        return Err(FudError::inprocesable("No hay campos para actualizar"));
    }
    for (campo, valor) in permitidos {
        objeto.insert(campo, valor);
    }
    guardar_cache(conexion, "asesor", id, None, &objeto)?;

    let mut payload = datos.clone();
    payload.remove("id");
    payload.remove("id_user");
    payload.remove("tempid");
    encolar_operacion(
        conexion,
        sesion,
        "PUT",
        &format!("/api/v1/asesores/{id}"),
        Some(&payload),
        "asesor",
        if id < 0 { Some(id) } else { None },
    )?;
    auditar_conn(conexion, sesion, "ACTUALIZAR", "asesor", id, json!({ "offline": true }));
    Ok(Value::Object(objeto))
}

fn eliminar_asesor_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("asesores:eliminar")?;
    let mut objeto = leer_cache_entidad_id(conexion, "asesor", id)?
        .ok_or_else(|| FudError::no_encontrado("Asesor no encontrado"))?;
    objeto.insert("status".into(), json!(0));
    guardar_cache(conexion, "asesor", id, None, &objeto)?;
    encolar_operacion(
        conexion,
        sesion,
        "DELETE",
        &format!("/api/v1/asesores/{id}"),
        None,
        "asesor",
        if id < 0 { Some(id) } else { None },
    )?;
    auditar_conn(conexion, sesion, "ELIMINAR", "asesor", id, json!({ "offline": true }));
    Ok(Value::Object(objeto))
}

fn normalizar_comparacion(texto: &str) -> String {
    normalizar_espacios_curp(texto).to_lowercase()
}

fn buscar_fud_duplicado_designacion_offline(
    conexion: &Connection,
    nombre: &str,
    cdi: &str,
) -> Result<Option<String>, FudError> {
    let nombre_buscado = normalizar_comparacion(nombre);
    let cdi_buscado = normalizar_comparacion(cdi);
    for (_, _, fud) in leer_cache_entidad(conexion, "fud")? {
        let nombre_fud = normalizar_comparacion(&format!(
            "{} {} {}",
            objeto_valor_texto(&fud, "nombre_victima").unwrap_or_default(),
            objeto_valor_texto(&fud, "apellido1_victima").unwrap_or_default(),
            objeto_valor_texto(&fud, "apellido2_victima").unwrap_or_default()
        ));
        let carpeta =
            normalizar_comparacion(&objeto_valor_texto(&fud, "carpeta_insti").unwrap_or_default());
        let proceso =
            normalizar_comparacion(&objeto_valor_texto(&fud, "proceso_pj").unwrap_or_default());
        if nombre_fud == nombre_buscado && (carpeta == cdi_buscado || proceso == cdi_buscado) {
            let unico = objeto_valor_texto(&fud, "unico").unwrap_or_default();
            return Ok(Some(if unico.trim().is_empty() {
                format!("FUD #{}", objeto_a_i64(&fud, "id").unwrap_or_default())
            } else {
                unico
            }));
        }
    }
    Ok(None)
}

fn crear_fud_offline_desde_designacion(
    conexion: &Connection,
    sesion: &Sesion,
    datos: &Map<String, Value>,
) -> Result<(i64, String), FudError> {
    let victima = datos
        .get("victima")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let cdi = datos
        .get("cdi_nuat_cja_toca")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if victima.is_empty() {
        return Err(FudError::inprocesable(
            "El nombre de la víctima es obligatorio para crear el expediente",
        ));
    }
    if cdi.is_empty() {
        return Err(FudError::inprocesable(
            "Capture CDI / NUAT / CJA / TOCA para validar el expediente",
        ));
    }
    if let Some(unico) = buscar_fud_duplicado_designacion_offline(conexion, victima, cdi)? {
        return Err(FudError::conflicto(format!(
            "Ya existe un expediente en FUDs con el mismo nombre y carpeta de investigación/proceso judicial ({unico})"
        )));
    }
    let mut cuerpo = Map::new();
    cuerpo.insert("nombre_victima".into(), json!(victima));
    cuerpo.insert("carpeta_insti".into(), json!(cdi));
    if let Some(fecha) = datos
        .get("fecha")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
    {
        cuerpo.insert("fecha".into(), json!(fecha));
    }
    if let Some(municipio) = datos
        .get("municipio")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
    {
        cuerpo.insert("municipio_hechos".into(), json!(municipio));
    }
    if let Some(instancia) = datos
        .get("inst_dirige")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
    {
        cuerpo.insert("adscripcion_insti".into(), json!(instancia));
    }
    if let Some(oficio) = datos
        .get("num_oficio_autoridad")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
    {
        cuerpo.insert("oficio_insti".into(), json!(oficio));
    }
    let creado = crear_fud_offline(conexion, sesion, Some(Value::Object(cuerpo)))?;
    let mapa = creado
        .as_object()
        .ok_or_else(|| FudError::interno("El expediente local no tiene datos válidos"))?;
    let id = objeto_a_i64(mapa, "id")
        .ok_or_else(|| FudError::interno("El expediente local no tiene identificador"))?;
    let unico = objeto_valor_texto(mapa, "unico").unwrap_or_default();
    Ok((id, unico))
}

fn crear_designacion_offline(
    conexion: &Connection,
    sesion: &Sesion,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:crear")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let numero_expediente = datos
        .get("numero_expediente")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string);
    datos.remove("numero_expediente");
    let fud_por_numero = if let Some(numero) = numero_expediente.as_deref() {
        let Some(fud) = buscar_fud_por_numero_offline(conexion, numero)? else {
            return Err(FudError::no_encontrado(format!(
                "No se encontró un expediente con el número {numero}"
            )));
        };
        completar_designacion_desde_fud(&mut datos, &fud);
        Some(fud)
    } else {
        None
    };
    let original = datos.clone();

    let fud_id = match original
        .get("fud_id")
        .and_then(valor_a_i64)
        .filter(|valor| *valor != 0)
    {
        Some(fud_id) => {
            let existe = leer_cache_entidad_id(conexion, "fud", fud_id)?.is_some();
            if !existe {
                return Err(FudError::inprocesable("El FUD seleccionado no existe"));
            }
            fud_id
        }
        None => match fud_por_numero.as_ref() {
            Some(fud) => objeto_a_i64(fud, "id")
                .ok_or_else(|| FudError::interno("El expediente local no tiene identificador"))?,
            None => crear_fud_offline_desde_designacion(conexion, sesion, &datos)?.0,
        },
    };
    let fud = match fud_por_numero {
        Some(fud) => fud,
        None => leer_cache_entidad_id(conexion, "fud", fud_id)?
            .ok_or_else(|| FudError::inprocesable("El FUD seleccionado no existe"))?,
    };
    let asesor_candidato = original
        .get("asesor_id")
        .and_then(valor_a_i64)
        .ok_or_else(|| FudError::inprocesable("El asesor es obligatorio"))?;
    let (asesor_id, asesor_nombre, _asesor) = resolver_asesor_cache(conexion, asesor_candidato)?
        .ok_or_else(|| FudError::inprocesable("El asesor seleccionado no existe"))?;

    let id = siguiente_id_temporal(conexion, "designacion")?;
    let mut local = original.clone();
    local.insert("id".into(), json!(id));
    local.insert("asesor_id".into(), json!(asesor_id));
    local.insert("user_id".into(), json!(0));
    local.insert("fud_id".into(), json!(fud_id));
    if local.get("status").map(Value::is_null).unwrap_or(true) {
        local.insert("status".into(), json!(true));
    }
    if local.get("enviado").map(Value::is_null).unwrap_or(true) {
        local.insert("enviado".into(), json!(false));
    }
    if local.get("NameFile").map(Value::is_null).unwrap_or(true) {
        local.insert("NameFile".into(), json!("0"));
    }
    if local
        .get("servidor_publico_asignado")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        local.insert("servidor_publico_asignado".into(), json!(asesor_nombre));
    }
    if local.get("asunto").map(Value::is_null).unwrap_or(true) {
        local.insert("asunto".into(), json!("AA"));
    }
    local.insert(
        "fud_unico".into(),
        fud.get("unico").cloned().unwrap_or(Value::Null),
    );
    local.insert(
        "fud_folio".into(),
        fud.get("folioFUD").cloned().unwrap_or(Value::Null),
    );
    local.insert("victima_nombre".into(), json!(nombre_victima_fud(&fud)));
    local.insert("asesor_nombre".into(), json!(asesor_nombre));
    local.insert("usuario_nombre".into(), json!(sesion.nombre));

    let mut payload = original.clone();
    payload.insert("asesor_id".into(), json!(asesor_id));
    payload.insert("fud_id".into(), json!(fud_id));
    payload.remove("id");
    payload.remove("user_id");

    guardar_cache(conexion, "designacion", id, Some(fud_id), &local)?;
    encolar_operacion(
        conexion,
        sesion,
        "POST",
        "/api/v1/designaciones",
        Some(&payload),
        "designacion",
        Some(id),
    )?;
    auditar_conn(
        conexion,
        sesion,
        "CREAR",
        "designacion",
        id,
        json!({ "fud_id": fud_id, "asesor_id": asesor_id, "offline": true }),
    );
    Ok(Value::Object(local))
}

fn actualizar_designacion_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:editar")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let mut objeto = leer_cache_entidad_id(conexion, "designacion", id)?
        .ok_or_else(|| FudError::no_encontrado("Designación no encontrada"))?;

    let mut asesor_resuelto: Option<(i64, String)> = None;
    if let Some(candidato) = datos.get("asesor_id").and_then(valor_a_i64) {
        let (asesor_id, nombre, _asesor) = resolver_asesor_cache(conexion, candidato)?
            .ok_or_else(|| FudError::inprocesable("El asesor seleccionado no existe"))?;
        datos.insert("asesor_id".into(), json!(asesor_id));
        if datos
            .get("servidor_publico_asignado")
            .map(Value::is_null)
            .unwrap_or(true)
        {
            datos.insert("servidor_publico_asignado".into(), json!(nombre));
        }
        asesor_resuelto = Some((asesor_id, nombre));
    }

    let permitidos = filtrar_mapa(&datos, DESIGNACION_UPDATE);
    if permitidos.is_empty() {
        return Err(FudError::inprocesable("No hay campos para actualizar"));
    }
    for (campo, valor) in permitidos {
        objeto.insert(campo, valor);
    }
    if let Some(fud_id) = objeto_a_i64(&objeto, "fud_id") {
        if let Some(fud) = leer_cache_entidad_id(conexion, "fud", fud_id)? {
            objeto.insert(
                "fud_unico".into(),
                fud.get("unico").cloned().unwrap_or(Value::Null),
            );
            objeto.insert(
                "fud_folio".into(),
                fud.get("folioFUD").cloned().unwrap_or(Value::Null),
            );
            objeto.insert("victima_nombre".into(), json!(nombre_victima_fud(&fud)));
        }
    }
    if let Some((_, nombre)) = asesor_resuelto {
        objeto.insert("asesor_nombre".into(), json!(nombre));
    } else if let Some(asesor_id) = objeto_a_i64(&objeto, "asesor_id") {
        if let Some(nombre) = asesor_nombre_cache(conexion, asesor_id)? {
            objeto.insert("asesor_nombre".into(), json!(nombre));
        }
    }
    if objeto
        .get("usuario_nombre")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        objeto.insert("usuario_nombre".into(), json!(sesion.nombre));
    }

    let padre_id = objeto_a_i64(&objeto, "fud_id");
    guardar_cache(conexion, "designacion", id, padre_id, &objeto)?;

    let mut payload = datos.clone();
    payload.remove("id");
    payload.remove("user_id");
    encolar_operacion(
        conexion,
        sesion,
        "PUT",
        &format!("/api/v1/designaciones/{id}"),
        Some(&payload),
        "designacion",
        if id < 0 { Some(id) } else { None },
    )?;
    auditar_conn(
        conexion,
        sesion,
        "ACTUALIZAR",
        "designacion",
        id,
        json!({ "offline": true }),
    );
    Ok(Value::Object(objeto))
}

fn eliminar_designacion_offline(
    conexion: &Connection,
    sesion: &Sesion,
    id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:eliminar")?;
    let mut objeto = leer_cache_entidad_id(conexion, "designacion", id)?
        .ok_or_else(|| FudError::no_encontrado("Designación no encontrada"))?;
    objeto.insert("status".into(), json!(false));
    let padre_id = objeto_a_i64(&objeto, "fud_id");
    guardar_cache(conexion, "designacion", id, padre_id, &objeto)?;
    encolar_operacion(
        conexion,
        sesion,
        "DELETE",
        &format!("/api/v1/designaciones/{id}"),
        None,
        "designacion",
        if id < 0 { Some(id) } else { None },
    )?;
    auditar_conn(
        conexion,
        sesion,
        "ELIMINAR",
        "designacion",
        id,
        json!({ "offline": true }),
    );
    Ok(Value::Object(objeto))
}

fn crear_documento_offline(
    conexion: &Connection,
    sesion: &Sesion,
    fud_id: i64,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:crear")?;
    let mut datos = cuerpo_objeto(cuerpo)?;
    normalizar_entrada(&mut datos, &[]);
    let fud = leer_cache_entidad_id(conexion, "fud", fud_id)?
        .ok_or_else(|| FudError::no_encontrado("FUD no encontrado"))?;
    let archivo = validar_archivo_documento(&datos)?;
    quitar_campos_archivo(&mut datos);
    // En modo offline la ruta es temporal (`local://fud-doc/...`); al
    // sincronizar con S3 activo se inyecta el archivo local y el servidor
    // genera la clave definitiva en RustFS.
    aplicar_metadatos_documento(&mut datos, archivo.as_ref(), fud_id, false)?;
    let file_path = datos
        .get("file_path")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let name = datos
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let id = siguiente_id_temporal(conexion, "documento")?;

    let mut local = datos.clone();
    local.insert("id".into(), json!(id));
    local.insert("name".into(), json!(name));
    local.insert("file_path".into(), json!(file_path));
    local.insert("fud_id".into(), json!(fud_id));
    local.insert("user_id".into(), json!(0));
    local.insert("created_at".into(), json!(Utc::now().to_rfc3339()));
    if local.get("nombre_doc").map(Value::is_null).unwrap_or(true) {
        local.insert("nombre_doc".into(), json!("DOCUMENTO"));
    }

    // El outbox solo transporta metadatos; el contenido binario permanece en SQLite local.
    let mut payload = filtrar_mapa(
        &datos,
        &["name", "file_path", "nombre_doc", "comentario"],
    );
    if payload
        .get("nombre_doc")
        .map(Value::is_null)
        .unwrap_or(true)
    {
        payload.insert("nombre_doc".into(), json!("DOCUMENTO"));
    }

    if let Some(archivo) = &archivo {
        guardar_archivo_local(conexion, id, fud_id, archivo)?;
    }
    guardar_cache(conexion, "documento", id, Some(fud_id), &local)?;
    encolar_operacion(
        conexion,
        sesion,
        "POST",
        &format!("/api/v1/fuds/{fud_id}/documentos"),
        Some(&payload),
        "documento",
        Some(id),
    )?;
    let mut fud_actualizado = fud;
    let total = contar_documentos_cache(conexion, fud_id)?;
    fud_actualizado.insert("total_documentos".into(), json!(total));
    guardar_cache(conexion, "fud", fud_id, None, &fud_actualizado)?;
    auditar_conn(
        conexion,
        sesion,
        "CREAR",
        "fud_documento",
        id,
        json!({ "fud_id": fud_id, "offline": true }),
    );
    let mut respuesta = Value::Object(local);
    enriquecer_documento_archivo(Some(conexion), &mut respuesta, id, fud_id);
    Ok(respuesta)
}

fn eliminar_documento_offline(
    conexion: &Connection,
    sesion: &Sesion,
    fud_id: i64,
    doc_id: i64,
) -> Result<Value, FudError> {
    sesion.exigir("fud_documentos:eliminar")?;
    let fila: Option<(Option<i64>, String)> = conexion
        .query_row(
            "SELECT padre_id, datos FROM fud_cache WHERE entidad = 'documento' AND id = ?1",
            [doc_id],
            |fila| Ok((fila.get(0)?, fila.get(1)?)),
        )
        .optional()
        .map_err(error_local)?;
    let Some((padre_id, datos)) = fila else {
        return Err(FudError::no_encontrado(
            "Documento no encontrado para el FUD",
        ));
    };
    let mut objeto = match serde_json::from_str::<Value>(&datos) {
        Ok(Value::Object(mapa)) => mapa,
        _ => Map::new(),
    };
    objeto.insert("id".into(), json!(doc_id));
    let fud_del_documento = objeto_a_i64(&objeto, "fud_id").or(padre_id);
    if fud_del_documento != Some(fud_id) {
        return Err(FudError::no_encontrado(
            "Documento no encontrado para el FUD",
        ));
    }
    borrar_cache(conexion, "documento", doc_id)?;
    eliminar_archivo_local(conexion, doc_id, fud_id)?;
    actualizar_total_documentos_cache(conexion, fud_id)?;
    // El borrado del objeto en RustFS (S3) se realiza al sincronizar el DELETE
    // en el manejador online `eliminar_documento_fud`, que lee el file_path
    // desde PostgreSQL antes de eliminar la fila.
    encolar_operacion(
        conexion,
        sesion,
        "DELETE",
        &format!("/api/v1/fuds/{fud_id}/documentos/{doc_id}"),
        None,
        "documento",
        if doc_id < 0 { Some(doc_id) } else { None },
    )?;
    auditar_conn(
        conexion,
        sesion,
        "ELIMINAR",
        "fud_documento",
        doc_id,
        json!({ "fud_id": fud_id, "offline": true }),
    );
    let mut respuesta = Value::Object(objeto);
    aplicar_meta_archivo(&mut respuesta, None);
    Ok(respuesta)
}

fn con_transaccion<F>(conexion: &mut Connection, operacion: F) -> Result<Value, FudError>
where
    F: FnOnce(&Connection) -> Result<Value, FudError>,
{
    let transaccion = conexion.transaction().map_err(error_local)?;
    let resultado = operacion(&transaccion)?;
    transaccion.commit().map_err(error_local)?;
    Ok(resultado)
}

fn atender_offline(
    estado: &EstadoApp,
    sesion: &Sesion,
    metodo: &str,
    ruta: &RutaFud,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    let mut conexion = abrir_local(estado)?;
    let metodo = metodo.trim().to_ascii_uppercase();
    match (metodo.as_str(), ruta) {
        ("GET", RutaFud::Fuds(filtro)) => listar_fuds_offline(&conexion, sesion, filtro),
        ("POST", RutaFud::Fuds(_)) => con_transaccion(&mut conexion, |c| {
            crear_fud_offline(c, sesion, cuerpo)
        }),
        ("GET", RutaFud::Fud(id)) => detalle_fud_offline(&conexion, sesion, *id),
        ("PUT", RutaFud::Fud(id)) => con_transaccion(&mut conexion, |c| {
            actualizar_fud_offline(c, sesion, *id, cuerpo)
        }),
        ("DELETE", RutaFud::Fud(id)) => con_transaccion(&mut conexion, |c| {
            eliminar_fud_offline(c, sesion, *id)
        }),
        (_, RutaFud::FudRegistro(_)) => Err(FudError::inprocesable(
            "Agregar al registro requiere conexión con la base FUD",
        )),
        (_, RutaFud::FudDuplicar(_)) => Err(FudError::inprocesable(
            "Duplicar expediente requiere conexión con la base FUD",
        )),
        (_, RutaFud::DesignacionesExportar(_)) => Err(FudError::inprocesable(
            "La exportación de designaciones requiere conexión con la base FUD",
        )),
        ("GET", RutaFud::FudDocumentos(fud_id)) => {
            listar_documentos_fud_offline(&conexion, sesion, *fud_id)
        }
        ("POST", RutaFud::FudDocumentos(fud_id)) => con_transaccion(&mut conexion, |c| {
            crear_documento_offline(c, sesion, *fud_id, cuerpo)
        }),
        ("DELETE", RutaFud::FudDocumento(fud_id, doc_id)) => con_transaccion(&mut conexion, |c| {
            eliminar_documento_offline(c, sesion, *fud_id, *doc_id)
        }),
        ("GET", RutaFud::FudDocumentoArchivo(fud_id, doc_id)) => {
            leer_archivo_documento_local(&conexion, sesion, *fud_id, *doc_id)
        }
        ("GET", RutaFud::Asesores(filtro)) => listar_asesores_offline(&conexion, sesion, filtro),
        ("POST", RutaFud::Asesores(_)) => con_transaccion(&mut conexion, |c| {
            crear_asesor_offline(c, sesion, cuerpo)
        }),
        ("GET", RutaFud::Asesor(id)) => detalle_asesor_offline(&conexion, sesion, *id),
        ("PUT", RutaFud::Asesor(id)) => con_transaccion(&mut conexion, |c| {
            actualizar_asesor_offline(c, sesion, *id, cuerpo)
        }),
        ("DELETE", RutaFud::Asesor(id)) => con_transaccion(&mut conexion, |c| {
            eliminar_asesor_offline(c, sesion, *id)
        }),
        ("GET", RutaFud::Designaciones(filtro)) => {
            listar_designaciones_offline(&conexion, sesion, filtro)
        }
        ("POST", RutaFud::Designaciones(_)) => con_transaccion(&mut conexion, |c| {
            crear_designacion_offline(c, sesion, cuerpo)
        }),
        ("GET", RutaFud::Designacion(id)) => detalle_designacion_offline(&conexion, sesion, *id),
        ("PUT", RutaFud::Designacion(id)) => con_transaccion(&mut conexion, |c| {
            actualizar_designacion_offline(c, sesion, *id, cuerpo)
        }),
        ("DELETE", RutaFud::Designacion(id)) => con_transaccion(&mut conexion, |c| {
            eliminar_designacion_offline(c, sesion, *id)
        }),
        ("GET", RutaFud::Registros(filtro)) => {
            listar_registros_offline(&conexion, sesion, filtro)
        }
        ("POST", RutaFud::Registros(_)) => con_transaccion(&mut conexion, |c| {
            crear_registro_offline(c, sesion, cuerpo)
        }),
        ("GET", RutaFud::Registro(id_db)) => {
            detalle_registro_offline(&conexion, sesion, *id_db)
        }
        ("PUT", RutaFud::Registro(id_db)) => con_transaccion(&mut conexion, |c| {
            actualizar_registro_offline(c, sesion, *id_db, cuerpo)
        }),
        ("DELETE", RutaFud::Registro(id_db)) => con_transaccion(&mut conexion, |c| {
            eliminar_registro_offline(c, sesion, *id_db)
        }),
        ("GET", RutaFud::RegistrosResumen) => Err(FudError::inprocesable(
            "El resumen de registros requiere conexión con la base FUD",
        )),
        (_, RutaFud::RegistrosExportar(_)) => Err(FudError::inprocesable(
            "La exportación de registros requiere conexión con la base FUD",
        )),
        ("POST", RutaFud::GenerarRegistro(_)) => Err(FudError::inprocesable(
            "Generar registro requiere conexión con la base FUD",
        )),
        (_, RutaFud::RegistroFormato(_, _)) => Err(FudError::inprocesable(
            "Los formatos del registro requieren conexión con la base FUD",
        )),
        (_, RutaFud::HistoAyudas(_))
        | (_, RutaFud::HistoAyuda(_))
        | (_, RutaFud::HistoAyudaRecibo(_))
        | (_, RutaFud::HistoAyudasOpciones)
        | (_, RutaFud::HistoAyudasFuds(_)) => Err(FudError::inprocesable(
            "El historial de ayudas requiere conexión con la base FUD",
        )),
        _ => Err(FudError::solicitud_invalida(
            "Método no permitido para esta ruta",
        )),
    }
}

async fn ejecutar_online(
    estado: &EstadoApp,
    sesion: &Sesion,
    metodo: &str,
    ruta: RutaFud,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    let metodo = metodo.trim().to_ascii_uppercase();

    match (metodo.as_str(), ruta) {
        ("GET", RutaFud::Fuds(filtro)) => listar_fuds(estado, sesion, filtro).await,
        ("POST", RutaFud::Fuds(_)) => crear_fud(estado, sesion, cuerpo).await,
        ("GET", RutaFud::Fud(id)) => detalle_fud(estado, sesion, id).await,
        ("PUT", RutaFud::Fud(id)) => actualizar_fud(estado, sesion, id, cuerpo).await,
        ("DELETE", RutaFud::Fud(id)) => eliminar_fud(estado, sesion, id).await,
        ("POST", RutaFud::FudRegistro(id)) => agregar_fud_a_registro(estado, sesion, id).await,
        ("POST", RutaFud::FudDuplicar(id)) => duplicar_fud(estado, sesion, id).await,
        ("GET", RutaFud::FudDocumentos(fud_id)) => {
            listar_documentos_fud(estado, sesion, fud_id).await
        }
        ("POST", RutaFud::FudDocumentos(fud_id)) => {
            crear_documento_fud(estado, sesion, fud_id, cuerpo).await
        }
        ("DELETE", RutaFud::FudDocumento(fud_id, doc_id)) => {
            eliminar_documento_fud(estado, sesion, fud_id, doc_id).await
        }
        ("GET", RutaFud::FudDocumentoArchivo(fud_id, doc_id)) => {
            obtener_archivo_documento_fud(estado, sesion, fud_id, doc_id).await
        }
        ("GET", RutaFud::Asesores(filtro)) => listar_asesores(estado, sesion, filtro).await,
        ("POST", RutaFud::Asesores(_)) => crear_asesor(estado, sesion, cuerpo).await,
        ("GET", RutaFud::Asesor(id)) => detalle_asesor(estado, sesion, id).await,
        ("PUT", RutaFud::Asesor(id)) => actualizar_asesor(estado, sesion, id, cuerpo).await,
        ("DELETE", RutaFud::Asesor(id)) => eliminar_asesor(estado, sesion, id).await,
        ("GET", RutaFud::Designaciones(filtro)) => {
            listar_designaciones(estado, sesion, filtro).await
        }
        ("POST", RutaFud::Designaciones(_)) => crear_designacion(estado, sesion, cuerpo).await,
        ("GET", RutaFud::Designacion(id)) => detalle_designacion(estado, sesion, id).await,
        ("PUT", RutaFud::Designacion(id)) => {
            actualizar_designacion(estado, sesion, id, cuerpo).await
        }
        ("DELETE", RutaFud::Designacion(id)) => eliminar_designacion(estado, sesion, id).await,
        ("GET", RutaFud::Registros(filtro)) => listar_registros(estado, sesion, filtro).await,
        ("POST", RutaFud::Registros(_)) => crear_registro(estado, sesion, cuerpo).await,
        ("GET", RutaFud::Registro(id_db)) => detalle_registro(estado, sesion, id_db).await,
        ("PUT", RutaFud::Registro(id_db)) => {
            actualizar_registro(estado, sesion, id_db, cuerpo).await
        }
        ("DELETE", RutaFud::Registro(id_db)) => eliminar_registro(estado, sesion, id_db).await,
        ("GET", RutaFud::RegistrosResumen) => resumen_registros(estado, sesion).await,
        ("POST", RutaFud::GenerarRegistro(id_db)) => generar_registro(estado, sesion, id_db).await,
        ("GET", RutaFud::HistoAyudas(filtro)) => {
            listar_histo_ayudas(estado, sesion, filtro).await
        }
        ("POST", RutaFud::HistoAyudas(_)) => crear_histo_ayuda(estado, sesion, cuerpo).await,
        ("GET", RutaFud::HistoAyudasOpciones) => opciones_histo_ayudas(estado, sesion).await,
        ("GET", RutaFud::HistoAyudasFuds(filtro)) => {
            buscar_fuds_histo_ayudas(estado, sesion, filtro).await
        }
        ("GET", RutaFud::HistoAyuda(id)) => detalle_histo_ayuda(estado, sesion, id).await,
        ("PUT", RutaFud::HistoAyuda(id)) => {
            actualizar_histo_ayuda(estado, sesion, id, cuerpo).await
        }
        ("DELETE", RutaFud::HistoAyuda(id)) => eliminar_histo_ayuda(estado, sesion, id).await,
        ("GET", RutaFud::Configuracion) => obtener_configuracion_fud(estado, sesion).await,
        ("PUT", RutaFud::Configuracion) => {
            guardar_configuracion_fud(estado, sesion, cuerpo).await
        }
        ("POST", RutaFud::ConfiguracionProbar) => {
            probar_configuracion_fud(estado, sesion, cuerpo).await
        }
        ("POST", RutaFud::ConfiguracionS3Probar) => {
            probar_configuracion_s3(estado, sesion, cuerpo).await
        }
        _ => Err(FudError::solicitud_invalida(
            "Método no permitido para esta ruta",
        )),
    }
}

// ---------------------------------------------------------------------------
// Actualización de la caché tras operaciones online
// ---------------------------------------------------------------------------

fn cachear_fud_online(
    conexion: &Connection,
    sesion: &Sesion,
    elemento: &Value,
) -> Result<(), FudError> {
    let Some(objeto) = elemento.as_object() else {
        return Ok(());
    };
    let Some(id) = objeto_a_i64(objeto, "id") else {
        return Ok(());
    };
    let mut copia = objeto.clone();
    copia.remove("documentos");
    copia.remove("designacion_activa");
    if !copia.contains_key("usuario_nombre") {
        copia.insert("usuario_nombre".into(), json!(sesion.nombre));
    }
    let mut combinado = leer_cache_entidad_id(conexion, "fud", id)?.unwrap_or_default();
    for (campo, valor) in copia {
        combinado.insert(campo, valor);
    }
    guardar_cache(conexion, "fud", id, None, &combinado)
}

fn cachear_asesor_online(conexion: &Connection, elemento: &Value) -> Result<(), FudError> {
    let Some(objeto) = elemento.as_object() else {
        return Ok(());
    };
    let Some(id) = objeto_a_i64(objeto, "id") else {
        return Ok(());
    };
    let mut combinado = leer_cache_entidad_id(conexion, "asesor", id)?.unwrap_or_default();
    for (campo, valor) in objeto {
        combinado.insert(campo.clone(), valor.clone());
    }
    guardar_cache(conexion, "asesor", id, None, &combinado)
}

fn cachear_designacion_online(
    conexion: &Connection,
    sesion: &Sesion,
    elemento: &Value,
) -> Result<(), FudError> {
    let Some(objeto) = elemento.as_object() else {
        return Ok(());
    };
    let Some(id) = objeto_a_i64(objeto, "id") else {
        return Ok(());
    };
    let mut combinado = leer_cache_entidad_id(conexion, "designacion", id)?.unwrap_or_default();
    for (campo, valor) in objeto {
        combinado.insert(campo.clone(), valor.clone());
    }
    if !combinado.contains_key("usuario_nombre") {
        combinado.insert("usuario_nombre".into(), json!(sesion.nombre));
    }
    let padre = objeto_a_i64(&combinado, "fud_id");
    guardar_cache(conexion, "designacion", id, padre, &combinado)
}

fn cachear_documento_online(
    conexion: &Connection,
    elemento: &Value,
    padre_default: Option<i64>,
) -> Result<Option<i64>, FudError> {
    let Some(objeto) = elemento.as_object() else {
        return Ok(padre_default);
    };
    let Some(id) = objeto_a_i64(objeto, "id") else {
        return Ok(padre_default);
    };
    let mut combinado = leer_cache_entidad_id(conexion, "documento", id)?.unwrap_or_default();
    for (campo, valor) in objeto {
        combinado.insert(campo.clone(), valor.clone());
    }
    let fud_id = objeto_a_i64(&combinado, "fud_id").or(padre_default);
    if let Some(fud_id) = fud_id {
        combinado.insert("fud_id".into(), json!(fud_id));
    }
    guardar_cache(conexion, "documento", id, fud_id, &combinado)?;
    Ok(fud_id)
}

fn cachear_registro_online(
    conexion: &Connection,
    elemento: &Value,
) -> Result<(), FudError> {
    let Some(objeto) = elemento.as_object() else {
        return Ok(());
    };
    let Some(id_db) = objeto_a_i64(objeto, "id_db") else {
        return Ok(());
    };
    let mut combinado = leer_cache_registro(conexion, id_db)?.unwrap_or_default();
    for (campo, valor) in objeto {
        combinado.insert(campo.clone(), valor.clone());
    }
    guardar_cache_registro(conexion, id_db, &combinado)
}

fn cachear_respuesta_online(
    estado: &EstadoApp,
    sesion: &Sesion,
    metodo: &str,
    ruta: &RutaFud,
    respuesta: &Value,
) {
    if let Err(error) = intentar_cachear_respuesta_online(estado, sesion, metodo, ruta, respuesta) {
        eprintln!(
            "[FUD] no se pudo actualizar la caché local: {}",
            error.mensaje
        );
    }
}

fn intentar_cachear_respuesta_online(
    estado: &EstadoApp,
    sesion: &Sesion,
    metodo: &str,
    ruta: &RutaFud,
    respuesta: &Value,
) -> Result<(), FudError> {
    let conexion = abrir_local(estado)?;
    let metodo = metodo.trim().to_ascii_uppercase();
    match (metodo.as_str(), ruta) {
        ("GET", RutaFud::Fuds(_)) => {
            if let Some(elementos) = respuesta.get("elementos").and_then(Value::as_array) {
                for elemento in elementos {
                    cachear_fud_online(&conexion, sesion, elemento)?;
                }
            }
        }
        ("GET", RutaFud::Fud(id)) => {
            if let Some(objeto) = respuesta.as_object() {
                let fud_id = objeto_a_i64(objeto, "id").unwrap_or(*id);
                if let Some(documentos) = objeto.get("documentos").and_then(Value::as_array) {
                    for documento in documentos {
                        cachear_documento_online(&conexion, documento, Some(fud_id))?;
                    }
                }
                if let Some(designacion) = objeto.get("designacion_activa") {
                    if designacion.is_object() {
                        cachear_designacion_online(&conexion, sesion, designacion)?;
                    }
                }
                let mut copia = objeto.clone();
                copia.remove("documentos");
                copia.remove("designacion_activa");
                cachear_fud_online(&conexion, sesion, &Value::Object(copia))?;
            }
        }
        ("POST", RutaFud::Fuds(_))
        | ("PUT", RutaFud::Fud(_))
        | ("DELETE", RutaFud::Fud(_)) => {
            cachear_fud_online(&conexion, sesion, respuesta)?;
        }
        ("GET", RutaFud::FudDocumentos(fud_id)) => {
            if let Some(elementos) = respuesta.get("elementos").and_then(Value::as_array) {
                for elemento in elementos {
                    cachear_documento_online(&conexion, elemento, Some(*fud_id))?;
                }
            }
        }
        ("POST", RutaFud::FudDocumentos(fud_id)) => {
            let fud_id = cachear_documento_online(&conexion, respuesta, Some(*fud_id))?;
            if let Some(fud_id) = fud_id {
                actualizar_total_documentos_cache(&conexion, fud_id)?;
            }
        }
        ("DELETE", RutaFud::FudDocumento(fud_id, doc_id)) => {
            let id = respuesta
                .get("id")
                .and_then(valor_a_i64)
                .unwrap_or(*doc_id);
            borrar_cache(&conexion, "documento", id)?;
            let fud_id_respuesta = respuesta
                .get("fud_id")
                .and_then(valor_a_i64)
                .unwrap_or(*fud_id);
            actualizar_total_documentos_cache(&conexion, fud_id_respuesta)?;
        }
        ("GET", RutaFud::Asesores(_)) => {
            if let Some(elementos) = respuesta.get("elementos").and_then(Value::as_array) {
                for elemento in elementos {
                    cachear_asesor_online(&conexion, elemento)?;
                }
            }
        }
        ("POST", RutaFud::Asesores(_))
        | ("PUT", RutaFud::Asesor(_))
        | ("DELETE", RutaFud::Asesor(_)) => {
            cachear_asesor_online(&conexion, respuesta)?;
        }
        ("GET", RutaFud::Designaciones(_)) => {
            if let Some(elementos) = respuesta.get("elementos").and_then(Value::as_array) {
                for elemento in elementos {
                    cachear_designacion_online(&conexion, sesion, elemento)?;
                }
            }
        }
        ("POST", RutaFud::Designaciones(_))
        | ("PUT", RutaFud::Designacion(_))
        | ("DELETE", RutaFud::Designacion(_)) => {
            cachear_designacion_online(&conexion, sesion, respuesta)?;
        }
        ("GET", RutaFud::Asesor(_)) => {
            cachear_asesor_online(&conexion, respuesta)?;
        }
        ("GET", RutaFud::Designacion(_)) => {
            cachear_designacion_online(&conexion, sesion, respuesta)?;
        }
        ("GET", RutaFud::Registros(_)) => {
            if let Some(elementos) = respuesta.get("elementos").and_then(Value::as_array) {
                for elemento in elementos {
                    cachear_registro_online(&conexion, elemento)?;
                }
            }
        }
        ("GET", RutaFud::Registro(_))
        | ("POST", RutaFud::Registros(_))
        | ("PUT", RutaFud::Registro(_)) => {
            cachear_registro_online(&conexion, respuesta)?;
        }
        ("DELETE", RutaFud::Registro(id_db)) => {
            let id_db = respuesta
                .get("id_db")
                .and_then(valor_a_i64)
                .unwrap_or(*id_db);
            borrar_cache(&conexion, "registro", id_db)?;
        }
        _ => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Sincronización de la cola offline
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct FilaOutbox {
    id: i64,
    metodo: String,
    ruta: String,
    cuerpo: Option<String>,
    entidad: String,
    temp_id: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
struct MapaIds {
    temp_ref: Option<i64>,
    real_id: i64,
    real_ref: Option<i64>,
}

fn cargar_mapa_ids(
    conexion: &Connection,
) -> Result<HashMap<String, HashMap<i64, MapaIds>>, FudError> {
    let mut sentencia = conexion
        .prepare("SELECT entidad, temp_id, temp_ref, real_id, real_ref FROM fud_id_map")
        .map_err(error_local)?;
    let filas = sentencia
        .query_map([], |fila| {
            Ok((
                fila.get::<_, String>(0)?,
                fila.get::<_, i64>(1)?,
                fila.get::<_, Option<i64>>(2)?,
                fila.get::<_, i64>(3)?,
                fila.get::<_, Option<i64>>(4)?,
            ))
        })
        .map_err(error_local)?;
    let mut mapas: HashMap<String, HashMap<i64, MapaIds>> = HashMap::new();
    for fila in filas {
        let (entidad, temp_id, temp_ref, real_id, real_ref) = fila.map_err(error_local)?;
        mapas.entry(entidad).or_default().insert(
            temp_id,
            MapaIds {
                temp_ref,
                real_id,
                real_ref,
            },
        );
    }
    Ok(mapas)
}

fn reescribir_ruta(ruta: &str, mapas: &HashMap<String, HashMap<i64, MapaIds>>) -> String {
    let (camino, consulta) = match ruta.split_once('?') {
        Some((camino, consulta)) => (camino, Some(consulta)),
        None => (ruta, None),
    };
    let mut partes: Vec<String> = camino.split('/').map(str::to_string).collect();
    if partes.len() > 4 {
        let recurso = partes[3].clone();
        match recurso.as_str() {
            "fuds" => {
                if let Ok(id) = partes[4].parse::<i64>() {
                    if let Some(mapa) = mapas.get("fud").and_then(|mapa| mapa.get(&id)) {
                        partes[4] = mapa.real_id.to_string();
                    }
                }
                if partes.len() > 6 && partes[5] == "documentos" {
                    if let Ok(doc_id) = partes[6].parse::<i64>() {
                        if let Some(mapa) = mapas.get("documento").and_then(|mapa| mapa.get(&doc_id)) {
                            partes[6] = mapa.real_id.to_string();
                        }
                    }
                }
            }
            "asesores" => {
                if let Ok(id) = partes[4].parse::<i64>() {
                    if let Some(mapa) = mapas.get("asesor").and_then(|mapa| mapa.get(&id)) {
                        partes[4] = mapa.real_id.to_string();
                    }
                }
            }
            "designaciones" => {
                if let Ok(id) = partes[4].parse::<i64>() {
                    if let Some(mapa) = mapas.get("designacion").and_then(|mapa| mapa.get(&id)) {
                        partes[4] = mapa.real_id.to_string();
                    }
                }
            }
            "registros" => {
                if let Ok(id) = partes[4].parse::<i64>() {
                    if let Some(mapa) = mapas.get("registro").and_then(|mapa| mapa.get(&id)) {
                        partes[4] = mapa.real_id.to_string();
                    }
                }
            }
            _ => {}
        }
    }
    let mut salida = partes.join("/");
    if let Some(consulta) = consulta {
        salida.push('?');
        salida.push_str(consulta);
    }
    salida
}

fn buscar_real_ref_asesor(
    mapas: &HashMap<String, HashMap<i64, MapaIds>>,
    candidato: i64,
) -> Option<i64> {
    let mapa = mapas.get("asesor")?;
    for (temp_id, info) in mapa {
        if info.temp_ref == Some(candidato) || *temp_id == candidato {
            return Some(info.real_ref.unwrap_or(info.real_id));
        }
    }
    None
}

fn reescribir_valor(valor: &mut Value, mapas: &HashMap<String, HashMap<i64, MapaIds>>) {
    match valor {
        Value::Object(mapa) => {
            if let Some(fud_id) = mapa.get("fud_id").and_then(valor_a_i64) {
                if let Some(info) = mapas.get("fud").and_then(|mapa| mapa.get(&fud_id)) {
                    mapa.insert("fud_id".into(), json!(info.real_id));
                }
            }
            if let Some(asesor_id) = mapa.get("asesor_id").and_then(valor_a_i64) {
                if let Some(real_ref) = buscar_real_ref_asesor(mapas, asesor_id) {
                    mapa.insert("asesor_id".into(), json!(real_ref));
                }
            }
            for hijo in mapa.values_mut() {
                if hijo.is_object() || hijo.is_array() {
                    reescribir_valor(hijo, mapas);
                }
            }
        }
        Value::Array(elementos) => {
            for elemento in elementos {
                if elemento.is_object() || elemento.is_array() {
                    reescribir_valor(elemento, mapas);
                }
            }
        }
        _ => {}
    }
}

fn reescribir_cuerpo(
    cuerpo: Option<String>,
    mapas: &HashMap<String, HashMap<i64, MapaIds>>,
) -> Option<String> {
    let texto = cuerpo?;
    let mut valor: Value = match serde_json::from_str(&texto) {
        Ok(valor) => valor,
        Err(_) => return Some(texto),
    };
    reescribir_valor(&mut valor, mapas);
    Some(valor.to_string())
}

fn extraer_fud_id_ruta(ruta: &str) -> Option<i64> {
    let camino = ruta.split('?').next().unwrap_or(ruta);
    let segmentos: Vec<&str> = camino.split('/').filter(|valor| !valor.is_empty()).collect();
    if segmentos.len() >= 4 && segmentos[0] == "api" && segmentos[2] == "fuds" {
        segmentos[3].parse().ok()
    } else {
        None
    }
}

fn extraer_doc_id_ruta(ruta: &str) -> Option<i64> {
    let camino = ruta.split('?').next().unwrap_or(ruta);
    let segmentos: Vec<&str> = camino.split('/').filter(|valor| !valor.is_empty()).collect();
    if segmentos.len() >= 6
        && segmentos[0] == "api"
        && segmentos[2] == "fuds"
        && segmentos[4] == "documentos"
    {
        segmentos[5].parse().ok()
    } else {
        None
    }
}

fn extraer_registro_id_ruta(ruta: &str) -> Option<i64> {
    let camino = ruta.split('?').next().unwrap_or(ruta);
    let segmentos: Vec<&str> = camino.split('/').filter(|valor| !valor.is_empty()).collect();
    if segmentos.len() >= 4 && segmentos[0] == "api" && segmentos[2] == "registros" {
        segmentos[3].parse().ok()
    } else {
        None
    }
}

fn insertar_respuesta_cache(
    conexion: &Connection,
    sesion: &Sesion,
    entidad: &str,
    id: i64,
    padre_forzado: Option<i64>,
    objeto: &Map<String, Value>,
) -> Result<(), FudError> {
    if entidad == "registro" {
        let mut combinado = leer_cache_registro(conexion, id)?.unwrap_or_default();
        for (campo, valor) in objeto {
            combinado.insert(campo.clone(), valor.clone());
        }
        return guardar_cache_registro(conexion, id, &combinado);
    }
    let mut combinado = leer_cache_entidad_id(conexion, entidad, id)?.unwrap_or_default();
    for (campo, valor) in objeto {
        combinado.insert(campo.clone(), valor.clone());
    }
    combinado.insert("id".into(), json!(id));
    if entidad == "fud" && !combinado.contains_key("usuario_nombre") {
        combinado.insert("usuario_nombre".into(), json!(sesion.nombre));
    }
    if entidad == "designacion" && !combinado.contains_key("usuario_nombre") {
        combinado.insert("usuario_nombre".into(), json!(sesion.nombre));
    }
    let padre = padre_forzado.or_else(|| match entidad {
        "documento" | "designacion" => objeto_a_i64(&combinado, "fud_id"),
        _ => None,
    });
    if entidad == "documento" {
        if let Some(padre) = padre {
            combinado.insert("fud_id".into(), json!(padre));
        }
    }
    guardar_cache(conexion, entidad, id, padre, &combinado)
}

fn remapear_fud_en_cache(
    conexion: &Connection,
    temp_id: i64,
    real_id: i64,
    respuesta: &Map<String, Value>,
) -> Result<(), FudError> {
    for (doc_id, padre, mut documento) in leer_cache_entidad(conexion, "documento")? {
        if padre == Some(temp_id) || objeto_a_i64(&documento, "fud_id") == Some(temp_id) {
            documento.insert("fud_id".into(), json!(real_id));
            guardar_cache(conexion, "documento", doc_id, Some(real_id), &documento)?;
        }
    }
    for (des_id, padre, mut designacion) in leer_cache_entidad(conexion, "designacion")? {
        if padre == Some(temp_id) || objeto_a_i64(&designacion, "fud_id") == Some(temp_id) {
            designacion.insert("fud_id".into(), json!(real_id));
            if let Some(unico) = respuesta.get("unico") {
                designacion.insert("fud_unico".into(), unico.clone());
            }
            if let Some(folio) = respuesta.get("folioFUD") {
                designacion.insert("fud_folio".into(), folio.clone());
            }
            designacion.insert(
                "victima_nombre".into(),
                json!(nombre_victima_fud(respuesta)),
            );
            guardar_cache(conexion, "designacion", des_id, Some(real_id), &designacion)?;
        }
    }
    conexion
        .execute(
            "UPDATE fud_documento_archivo
             SET fud_id = ?1, actualizado_en = datetime('now')
             WHERE fud_id = ?2",
            params![real_id, temp_id],
        )
        .map_err(error_local)?;
    Ok(())
}

fn remapear_archivo_documento_en_cache(
    conexion: &Connection,
    temp_doc_id: i64,
    real_doc_id: i64,
    fud_id: Option<i64>,
) -> Result<(), FudError> {
    match fud_id {
        Some(fud_id) => {
            conexion
                .execute(
                    "UPDATE OR REPLACE fud_documento_archivo
                     SET documento_id = ?1, fud_id = ?2, actualizado_en = datetime('now')
                     WHERE documento_id = ?3",
                    params![real_doc_id, fud_id, temp_doc_id],
                )
                .map_err(error_local)?;
        }
        None => {
            conexion
                .execute(
                    "UPDATE OR REPLACE fud_documento_archivo
                     SET documento_id = ?1, actualizado_en = datetime('now')
                     WHERE documento_id = ?2",
                    params![real_doc_id, temp_doc_id],
                )
                .map_err(error_local)?;
        }
    }
    Ok(())
}

fn remapear_asesor_en_cache(
    conexion: &Connection,
    temp_id: i64,
    real_id: i64,
    real_ref: Option<i64>,
    respuesta: &Map<String, Value>,
) -> Result<(), FudError> {
    let asesor_id_real = real_ref.unwrap_or(real_id);
    let nombre = objeto_texto(respuesta, "nombre").map(str::to_string);
    for (des_id, padre, mut designacion) in leer_cache_entidad(conexion, "designacion")? {
        if objeto_a_i64(&designacion, "asesor_id") == Some(temp_id) {
            designacion.insert("asesor_id".into(), json!(asesor_id_real));
            if let Some(nombre) = &nombre {
                designacion.insert("asesor_nombre".into(), json!(nombre));
            }
            guardar_cache(conexion, "designacion", des_id, padre, &designacion)?;
        }
    }
    Ok(())
}

fn aplicar_exito_sync(
    conexion: &Connection,
    sesion: &Sesion,
    fila: &FilaOutbox,
    respuesta: &Value,
) -> Result<(), FudError> {
    let metodo = fila.metodo.trim().to_ascii_uppercase();
    let entidad = fila.entidad.as_str();

    if metodo == "POST" {
        if let Some(temp_id) = fila.temp_id.filter(|valor| *valor < 0) {
            let objeto_respuesta = respuesta.as_object().ok_or_else(|| {
                FudError::interno("La respuesta del servidor no es un objeto JSON")
            })?;
            let campo_id = if entidad == "registro" { "id_db" } else { "id" };
            let real_id = objeto_a_i64(objeto_respuesta, campo_id).ok_or_else(|| {
                FudError::interno("La respuesta del servidor no incluye el identificador")
            })?;
            let real_ref = if entidad == "asesor" {
                objeto_a_i64(objeto_respuesta, "tempid")
            } else {
                None
            };
            let created_at_documento = if entidad == "documento" {
                leer_cache_entidad_id(conexion, "documento", temp_id)?
                    .and_then(|documento| {
                        documento
                            .get("created_at")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .filter(|valor| !valor.trim().is_empty())
            } else {
                None
            };
            conexion
                .execute(
                    "INSERT INTO fud_id_map(entidad, temp_id, temp_ref, real_id, real_ref)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(entidad, temp_id) DO UPDATE SET
                        temp_ref = excluded.temp_ref,
                        real_id = excluded.real_id,
                        real_ref = excluded.real_ref",
                    params![
                        entidad,
                        temp_id,
                        if entidad == "asesor" {
                            Some(temp_id)
                        } else {
                            None
                        },
                        real_id,
                        real_ref,
                    ],
                )
                .map_err(error_local)?;
            borrar_cache(conexion, entidad, temp_id)?;
            match entidad {
                "fud" => remapear_fud_en_cache(conexion, temp_id, real_id, objeto_respuesta)?,
                "asesor" => {
                    remapear_asesor_en_cache(conexion, temp_id, real_id, real_ref, objeto_respuesta)?
                }
                "documento" => remapear_archivo_documento_en_cache(
                    conexion,
                    temp_id,
                    real_id,
                    objeto_a_i64(objeto_respuesta, "fud_id"),
                )?,
                _ => {}
            }
            // Al remapear un documento offline conservamos la fecha de alta local
            // si la respuesta del servidor no la trae; si la trae, prevalece la oficial.
            let objeto_respuesta_con_fecha;
            let objeto_respuesta = if entidad == "documento" {
                let tiene_created_at = objeto_respuesta
                    .get("created_at")
                    .and_then(Value::as_str)
                    .map(|valor| !valor.trim().is_empty())
                    .unwrap_or(false);
                match (tiene_created_at, created_at_documento.as_deref()) {
                    (false, Some(created_at)) => {
                        let mut copia = objeto_respuesta.clone();
                        copia.insert("created_at".into(), json!(created_at));
                        objeto_respuesta_con_fecha = copia;
                        &objeto_respuesta_con_fecha
                    }
                    _ => objeto_respuesta,
                }
            } else {
                objeto_respuesta
            };
            let padre_forzado = match entidad {
                "documento" | "designacion" => objeto_a_i64(objeto_respuesta, "fud_id"),
                _ => None,
            };
            insertar_respuesta_cache(
                conexion,
                sesion,
                entidad,
                real_id,
                padre_forzado,
                objeto_respuesta,
            )?;
            if entidad == "documento" {
                if let Some(fud_id) = objeto_a_i64(objeto_respuesta, "fud_id") {
                    actualizar_total_documentos_cache(conexion, fud_id)?;
                }
            }
            if entidad == "fud" {
                if let Some(mut fud) = leer_cache_entidad_id(conexion, "fud", real_id)? {
                    let total = contar_documentos_cache(conexion, real_id)?;
                    fud.insert("total_documentos".into(), json!(total));
                    if fud
                        .get("usuario_nombre")
                        .map(Value::is_null)
                        .unwrap_or(true)
                    {
                        fud.insert("usuario_nombre".into(), json!(sesion.nombre));
                    }
                    guardar_cache(conexion, "fud", real_id, None, &fud)?;
                }
            }
            return Ok(());
        }
    }

    if metodo == "DELETE" && entidad == "documento" {
        let doc_id = respuesta
            .get("id")
            .and_then(valor_a_i64)
            .or(fila.temp_id)
            .or_else(|| extraer_doc_id_ruta(&fila.ruta));
        let fud_id = respuesta
            .get("fud_id")
            .and_then(valor_a_i64)
            .or_else(|| extraer_fud_id_ruta(&fila.ruta));
        if let Some(doc_id) = doc_id {
            borrar_cache(conexion, "documento", doc_id)?;
            if let Some(fud_id) = fud_id {
                eliminar_archivo_local(conexion, doc_id, fud_id)?;
            }
        }
        if let Some(fud_id) = fud_id {
            actualizar_total_documentos_cache(conexion, fud_id)?;
        }
        return Ok(());
    }

    if metodo == "DELETE" && entidad == "registro" {
        let id_db = respuesta
            .get("id_db")
            .and_then(valor_a_i64)
            .or_else(|| extraer_registro_id_ruta(&fila.ruta))
            .or(fila.temp_id);
        if let Some(id_db) = id_db {
            borrar_cache(conexion, "registro", id_db)?;
        }
        return Ok(());
    }

    if let Some(objeto) = respuesta.as_object() {
        let campo_id = if entidad == "registro" { "id_db" } else { "id" };
        if let Some(id) = objeto_a_i64(objeto, campo_id) {
            let padre_forzado = match entidad {
                "documento" | "designacion" => objeto_a_i64(objeto, "fud_id"),
                _ => None,
            };
            insertar_respuesta_cache(conexion, sesion, entidad, id, padre_forzado, objeto)?;
            if entidad == "documento" {
                if let Some(fud_id) = objeto_a_i64(objeto, "fud_id") {
                    actualizar_total_documentos_cache(conexion, fud_id)?;
                }
            }
        }
    }
    Ok(())
}

fn contar_cola_local(conexion: &Connection, usuario_id: &str) -> Result<(i64, i64), FudError> {
    let pendientes: i64 = conexion
        .query_row(
            "SELECT count(*) FROM fud_outbox
             WHERE usuario_id = ?1 AND estado IN ('PENDIENTE', 'ENVIANDO')",
            params![usuario_id],
            |fila| fila.get(0),
        )
        .map_err(error_local)?;
    let conflictos: i64 = conexion
        .query_row(
            "SELECT count(*) FROM fud_outbox WHERE usuario_id = ?1 AND estado = 'CONFLICTO'",
            params![usuario_id],
            |fila| fila.get(0),
        )
        .map_err(error_local)?;
    Ok((pendientes, conflictos))
}

fn estado_sincronizacion_local(
    conexion: &Connection,
    configurada: bool,
    usuario_id: &str,
) -> Result<Value, FudError> {
    let (pendientes, conflictos) = contar_cola_local(conexion, usuario_id)?;
    let fuera_de_linea = leer_meta_fud(conexion, "fuera_de_linea").as_deref() == Some("1");
    let ultimo_error = leer_meta_fud(conexion, "ultimo_error").filter(|valor| !valor.is_empty());
    let ultima_sync = leer_meta_fud(conexion, "ultima_sync").filter(|valor| !valor.is_empty());
    Ok(json!({
        "configurada": configurada,
        "fuera_de_linea": fuera_de_linea,
        "pendientes": pendientes,
        "conflictos": conflictos,
        "ultimo_error": ultimo_error,
        "ultima_sync": ultima_sync,
    }))
}

async fn estado_sincronizacion(
    estado: &EstadoApp,
    sesion: &Sesion,
) -> Result<Value, FudError> {
    let configurada = leer_configuracion_fud(estado)
        .map(|config| config.activo)
        .unwrap_or(false);
    let conexion = abrir_local(estado)?;
    estado_sincronizacion_local(&conexion, configurada, &sesion.usuario_id)
}

fn estado_cola_para_atender(estado: &EstadoApp, sesion: &Sesion) -> Option<(bool, i64, i64)> {
    let conexion = abrir_local(estado).ok()?;
    let (pendientes, conflictos) = contar_cola_local(&conexion, &sesion.usuario_id).ok()?;
    let offline = leer_meta_fud(&conexion, "fuera_de_linea").as_deref() == Some("1");
    Some((offline, pendientes, conflictos))
}

async fn probar_conectividad_fud(estado: &EstadoApp) -> Result<(), FudError> {
    let config = leer_configuracion_fud(estado)?;
    if !config.activo {
        return Err(FudError::sin_conexion(
            "La base de datos FUD no está configurada; capture la conexión en Configuración",
        ));
    }
    if let Some(pool) = estado.fud_db.read().await.clone() {
        if sqlx::query("SELECT 1").execute(&pool).await.is_ok() {
            return Ok(());
        }
        reemplazar_pool(estado, None).await;
    }
    let pool = conectar_configuracion_fud(&config).await?;
    let mut guardia = estado.fud_db.write().await;
    if guardia.is_none() {
        *guardia = Some(pool);
    }
    Ok(())
}

fn siguiente_operacion(
    estado: &EstadoApp,
    usuario_id: &str,
) -> Result<Option<FilaOutbox>, FudError> {
    let conexion = abrir_local(estado)?;
    let fila: Option<FilaOutbox> = conexion
        .query_row(
            "SELECT id, metodo, ruta, cuerpo, entidad, temp_id
             FROM fud_outbox
             WHERE usuario_id = ?1 AND estado = 'PENDIENTE'
             ORDER BY id ASC LIMIT 1",
            params![usuario_id],
            |fila| {
                Ok(FilaOutbox {
                    id: fila.get(0)?,
                    metodo: fila.get(1)?,
                    ruta: fila.get(2)?,
                    cuerpo: fila.get(3)?,
                    entidad: fila.get(4)?,
                    temp_id: fila.get(5)?,
                })
            },
        )
        .optional()
        .map_err(error_local)?;
    if let Some(fila) = &fila {
        conexion
            .execute(
                "UPDATE fud_outbox SET estado = 'ENVIANDO', actualizado_en = datetime('now')
                 WHERE id = ?1",
                params![fila.id],
            )
            .map_err(error_local)?;
    }
    Ok(fila)
}

fn reescribir_fila_outbox(estado: &EstadoApp, fila: &FilaOutbox) -> Result<FilaOutbox, FudError> {
    let conexion = abrir_local(estado)?;
    let mapas = cargar_mapa_ids(&conexion)?;
    let ruta = reescribir_ruta(&fila.ruta, &mapas);
    let cuerpo = reescribir_cuerpo(fila.cuerpo.clone(), &mapas);
    conexion
        .execute(
            "UPDATE fud_outbox SET ruta = ?1, cuerpo = ?2, actualizado_en = datetime('now')
             WHERE id = ?3",
            params![&ruta, &cuerpo, fila.id],
        )
        .map_err(error_local)?;
    let mut nueva = fila.clone();
    nueva.ruta = ruta;
    nueva.cuerpo = cuerpo;
    Ok(nueva)
}

fn preparar_cuerpo_documento_sync(
    estado: &EstadoApp,
    fila: &FilaOutbox,
) -> Result<Option<Value>, FudError> {
    let cuerpo_parseado: Option<Value> = fila
        .cuerpo
        .as_ref()
        .and_then(|texto| serde_json::from_str(texto).ok());
    let metodo = fila.metodo.trim().to_ascii_uppercase();
    if metodo != "POST" || fila.entidad != "documento" {
        return Ok(cuerpo_parseado);
    }
    let conexion = abrir_local(estado)?;
    if !s3_activo_en_conexion(&conexion) {
        return Ok(cuerpo_parseado);
    }
    let Some(temp_id) = fila.temp_id else {
        return Ok(cuerpo_parseado);
    };
    let blob: Option<(String, String, Vec<u8>)> = conexion
        .query_row(
            "SELECT nombre, mime, contenido FROM fud_documento_archivo WHERE documento_id = ?1",
            params![temp_id],
            |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?)),
        )
        .optional()
        .map_err(error_local)?;
    let Some(Value::Object(mut objeto)) = cuerpo_parseado else {
        if blob.is_some() {
            return Err(FudError::conflicto(
                "El documento pendiente no tiene metadatos válidos para sincronizar con RustFS (S3)",
            ));
        }
        return Ok(cuerpo_parseado);
    };
    match blob {
        Some((nombre, mime, contenido)) => {
            // El binario nunca se persiste en el outbox; se inyecta sólo en el
            // cuerpo en memoria justo antes de enviarlo al servidor.
            objeto.insert("archivo_base64".into(), json!(STANDARD.encode(&contenido)));
            objeto.insert("archivo_mime".into(), json!(mime));
            objeto.insert("archivo_nombre".into(), json!(nombre));
        }
        None => {
            let file_path = objeto
                .get("file_path")
                .and_then(Value::as_str)
                .unwrap_or("");
            if es_file_path_local(file_path) {
                return Err(FudError::conflicto(
                    "No se encontró el archivo local del documento pendiente para sincronizar con RustFS (S3)",
                ));
            }
        }
    }
    Ok(Some(Value::Object(objeto)))
}

async fn sincronizar_cola(
    estado: &EstadoApp,
    sesion: &Sesion,
    reiniciar_conflictos: bool,
    verificar_conectividad: bool,
) -> Result<Value, FudError> {
    let _guardia = CANDADO_SYNC_FUD.lock().await;
    let configurada = leer_configuracion_fud(estado)
        .map(|config| config.activo)
        .unwrap_or(false);

    let (pendientes_iniciales, conflictos_iniciales) = {
        let conexion = abrir_local(estado)?;
        contar_cola_local(&conexion, &sesion.usuario_id)?
    };
    let mut sincronizados: i64 = 0;

    if pendientes_iniciales == 0 && conflictos_iniciales == 0 {
        if verificar_conectividad {
            let offline_activo = {
                let conexion = abrir_local(estado)?;
                leer_meta_fud(&conexion, "fuera_de_linea").as_deref() == Some("1")
            };
            if offline_activo {
                match probar_conectividad_fud(estado).await {
                    Ok(()) => {
                        let conexion = abrir_local(estado)?;
                        escribir_meta_fud(&conexion, "fuera_de_linea", "0")?;
                        escribir_meta_fud(&conexion, "ultimo_error", "")?;
                        let ahora = Local::now()
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string();
                        escribir_meta_fud(&conexion, "ultima_sync", &ahora)?;
                    }
                    Err(error) => {
                        let conexion = abrir_local(estado)?;
                        escribir_meta_fud(&conexion, "fuera_de_linea", "1")?;
                        escribir_meta_fud(&conexion, "ultimo_error", &error.mensaje)?;
                    }
                }
            }
        }
        let conexion = abrir_local(estado)?;
        let mut estado_json =
            estado_sincronizacion_local(&conexion, configurada, &sesion.usuario_id)?;
        if let Some(objeto) = estado_json.as_object_mut() {
            objeto.insert("sincronizados".into(), json!(sincronizados));
        }
        return Ok(estado_json);
    }

    {
        let conexion = abrir_local(estado)?;
        conexion
            .execute(
                "UPDATE fud_outbox SET estado = 'PENDIENTE', actualizado_en = datetime('now')
                 WHERE usuario_id = ?1 AND estado = 'ENVIANDO'",
                params![&sesion.usuario_id],
            )
            .map_err(error_local)?;
        if reiniciar_conflictos {
            conexion
                .execute(
                    "UPDATE fud_outbox SET estado = 'PENDIENTE',
                            actualizado_en = datetime('now')
                     WHERE usuario_id = ?1 AND estado = 'CONFLICTO'",
                    params![&sesion.usuario_id],
                )
                .map_err(error_local)?;
        }
    }

    // Si hay conflictos sin reintentar (sincronización automática), no se procesan
    // pendientes posteriores para no saltar dependientes fuera de orden.
    if conflictos_iniciales > 0 && !reiniciar_conflictos {
        let conexion = abrir_local(estado)?;
        let mut estado_json =
            estado_sincronizacion_local(&conexion, configurada, &sesion.usuario_id)?;
        if let Some(objeto) = estado_json.as_object_mut() {
            objeto.insert("sincronizados".into(), json!(sincronizados));
        }
        return Ok(estado_json);
    }

    let mut contacto_servidor = false;
    let mut error_conexion = false;
    loop {
        let Some(fila) = siguiente_operacion(estado, &sesion.usuario_id)? else {
            break;
        };
        let fila_reescrita = reescribir_fila_outbox(estado, &fila)?;
        let resultado = match preparar_cuerpo_documento_sync(estado, &fila_reescrita) {
            Err(error) => Err(error),
            Ok(cuerpo_parseado) => match interpretar_ruta(&fila_reescrita.ruta) {
                Ok(ruta) => {
                    ejecutar_online(
                        estado,
                        sesion,
                        &fila_reescrita.metodo,
                        ruta,
                        cuerpo_parseado,
                    )
                    .await
                }
                Err(error) => Err(error),
            },
        };

        match resultado {
            Ok(respuesta) => {
                contacto_servidor = true;
                let conexion = abrir_local(estado)?;
                aplicar_exito_sync(&conexion, sesion, &fila_reescrita, &respuesta)?;
                conexion
                    .execute(
                        "DELETE FROM fud_outbox WHERE id = ?1",
                        params![fila_reescrita.id],
                    )
                    .map_err(error_local)?;
                sincronizados += 1;
            }
            Err(error) if error.sin_conexion => {
                let conexion = abrir_local(estado)?;
                conexion
                    .execute(
                        "UPDATE fud_outbox SET estado = 'PENDIENTE', intentos = intentos + 1,
                                ultimo_error = ?2, actualizado_en = datetime('now')
                         WHERE id = ?1",
                        params![fila_reescrita.id, &error.mensaje],
                    )
                    .map_err(error_local)?;
                escribir_meta_fud(&conexion, "fuera_de_linea", "1")?;
                escribir_meta_fud(&conexion, "ultimo_error", &error.mensaje)?;
                error_conexion = true;
                reemplazar_pool(estado, None).await;
                break;
            }
            Err(error) => {
                contacto_servidor = true;
                let conexion = abrir_local(estado)?;
                conexion
                    .execute(
                        "UPDATE fud_outbox SET estado = 'CONFLICTO', intentos = intentos + 1,
                                ultimo_error = ?2, actualizado_en = datetime('now')
                         WHERE id = ?1",
                        params![fila_reescrita.id, &error.mensaje],
                    )
                    .map_err(error_local)?;
                escribir_meta_fud(&conexion, "fuera_de_linea", "0")?;
                escribir_meta_fud(&conexion, "ultimo_error", &error.mensaje)?;
                break;
            }
        }
    }

    if contacto_servidor && !error_conexion {
        let conexion = abrir_local(estado)?;
        let (pendientes, conflictos) = contar_cola_local(&conexion, &sesion.usuario_id)?;
        escribir_meta_fud(&conexion, "fuera_de_linea", "0")?;
        let ahora = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        escribir_meta_fud(&conexion, "ultima_sync", &ahora)?;
        if pendientes == 0 && conflictos == 0 {
            escribir_meta_fud(&conexion, "ultimo_error", "")?;
        }
    }

    let conexion = abrir_local(estado)?;
    let mut estado_json = estado_sincronizacion_local(&conexion, configurada, &sesion.usuario_id)?;
    if let Some(objeto) = estado_json.as_object_mut() {
        objeto.insert("sincronizados".into(), json!(sincronizados));
    }
    Ok(estado_json)
}

#[allow(dead_code)]
async fn atender(
    estado: &EstadoApp,
    metodo: &str,
    ruta: &str,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    atender_con_app(estado, None, metodo, ruta, cuerpo).await
}

async fn atender_con_app(
    estado: &EstadoApp,
    app: Option<&tauri::AppHandle>,
    metodo: &str,
    ruta: &str,
    cuerpo: Option<Value>,
) -> Result<Value, FudError> {
    let metodo = metodo.trim().to_ascii_uppercase();
    let ruta_fud = interpretar_ruta(ruta)?;
    let sesion = sesion_actual(estado)
        .map_err(|_| FudError::no_autenticado("No hay una sesión iniciada"))?;

    match (metodo.as_str(), &ruta_fud) {
        ("GET", RutaFud::Sincronizacion) => {
            return estado_sincronizacion(estado, &sesion).await;
        }
        ("POST", RutaFud::Sincronizar) => {
            return sincronizar_cola(estado, &sesion, true, true).await;
        }
        (_, RutaFud::Sincronizacion) | (_, RutaFud::Sincronizar) => {
            return Err(FudError::solicitud_invalida(
                "Método no permitido para esta ruta",
            ));
        }
        _ => {}
    }

    if matches!(
        ruta_fud,
        RutaFud::Configuracion | RutaFud::ConfiguracionProbar | RutaFud::ConfiguracionS3Probar
    ) {
        return ejecutar_online(estado, &sesion, &metodo, ruta_fud, cuerpo).await;
    }

    if let RutaFud::FudPdf(id) = &ruta_fud {
        validar_metodo_pdf(&metodo)?;
        sesion.exigir("fud:imprimir")?;
        let Some(app) = app else {
            return Err(FudError::interno(
                "La generación del PDF del FUD requiere el escritorio Tauri",
            ));
        };
        return generar_pdf_fud(estado, &sesion, *id, app).await;
    }

    if let RutaFud::DesignacionWord(id) = &ruta_fud {
        if metodo != "POST" && metodo != "GET" {
            return Err(FudError::solicitud_invalida(
                "Método no permitido para esta ruta",
            ));
        }
        sesion.exigir("designaciones:leer")?;
        let Some(app) = app else {
            return Err(FudError::interno(
                "La generación del Word de la designación requiere el escritorio Tauri",
            ));
        };
        return generar_word_designacion(estado, &sesion, *id, app).await;
    }

    if let RutaFud::DesignacionesExportar(filtro) = &ruta_fud {
        if metodo != "POST" && metodo != "GET" {
            return Err(FudError::solicitud_invalida(
                "Método no permitido para esta ruta",
            ));
        }
        sesion.exigir("designaciones:leer")?;
        let Some(app) = app else {
            return Err(FudError::interno(
                "La exportación de designaciones requiere el escritorio Tauri",
            ));
        };
        return exportar_designaciones(estado, &sesion, filtro, app).await;
    }

    if let RutaFud::RegistrosExportar(filtro) = &ruta_fud {
        if metodo != "POST" && metodo != "GET" {
            return Err(FudError::solicitud_invalida(
                "Método no permitido para esta ruta",
            ));
        }
        sesion.exigir_modulo_registro("registros:leer")?;
        let Some(app) = app else {
            return Err(FudError::interno(
                "La exportación de registros requiere el escritorio Tauri",
            ));
        };
        return exportar_registros(estado, &sesion, filtro, app).await;
    }

    if let RutaFud::HistoAyudaRecibo(id) = &ruta_fud {
        if metodo != "POST" && metodo != "GET" {
            return Err(FudError::solicitud_invalida(
                "Método no permitido para esta ruta",
            ));
        }
        sesion.exigir("fud:leer")?;
        let Some(app) = app else {
            return Err(FudError::interno(
                "La generación del recibo requiere el escritorio Tauri",
            ));
        };
        return generar_recibo_histo_ayuda(estado, &sesion, *id, app).await;
    }

    if let RutaFud::RegistroFormato(id, formato) = &ruta_fud {
        if metodo != "POST" && metodo != "GET" {
            return Err(FudError::solicitud_invalida(
                "Método no permitido para esta ruta",
            ));
        }
        sesion.exigir_modulo_registro("registros:leer")?;
        let Some(app) = app else {
            return Err(FudError::interno(
                "La generación del formato del registro requiere el escritorio Tauri",
            ));
        };
        return generar_formato_registro(estado, &sesion, *id, *formato, app).await;
    }

    // La vista previa consulta primero el BLOB local y, si falta, RustFS (S3);
    // debe funcionar también cuando el escritorio está en modo offline.
    if metodo == "GET" {
        if let RutaFud::FudDocumentoArchivo(fud_id, doc_id) = &ruta_fud {
            return obtener_archivo_documento_fud(estado, &sesion, *fud_id, *doc_id).await;
        }
    }

    if let Err(error) = sincronizar_cola(estado, &sesion, false, false).await {
        eprintln!(
            "[FUD] no se pudo intentar la sincronización previa: {}",
            error.mensaje
        );
    }

    let (offline, pendientes, conflictos) =
        estado_cola_para_atender(estado, &sesion).unwrap_or((false, 0, 0));
    if offline || pendientes > 0 || conflictos > 0 {
        return atender_offline(estado, &sesion, &metodo, &ruta_fud, cuerpo);
    }

    match ejecutar_online(estado, &sesion, &metodo, ruta_fud.clone(), cuerpo.clone()).await {
        Ok(respuesta) => {
            cachear_respuesta_online(estado, &sesion, &metodo, &ruta_fud, &respuesta);
            limpiar_bandera_offline_best_effort(estado);
            Ok(respuesta)
        }
        Err(error) if error.sin_conexion => {
            marcar_fuera_de_linea_best_effort(estado, &error.mensaje);
            reemplazar_pool(estado, None).await;
            atender_offline(estado, &sesion, &metodo, &ruta_fud, cuerpo)
        }
        Err(error) => Err(error),
    }
}

/// Punto de entrada único del módulo FUD desde la interfaz Tauri.
#[tauri::command]
pub async fn fud_peticion(
    metodo: String,
    ruta: String,
    cuerpo: Option<Value>,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    atender_con_app(estado.inner(), Some(&app), &metodo, &ruta, cuerpo)
        .await
        .map_err(|error| error.mensaje)
}

/// Sube un documento FUD recibiendo el archivo por IPC binario y codificándolo en Rust.
#[tauri::command]
pub async fn fud_subir_documento(
    request: tauri::ipc::Request<'_>,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (meta, bytes) = crate::desempaquetar_binario(&request)?;
    let fud_id = meta
        .get("fud_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| "Identificador de FUD inválido".to_string())?;
    if bytes.is_empty() {
        return Err("El archivo está vacío".to_string());
    }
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
    let comentario = meta
        .get("comentario")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let mut cuerpo = json!({
        "archivo_base64": STANDARD.encode(&bytes),
        "archivo_mime": mime,
        "archivo_nombre": nombre,
        "comentario": comentario
    });
    if let Some(nombre_doc) = meta
        .get("nombre_doc")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
    {
        if let Some(objeto) = cuerpo.as_object_mut() {
            objeto.insert("nombre_doc".to_string(), Value::String(nombre_doc.to_string()));
        }
    }
    atender_con_app(
        estado.inner(),
        Some(&app),
        "POST",
        &format!("/api/v1/fuds/{fud_id}/documentos"),
        Some(cuerpo),
    )
    .await
    .map_err(|error| error.mensaje)
}

/// Devuelve el archivo de un documento FUD en formato binario, sin base64 en el cliente.
#[tauri::command]
pub async fn fud_documento_archivo_binario(
    fud_id: i64,
    documento_id: i64,
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoApp>,
) -> Result<tauri::ipc::Response, String> {
    let respuesta = atender_con_app(
        estado.inner(),
        Some(&app),
        "GET",
        &format!("/api/v1/fuds/{fud_id}/documentos/{documento_id}/archivo"),
        None,
    )
    .await
    .map_err(|error| error.mensaje)?;
    let contenido = respuesta
        .get("contenido_base64")
        .and_then(Value::as_str)
        .unwrap_or("");
    if contenido.is_empty() {
        return Err("El archivo no tiene contenido para previsualizar.".to_string());
    }
    let bytes = STANDARD
        .decode(contenido)
        .map_err(|_| "El archivo recibido no tiene base64 válido".to_string())?;
    let nombre = respuesta
        .get("nombre")
        .and_then(Value::as_str)
        .unwrap_or("documento");
    let mime = respuesta
        .get("mime")
        .and_then(Value::as_str)
        .unwrap_or("application/octet-stream");
    let tamano = respuesta
        .get("tamano")
        .and_then(Value::as_i64)
        .unwrap_or(bytes.len() as i64);
    Ok(crate::respuesta_binaria(
        json!({ "nombre": nombre, "mime": mime, "tamano": tamano }),
        &bytes,
    ))
}

// ---------------------------------------------------------------------------
// Generación local del PDF del FUD (plantilla y activos incluidos en el binario)
// ---------------------------------------------------------------------------

const PLANTILLA_FUD_PDF: &str = include_str!("../templates/fud_pdf.html");
const HOME_CSS_FUD_PDF: &[u8] = include_bytes!("../templates/home.css");
const IMAGENES_FUD_PDF: &[(&str, &[u8])] = &[
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-0.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-0.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-1.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-1.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-2.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-2.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-3.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-3.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-4.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-4.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-5.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-5.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-6.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-6.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-7.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-7.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-9.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-9.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-10.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-10.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-11.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-11.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-12.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-12.jpg"),
    ),
    (
        "dcc73054bf5f9ddb5476ae4634ac3359-13.jpg",
        include_bytes!("../templates/fudest/dcc73054bf5f9ddb5476ae4634ac3359-13.jpg"),
    ),
    (
        "a1199a31f8198414e8aa1a9870320894-0.jpg",
        include_bytes!("../templates/fudest/a1199a31f8198414e8aa1a9870320894-0.jpg"),
    ),
    (
        "a1199a31f8198414e8aa1a9870320894-1.jpg",
        include_bytes!("../templates/fudest/a1199a31f8198414e8aa1a9870320894-1.jpg"),
    ),
];

const TIMEOUT_GENERACION_PDF: Duration = Duration::from_secs(45);

fn clave_normalizada(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    for caracter in texto.chars() {
        let base = match caracter {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            otro => otro,
        };
        if base.is_alphanumeric() {
            for minuscula in base.to_lowercase() {
                salida.push(minuscula);
            }
        }
    }
    salida
}

fn obtener_valor<'a>(mapa: &'a Map<String, Value>, claves: &[&str]) -> Option<&'a Value> {
    for clave in claves {
        if let Some(valor) = mapa.get(*clave) {
            if !valor.is_null() {
                return Some(valor);
            }
        }
    }
    for clave in claves {
        let objetivo = clave_normalizada(clave);
        for (nombre, valor) in mapa {
            if !valor.is_null() && clave_normalizada(nombre) == objetivo {
                return Some(valor);
            }
        }
    }
    None
}

fn formatear_numero(valor: f64) -> String {
    if !valor.is_finite() {
        return String::new();
    }
    let redondeado = (valor * 100.0).round() / 100.0;
    if (redondeado - redondeado.round()).abs() < 1e-9 {
        format!("{}", redondeado.round() as i64)
    } else {
        let texto = format!("{redondeado:.2}");
        texto.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn valor_texto(valor: Option<&Value>) -> String {
    match valor {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Bool(valor)) => {
            if *valor {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Some(Value::Number(numero)) => {
            if let Some(entero) = numero.as_i64() {
                entero.to_string()
            } else if let Some(entero) = numero.as_u64() {
                entero.to_string()
            } else if let Some(flotante) = numero.as_f64() {
                formatear_numero(flotante)
            } else {
                String::new()
            }
        }
        Some(Value::Array(_)) | Some(Value::Object(_)) => String::new(),
    }
}

fn campo_pdf(mapa: &Map<String, Value>, claves: &[&str]) -> String {
    valor_texto(obtener_valor(mapa, claves))
}

fn objeto_desde_valor(valor: Option<&Value>) -> Map<String, Value> {
    match valor {
        Some(Value::Object(mapa)) => mapa.clone(),
        Some(Value::String(texto)) => match serde_json::from_str::<Value>(texto) {
            Ok(Value::Object(mapa)) => mapa,
            Ok(Value::String(interior)) => match serde_json::from_str::<Value>(&interior) {
                Ok(Value::Object(mapa)) => mapa,
                _ => Map::new(),
            },
            _ => Map::new(),
        },
        _ => Map::new(),
    }
}

fn arreglo_desde_valor(valor: Option<&Value>) -> Vec<Value> {
    match valor {
        Some(Value::Array(elementos)) => elementos.clone(),
        Some(Value::String(texto)) => match serde_json::from_str::<Value>(texto) {
            Ok(Value::Array(elementos)) => elementos,
            Ok(Value::String(interior)) => match serde_json::from_str::<Value>(&interior) {
                Ok(Value::Array(elementos)) => elementos,
                _ => Vec::new(),
            },
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn fila_objeto(valor: &Value) -> Map<String, Value> {
    objeto_desde_valor(Some(valor))
}

fn campo_objeto_pdf(mapa: &Map<String, Value>, claves: &[&str]) -> Map<String, Value> {
    objeto_desde_valor(obtener_valor(mapa, claves))
}

fn numero_valor(valor: Option<&Value>) -> Option<f64> {
    match valor {
        Some(Value::Number(numero)) => numero.as_f64().filter(|n| n.is_finite()),
        Some(Value::String(texto)) => {
            let limpio = texto.trim().replace(',', "");
            if limpio.is_empty() {
                return None;
            }
            limpio.parse::<f64>().ok().filter(|n| n.is_finite())
        }
        _ => None,
    }
}

fn insertar_valor(mapa: &mut HashMap<String, String>, clave: &str, valor: impl Into<String>) {
    mapa.insert(clave.to_string(), valor.into());
}

fn insertar_campo(
    mapa: &mut HashMap<String, String>,
    variable: &str,
    origen: &Map<String, Value>,
    claves: &[&str],
) {
    insertar_valor(mapa, variable, campo_pdf(origen, claves));
}

fn estado_logico(texto: &str) -> Option<bool> {
    let normalizado = clave_normalizada(texto);
    match normalizado.as_str() {
        "" => None,
        "1" | "true" | "si" | "verdadero" | "yes" | "x" => Some(true),
        "0" | "false" | "no" | "falso" => Some(false),
        _ => None,
    }
}

fn es_servicio(item: &str, clave: &str) -> bool {
    let normalizado = clave_normalizada(item);
    match clave {
        "luz" => normalizado.contains("luz"),
        "agua" => normalizado.contains("agua") && !normalizado.contains("pozo"),
        "pozo" => normalizado.contains("pozo"),
        "drenaje" => normalizado.contains("drenaje"),
        "letrina" => normalizado.contains("letrina"),
        _ => normalizado == clave_normalizada(clave),
    }
}

fn servicio_activo(valor: Option<&Value>, clave: &str) -> bool {
    match valor {
        Some(Value::Array(elementos)) => elementos.iter().any(|elemento| {
            es_servicio(&valor_texto(Some(elemento)), clave)
        }),
        Some(Value::Object(mapa)) => mapa.iter().any(|(nombre, activo)| {
            es_servicio(nombre, clave) && estado_logico(&valor_texto(Some(activo))) == Some(true)
        }),
        Some(Value::String(texto)) => {
            if let Ok(Value::Array(elementos)) = serde_json::from_str::<Value>(texto) {
                elementos
                    .iter()
                    .any(|elemento| es_servicio(&valor_texto(Some(elemento)), clave))
            } else {
                es_servicio(texto, clave)
            }
        }
        _ => false,
    }
}

fn indice_concepto_egreso(fuente: &str) -> Option<usize> {
    let normalizado = clave_normalizada(fuente);
    if normalizado.is_empty() {
        return None;
    }
    if normalizado.contains("casa") {
        Some(0)
    } else if normalizado.contains("luz") || normalizado.contains("electric") {
        Some(1)
    } else if normalizado.contains("agua") {
        Some(2)
    } else if normalizado.contains("gas") {
        Some(3)
    } else if normalizado.contains("telefono") {
        Some(4)
    } else if normalizado.contains("transporte") {
        Some(5)
    } else if normalizado.contains("aliment") {
        Some(6)
    } else if normalizado.contains("gastos") || normalizado.contains("varios") {
        Some(7)
    } else if normalizado.contains("servicio") || normalizado.contains("medic") {
        Some(8)
    } else {
        None
    }
}

fn valores_fud_pdf(fud: &Map<String, Value>) -> HashMap<String, String> {
    let mut valores: HashMap<String, String> = HashMap::new();

    // I. Datos de la persona solicitante
    let folio = campo_pdf(fud, &["FolioFUD", "folioFUD"]);
    let folio = if folio.trim().is_empty() {
        campo_pdf(fud, &["unico"])
    } else {
        folio
    };
    insertar_valor(&mut valores, "FolioFUD", folio);
    insertar_campo(&mut valores, "lugar", fud, &["lugar"]);
    insertar_campo(&mut valores, "fecha", fud, &["fecha"]);
    insertar_campo(&mut valores, "tipoSolicitudVictima", fud, &["solicitante"]);
    insertar_campo(&mut valores, "Parentesco", fud, &["parentesco"]);
    insertar_campo(&mut valores, "Cargo", fud, &["cargo"]);
    insertar_campo(&mut valores, "Dependencia", fud, &["dependencia"]);
    insertar_campo(&mut valores, "nombre", fud, &["nombre_solicitante"]);
    insertar_campo(&mut valores, "apellido", fud, &["apellido1_solicitante"]);
    insertar_campo(&mut valores, "apellido2", fud, &["apellido2_solicitante"]);
    insertar_campo(&mut valores, "correo", fud, &["correo_solicitante"]);
    insertar_campo(&mut valores, "telMovil", fud, &["movil_solicitante"]);
    insertar_campo(&mut valores, "otrsDat", fud, &["otro_solicitante"]);
    insertar_campo(&mut valores, "telFijo", fud, &["fijo_solicitante"]);
    insertar_valor(&mut valores, "presentadapor", "");

    // II. Tipo y datos de la víctima
    insertar_campo(&mut valores, "tipoVictima", fud, &["tipovictima"]);
    insertar_campo(&mut valores, "nomDirecta", fud, &["nomvictimadir_victima"]);
    insertar_campo(&mut valores, "parentescoV", fud, &["parentesco_victima"]);
    insertar_campo(&mut valores, "especifi", fud, &["especifique_victima"]);
    insertar_campo(&mut valores, "NombreD", fud, &["nombre_victima"]);
    insertar_campo(&mut valores, "PrimerA", fud, &["apellido1_victima"]);
    insertar_campo(&mut valores, "SegundoA", fud, &["apellido2_victima"]);
    insertar_campo(&mut valores, "fechaNac", fud, &["nacimiento_victima"]);
    insertar_campo(&mut valores, "edadV", fud, &["edad_victima"]);
    insertar_campo(&mut valores, "sexo", fud, &["sexo_victima"]);
    insertar_campo(&mut valores, "estadoCivilVic", fud, &["estadocivil_victima"]);
    insertar_valor(&mut valores, "especifiCivilvic", "");
    insertar_campo(&mut valores, "curpV", fud, &["curp_victima"]);
    insertar_campo(&mut valores, "rfcV", fud, &["rfc_victima"]);
    insertar_campo(&mut valores, "pais", fud, &["pais_victima"]);
    insertar_campo(&mut valores, "entidad", fud, &["entidad_victima"]);
    insertar_campo(&mut valores, "municipioNaci", fud, &["municipio_victima"]);
    insertar_campo(&mut valores, "poblacion", fud, &["poblacion_victima"]);
    insertar_campo(&mut valores, "calle", fud, &["calle_domi"]);
    insertar_campo(&mut valores, "numInterior", fud, &["numInt_domi"]);
    insertar_campo(&mut valores, "numExterior", fud, &["numExt_domi"]);
    insertar_campo(&mut valores, "coloniaVic", fud, &["colonia_domi"]);
    insertar_campo(&mut valores, "municipioVic", fud, &["municipio_domi"]);
    insertar_campo(&mut valores, "entidadFedVic", fud, &["entidad_domi"]);
    insertar_campo(&mut valores, "codigoPostVic", fud, &["cp_domi"]);
    insertar_campo(&mut valores, "telefonoF", fud, &["fijo_victima"]);
    insertar_campo(&mut valores, "telMovilVic", fud, &["movil_victima"]);
    insertar_campo(&mut valores, "tiempoDomi", fud, &["tiempo_domi"]);
    insertar_campo(&mut valores, "obsVic", fud, &["obs_domi"]);

    // III. Hechos
    insertar_campo(&mut valores, "fechaHechos", fud, &["fecha_hechos"]);
    insertar_campo(&mut valores, "calleHechos", fud, &["calle_hechos"]);
    insertar_campo(&mut valores, "numExthechos", fud, &["numExt_hechos"]);
    insertar_campo(&mut valores, "numInthechos", fud, &["numInt_hechos"]);
    insertar_campo(&mut valores, "coloniaHech", fud, &["colonia_hechos"]);
    insertar_campo(&mut valores, "municiHech", fud, &["municipio_hechos"]);
    insertar_campo(&mut valores, "entidadFedechos", fud, &["entidad_hechos"]);
    insertar_campo(&mut valores, "codigoPosthechos", fud, &["cp_hechos"]);
    insertar_campo(&mut valores, "relatoHechos", fud, &["relato_hechos"]);

    // IV. Daños
    let fisico = campo_objeto_pdf(fud, &["fisico_dano"]);
    let psico = campo_objeto_pdf(fud, &["psico_dano", "psic_dano"]);
    let sexual = campo_objeto_pdf(fud, &["sexual_dano"]);
    let econo = campo_objeto_pdf(fud, &["econo_dano"]);
    let patri = campo_objeto_pdf(fud, &["patri_dano"]);
    let otro = campo_objeto_pdf(fud, &["otro_dano"]);
    insertar_campo(
        &mut valores,
        "desFisico",
        &fisico,
        &["opcDesc", "fisico"],
    );
    insertar_campo(
        &mut valores,
        "desPsicologico",
        &psico,
        &["opcDesc", "psicologico"],
    );
    insertar_campo(
        &mut valores,
        "desSexual",
        &sexual,
        &["opcDesc", "sexual"],
    );
    insertar_campo(
        &mut valores,
        "desEconomico",
        &econo,
        &["opcDesc", "economico"],
    );
    insertar_campo(
        &mut valores,
        "desPatrimocial",
        &patri,
        &["opcDesc", "patrimonial"],
    );
    insertar_campo(&mut valores, "desOtro", &otro, &["opcDesc", "Otro", "otro"]);
    insertar_campo(&mut valores, "danioFisico", &fisico, &["opcFisico"]);
    insertar_campo(
        &mut valores,
        "danioPsicologico",
        &psico,
        &["opcPsicologico"],
    );
    insertar_campo(&mut valores, "danioSexual", &sexual, &["opcSexual"]);
    insertar_campo(&mut valores, "danioEconomico", &econo, &["opcEconomico"]);
    insertar_campo(
        &mut valores,
        "danioPatrimocial",
        &patri,
        &["opcPatrimonial"],
    );
    insertar_campo(&mut valores, "danioOtro", &otro, &["opcOtro"]);

    // V. Instituciones y autoridades
    insertar_campo(&mut valores, "carpetaInv", fud, &["carpeta_insti"]);
    insertar_campo(
        &mut valores,
        "ministerioPubli",
        fud,
        &["ministeriopublico_insti"],
    );
    insertar_campo(&mut valores, "delitoIns", fud, &["delito_insti"]);
    insertar_campo(&mut valores, "adscripcionIns", fud, &["adscripcion_insti"]);
    insertar_campo(&mut valores, "competencia", fud, &["competencia_insti"]);
    insertar_campo(&mut valores, "fechaHechosIns", fud, &["fecha_insti"]);
    insertar_campo(
        &mut valores,
        "tipoInvestigacion",
        fud,
        &["investigacion_insti", "tipo_investigacion_insti"],
    );
    insertar_campo(
        &mut valores,
        "entidadFedinvest",
        fud,
        &["estinvestigacion_insti"],
    );
    insertar_campo(&mut valores, "oficioCanalizacion", fud, &["oficio_insti"]);
    insertar_campo(&mut valores, "estatusInv", fud, &["estatus_insti"]);
    insertar_campo(&mut valores, "tipoProceso", fud, &["tipo_proceso_pj"]);
    insertar_campo(&mut valores, "delitoJud", fud, &["delito_proceso_pj"]);
    insertar_campo(&mut valores, "juez", fud, &["juez_pj"]);
    insertar_campo(
        &mut valores,
        "adscripcionJud",
        fud,
        &["adscripcion_proceso_pj"],
    );
    insertar_campo(&mut valores, "competenciaJud", fud, &["competencia_pj"]);
    insertar_campo(&mut valores, "procesoJud", fud, &["proceso_pj"]);
    insertar_campo(&mut valores, "oficioCanalJud", fud, &["oficio_pj"]);
    insertar_campo(
        &mut valores,
        "entidadFedJud",
        fud,
        &["entidad_competencia_pj"],
    );
    insertar_campo(&mut valores, "estatusJud", fud, &["estado_gestion_pj"]);
    insertar_campo(
        &mut valores,
        "fechaJud",
        fud,
        &["fecha_oficio_pj", "fecha_oficio_proceso_pj"],
    );
    insertar_campo(
        &mut valores,
        "tipoDDHH",
        fud,
        &["procedimiento_dh", "tipo_violacion_dh"],
    );
    insertar_campo(
        &mut valores,
        "autoridadResp",
        fud,
        &["autoridad_responsable_dh"],
    );
    insertar_campo(&mut valores, "adscripcionDdhh", fud, &["adscripcion_dh"]);
    insertar_campo(&mut valores, "solicitante", fud, &["solicitante_dh"]);
    insertar_campo(
        &mut valores,
        "organismoSolicita",
        fud,
        &["organismo_solicitante_dh"],
    );
    insertar_campo(&mut valores, "competenciaDdhh", fud, &["competencia_dh"]);
    insertar_campo(
        &mut valores,
        "folioExped",
        fud,
        &["expediente_dh", "folio_expediente_dh"],
    );
    insertar_campo(&mut valores, "oficioDdhh", fud, &["oficio_dh"]);
    insertar_campo(
        &mut valores,
        "fechaDdhh",
        fud,
        &["fecha_competencia_dh"],
    );
    insertar_campo(&mut valores, "tipoResolucion", fud, &["tipo_resolucion_dh"]);
    insertar_campo(&mut valores, "estatusDdhh", fud, &["estado_gestion_dh"]);

    // VI. Agresor (JSON)
    let agresor = campo_objeto_pdf(fud, &["agresor"]);
    insertar_campo(&mut valores, "tipoRelacion", &agresor, &["tiporelacion"]);
    insertar_campo(
        &mut valores,
        "conocimientoAgre",
        &agresor,
        &["ConoceAgresor"],
    );
    insertar_campo(&mut valores, "nombreAgresor", &agresor, &["Nombre"]);
    insertar_campo(&mut valores, "apePaterno", &agresor, &["Apellido1"]);
    insertar_campo(&mut valores, "apeMaterno", &agresor, &["Apellido2"]);
    insertar_campo(&mut valores, "viCasa", &agresor, &["Domcasa"]);
    insertar_campo(&mut valores, "sonPareja", &agresor, &["Pareja"]);
    insertar_valor(&mut valores, "especifiRelacion", "");
    insertar_campo(&mut valores, "sexoAgresor", &agresor, &["Sexo"]);
    insertar_campo(&mut valores, "apodoAgresor", &agresor, &["Apodo"]);
    insertar_campo(
        &mut valores,
        "fechNacagresor",
        &agresor,
        &["FechaNacimiento"],
    );
    insertar_campo(&mut valores, "edadAgresor", &agresor, &["Edad"]);
    insertar_campo(&mut valores, "civilAgresor", &agresor, &["EstadoCivil"]);
    insertar_campo(&mut valores, "idiomaAgresor", &agresor, &["Idioma"]);
    insertar_campo(&mut valores, "religionAgresor", &agresor, &["Religion"]);
    insertar_campo(&mut valores, "paisAgresor", &agresor, &["PaisOrigen"]);
    insertar_campo(&mut valores, "estadoOrigenAgre", &agresor, &["Estado"]);
    insertar_valor(&mut valores, "municipioOrigenAgre", "");
    insertar_campo(
        &mut valores,
        "leguaIndejenaA",
        &agresor,
        &["LenguaIndigena"],
    );
    insertar_campo(&mut valores, "especifiIndejenaA", &agresor, &["Especifique"]);
    insertar_campo(&mut valores, "calleAgresor", &agresor, &["DomCalle"]);
    insertar_campo(&mut valores, "noExtAgresor", &agresor, &["DomNumExterior"]);
    insertar_campo(&mut valores, "noIntAgresor", &agresor, &["DomNumInterior"]);
    insertar_campo(&mut valores, "coloniaAgresor", &agresor, &["DomColonia"]);
    insertar_campo(
        &mut valores,
        "municipioAgresor",
        &agresor,
        &["DomMunicipio"],
    );
    insertar_campo(&mut valores, "estadoAgresor", &agresor, &["DomFederativa"]);
    insertar_campo(&mut valores, "codigoPostAgresor", &agresor, &["DomCP"]);
    insertar_campo(&mut valores, "telCasaAgresor", &agresor, &["TelFijo"]);
    insertar_campo(&mut valores, "numCelAgresor", &agresor, &["TelMovil"]);
    insertar_campo(&mut valores, "tiempoRecidir", &agresor, &["DomTiempo"]);
    insertar_campo(
        &mut valores,
        "obsAgresor",
        &agresor,
        &["DomObservaciones"],
    );
    insertar_campo(&mut valores, "trabajoactuAgresor", &agresor, &["DomTrabajo"]);
    insertar_campo(
        &mut valores,
        "escolaridadAgresor",
        &agresor,
        &["DomEscolaridad"],
    );
    insertar_campo(
        &mut valores,
        "servimedicoAgre",
        &agresor,
        &["DomServicioMedico"],
    );
    insertar_campo(&mut valores, "desAgresor", &agresor, &["DomDescripcion"]);
    insertar_campo(&mut valores, "sabeleer", &agresor, &["DomLeer"]);
    insertar_campo(&mut valores, "sabeEscribir", &agresor, &["DomEscribir"]);

    // VII. Grupos vulnerables (JSON)
    let grupos = campo_objeto_pdf(fud, &["grupos"]);
    insertar_campo(&mut valores, "niNoAdolec", &grupos, &["identificacion"]);
    insertar_campo(&mut valores, "nombreTutor", &grupos, &["NombreTutor"]);
    insertar_campo(&mut valores, "contactoDirec1", &grupos, &["Direccion"]);
    insertar_campo(&mut valores, "contactoTel1", &grupos, &["Tel"]);
    insertar_campo(&mut valores, "violenciaMujeres", &grupos, &["ViolenciaMujer"]);
    insertar_campo(&mut valores, "especifiViolencia", &grupos, &["Especifique"]);
    insertar_campo(&mut valores, "personaAdulta", &grupos, &["PersonaMayor"]);
    insertar_campo(
        &mut valores,
        "familiarRespon",
        &grupos,
        &["NombreFamiliarMaryo"],
    );
    insertar_campo(&mut valores, "telRespMayor", &grupos, &["TelefonoMayor"]);
    insertar_campo(
        &mut valores,
        "direccionRespMayor",
        &grupos,
        &["DireccionMayor"],
    );
    insertar_campo(
        &mut valores,
        "personaMigrante",
        &grupos,
        &["PersonaMigrante"],
    );
    insertar_campo(
        &mut valores,
        "paisOrigenGuia",
        &grupos,
        &["PaisOrigenMigrante"],
    );
    insertar_campo(
        &mut valores,
        "paisDestinoGuia",
        &grupos,
        &["PaisDestinoMigrante"],
    );
    insertar_campo(&mut valores, "idiomaGuia", &grupos, &["IdiomaMigrante"]);
    insertar_campo(
        &mut valores,
        "hablaEspaniolGuia",
        &grupos,
        &["HablaEspMigrante"],
    );
    insertar_campo(
        &mut valores,
        "personaDiscapacidad",
        &grupos,
        &["Personavulnerables"],
    );
    insertar_campo(
        &mut valores,
        "especifiDependecia",
        &grupos,
        &["Dependientevulnerables"],
    );
    insertar_campo(
        &mut valores,
        "dependEconomic",
        &grupos,
        &["Especificarvulnerables"],
    );
    insertar_campo(
        &mut valores,
        "nivelDependencia",
        &grupos,
        &["Nivelvulnerables"],
    );
    insertar_campo(&mut valores, "personaIndigena", &grupos, &["PersonaIndigena"]);
    insertar_valor(&mut valores, "lenguaEspaniol", "1");
    insertar_valor(&mut valores, "cualIndigena", "");
    insertar_campo(&mut valores, "lenguaGuia", &grupos, &["LenguaIndigena"]);
    insertar_campo(&mut valores, "refugioAsilo", &grupos, &["PersonaRefugiada"]);
    insertar_campo(
        &mut valores,
        "especifiquePolitico",
        &grupos,
        &["EspesifiqueRefugiada"],
    );
    insertar_campo(
        &mut valores,
        "lugarOrigenGuia",
        &grupos,
        &["OrigenRefugiada"],
    );
    insertar_campo(
        &mut valores,
        "lugarReceptorGuia",
        &grupos,
        &["ReceptorRefugiada"],
    );
    insertar_campo(&mut valores, "defensoraHumanos", &grupos, &["Defensor"]);
    insertar_campo(
        &mut valores,
        "pertenInstituto",
        &grupos,
        &["PerteneceDefensor"],
    );
    insertar_campo(
        &mut valores,
        "especifiIntitucion",
        &grupos,
        &["EspecifiqueDefensor"],
    );
    insertar_campo(&mut valores, "periodista", &grupos, &["Periodista"]);
    insertar_campo(
        &mut valores,
        "nomInformativoP",
        &grupos,
        &["NombrePeriodista"],
    );
    insertar_campo(
        &mut valores,
        "tipoMedioInformativo",
        &grupos,
        &["TipoPeriodista"],
    );
    insertar_campo(&mut valores, "situacionCalle", &grupos, &["Calle"]);
    insertar_campo(&mut valores, "especifiCalle", &grupos, &["EspecifiqueCalle"]);
    insertar_campo(&mut valores, "personaPrivada", &grupos, &["Libertad"]);
    insertar_campo(
        &mut valores,
        "especifiLiberPriv",
        &grupos,
        &["EspecifiqueLibertad"],
    );
    insertar_campo(
        &mut valores,
        "condicionVulnerabilidad",
        &grupos,
        &["Vulnerabilidad"],
    );
    insertar_campo(
        &mut valores,
        "otroEspesifi",
        &grupos,
        &["EspecifiqueVulnerabilidad"],
    );
    insertar_campo(&mut valores, "victimizanteDirecta", &grupos, &["vulnerable"]);
    insertar_campo(
        &mut valores,
        "porqueVictimizante",
        &grupos,
        &["pqvulnerable"],
    );

    // Familia (JSON)
    let familia = campo_objeto_pdf(fud, &["familia"]);
    let mut filas_familia = arreglo_desde_valor(obtener_valor(&familia, &["familia"]));
    if filas_familia.is_empty() {
        filas_familia = arreglo_desde_valor(obtener_valor(fud, &["familia"]));
    }
    for indice in 0..7 {
        let sufijo = if indice == 0 {
            String::new()
        } else {
            indice.to_string()
        };
        let fila = filas_familia
            .get(indice)
            .map(fila_objeto)
            .unwrap_or_default();
        insertar_campo(
            &mut valores,
            &format!("familiNombre{sufijo}"),
            &fila,
            &["nom"],
        );
        insertar_campo(
            &mut valores,
            &format!("familiParentesco{sufijo}"),
            &fila,
            &["par"],
        );
        insertar_campo(
            &mut valores,
            &format!("familiedad{sufijo}"),
            &fila,
            &["edad"],
        );
        insertar_campo(
            &mut valores,
            &format!("familiEscolaridad{sufijo}"),
            &fila,
            &["esco"],
        );
        insertar_campo(
            &mut valores,
            &format!("familiOcupacion{sufijo}"),
            &fila,
            &["ocup"],
        );
        insertar_valor(&mut valores, &format!("familiVictima{sufijo}"), "");
        insertar_campo(
            &mut valores,
            &format!("familiExpediente{sufijo}"),
            &fila,
            &["expe"],
        );
    }
    insertar_campo(
        &mut valores,
        "obsGeneralesfamili",
        &familia,
        &["obserb"],
    );

    // Redes de apoyo (JSON)
    let redes = campo_objeto_pdf(fud, &["redescontex"]);
    let mut filas_redes = arreglo_desde_valor(obtener_valor(&redes, &["RedesDeApoyo"]));
    if filas_redes.is_empty() {
        filas_redes = arreglo_desde_valor(obtener_valor(&redes, &["items"]));
    }
    if filas_redes.is_empty() {
        filas_redes = arreglo_desde_valor(obtener_valor(fud, &["redescontex"]));
    }
    for indice in 0..4 {
        let sufijo = if indice == 0 {
            String::new()
        } else {
            indice.to_string()
        };
        let fila = filas_redes
            .get(indice)
            .map(fila_objeto)
            .unwrap_or_default();
        insertar_campo(
            &mut valores,
            &format!("nombreRedes{sufijo}"),
            &fila,
            &["nom"],
        );
        insertar_campo(
            &mut valores,
            &format!("parentescoRel{sufijo}"),
            &fila,
            &["rela"],
        );
        insertar_campo(
            &mut valores,
            &format!("telfonoRedes{sufijo}"),
            &fila,
            &["telef"],
        );
        insertar_campo(
            &mut valores,
            &format!("direcRedes{sufijo}"),
            &fila,
            &["dir"],
        );
        insertar_campo(
            &mut valores,
            &format!("tipoApoyoRe{sufijo}"),
            &fila,
            &["tipo"],
        );
        insertar_campo(
            &mut valores,
            &format!("frecuenciaRe{sufijo}"),
            &fila,
            &["ref"],
        );
    }
    insertar_campo(
        &mut valores,
        "obsGeneralesRe",
        &redes,
        &["obsgene", "obsGene"],
    );

    // Contexto: situación económica
    let contexto = campo_objeto_pdf(fud, &["contexto"]);
    insertar_campo(&mut valores, "trabajaDependiente", &contexto, &["opc1"]);
    insertar_campo(&mut valores, "contactoLugar", &contexto, &["opc2"]);
    insertar_campo(&mut valores, "domiTelTrab", &contexto, &["opc3"]);
    insertar_campo(&mut valores, "juntosvictA", &contexto, &["opc4"]);
    let opc5 = campo_pdf(&contexto, &["opc5"]);
    let opc6 = campo_pdf(&contexto, &["opc6"]);
    let descripcion_economica = match (opc5.trim().is_empty(), opc6.trim().is_empty()) {
        (false, false) => format!("{} - {}", opc5.trim(), opc6.trim()),
        (false, true) => opc5,
        (true, false) => opc6,
        (true, true) => String::new(),
    };
    insertar_valor(&mut valores, "descripEconomica", descripcion_economica);

    let ingresos = arreglo_desde_valor(obtener_valor(&contexto, &["IngresosMensuales"]));
    let mut total_ingresos = 0.0_f64;
    let mut hay_ingresos = false;
    for indice in 0..4 {
        let sufijo = if indice == 0 {
            String::new()
        } else {
            indice.to_string()
        };
        let fila = ingresos.get(indice).map(fila_objeto).unwrap_or_default();
        insertar_campo(
            &mut valores,
            &format!("fuenteIngresos{sufijo}"),
            &fila,
            &["fuente"],
        );
        insertar_campo(
            &mut valores,
            &format!("cantidadIngresos{sufijo}"),
            &fila,
            &["fuente_cantidad"],
        );
        insertar_campo(
            &mut valores,
            &format!("obsIngresos{sufijo}"),
            &fila,
            &["fuente_obs"],
        );
        if let Some(cantidad) = numero_valor(obtener_valor(&fila, &["fuente_cantidad"])) {
            total_ingresos += cantidad;
            hay_ingresos = true;
        }
    }
    insertar_valor(
        &mut valores,
        "totalIngresos",
        if hay_ingresos {
            formatear_numero(total_ingresos)
        } else {
            String::new()
        },
    );

    let egresos = arreglo_desde_valor(obtener_valor(&contexto, &["EgresosMensuales"]));
    let variables_egresos: [(&str, &str); 9] = [
        ("cantidadCasa", "obsCasa"),
        ("cantidadLuz", "obsLuz"),
        ("cantidadAgua", "obsAgua"),
        ("cantidadGas", "obsGas"),
        ("cantTelefono", "obsTelefono"),
        ("cantTransporte", "obsTransporte"),
        ("cantAlimentacion", "obsAlimentacion"),
        ("cantGatosvar", "obsGatosvar"),
        ("cantServicioMedico", "obsServicioMedico"),
    ];
    let mut cantidades_egresos = vec![String::new(); 9];
    let mut observaciones_egresos = vec![String::new(); 9];
    let mut total_egresos = 0.0_f64;
    let mut hay_egresos = false;
    for (indice, fila_valor) in egresos.iter().enumerate() {
        let fila = fila_objeto(fila_valor);
        let fuente = campo_pdf(&fila, &["fuente"]);
        let posicion = indice_concepto_egreso(&fuente).or_else(|| {
            if indice < 9 {
                Some(indice)
            } else {
                None
            }
        });
        let Some(posicion) = posicion else {
            continue;
        };
        cantidades_egresos[posicion] = campo_pdf(&fila, &["fuente_cantidad"]);
        observaciones_egresos[posicion] = campo_pdf(&fila, &["fuente_obs"]);
        if let Some(cantidad) = numero_valor(obtener_valor(&fila, &["fuente_cantidad"])) {
            total_egresos += cantidad;
            hay_egresos = true;
        }
    }
    for (indice, (variable_cantidad, variable_obs)) in variables_egresos.iter().enumerate() {
        insertar_valor(&mut valores, variable_cantidad, &cantidades_egresos[indice]);
        insertar_valor(&mut valores, variable_obs, &observaciones_egresos[indice]);
    }
    insertar_valor(
        &mut valores,
        "totalConcepto",
        if hay_egresos {
            formatear_numero(total_egresos)
        } else {
            String::new()
        },
    );
    insertar_campo(&mut valores, "solventar", &contexto, &["obserb"]);
    insertar_valor(&mut valores, "totalObs", "------");
    insertar_valor(&mut valores, "obsTotalConcepto", "");

    let consumo = campo_objeto_pdf(&contexto, &["ConsumoSemanal"]);
    for (variable, clave) in [
        ("leche", "Leche"),
        ("cafe", "Café"),
        ("carne", "Carne"),
        ("pollo", "Pollo"),
        ("verduras", "Verduras"),
        ("huevo", "Huevo"),
        ("pescado", "Pescado"),
        ("pastas", "Pastas"),
        ("frijoles", "Frijoles"),
        ("pan", "Pan"),
        ("tortillas", "Tortillas"),
        ("frutas", "Frutas"),
    ] {
        insertar_campo(&mut valores, variable, &consumo, &[clave]);
    }
    insertar_campo(&mut valores, "comidasDia", &contexto, &["cantiComidas"]);

    // Contexto: vivienda
    let vivienda = campo_objeto_pdf(&contexto, &["ContextoVivienda"]);
    insertar_campo(&mut valores, "tipoCasa", &vivienda, &["tipo"]);
    insertar_campo(&mut valores, "especifiCasa", &vivienda, &["tipoobs"]);
    insertar_campo(&mut valores, "tipoTenencia", &vivienda, &["Tenencia"]);
    insertar_campo(&mut valores, "especifiTenencia", &vivienda, &["tenenciaobs"]);
    let servicios = obtener_valor(&vivienda, &["Servicios"]);
    insertar_valor(
        &mut valores,
        "ServicioLuz",
        if servicio_activo(servicios, "luz") {
            "true"
        } else {
            "false"
        },
    );
    insertar_valor(
        &mut valores,
        "ServicioAgua",
        if servicio_activo(servicios, "agua") {
            "true"
        } else {
            "false"
        },
    );
    insertar_valor(
        &mut valores,
        "ServicioPozo",
        if servicio_activo(servicios, "pozo") {
            "Pozo"
        } else {
            ""
        },
    );
    insertar_valor(
        &mut valores,
        "ServicioDrenaje",
        if servicio_activo(servicios, "drenaje") {
            "true"
        } else {
            "false"
        },
    );
    insertar_valor(
        &mut valores,
        "ServicioLetrina",
        if servicio_activo(servicios, "letrina") {
            "Letrina"
        } else {
            ""
        },
    );
    insertar_campo(
        &mut valores,
        "especifiServicio",
        &vivienda,
        &["serviciosobs"],
    );
    insertar_campo(&mut valores, "timpoHabito", &vivienda, &["tiempo"]);
    insertar_campo(&mut valores, "tipoTecho", &vivienda, &["Techo"]);
    insertar_campo(&mut valores, "especifiTecho", &vivienda, &["techoobs"]);
    insertar_campo(&mut valores, "tipoPiso", &vivienda, &["Piso"]);
    insertar_campo(&mut valores, "especifiPiso", &vivienda, &["pisoobs"]);
    insertar_campo(&mut valores, "tipoParedes", &vivienda, &["Paredes"]);
    insertar_campo(&mut valores, "especifiParedes", &vivienda, &["paredesobs"]);
    insertar_campo(&mut valores, "nDormitorios", &vivienda, &["paredDor"]);
    insertar_campo(&mut valores, "noBanios", &vivienda, &["paredBa"]);
    insertar_campo(&mut valores, "especifiCocina", &vivienda, &["paredCo"]);

    // Contexto: mobiliario
    let mobiliario = campo_objeto_pdf(&contexto, &["ContextoMobiliario"]);
    for (variable, claves) in [
        ("noCamasM", &["No de Camas"][..]),
        ("noLiterasM", &["No de literas"][..]),
        ("noPetatesM", &["No de petates"][..]),
        ("noSillasM", &["Sillas"][..]),
        ("noRoperoM", &["Ropero"][..]),
        ("noClosetsM", &["Closet"][..]),
        ("noEstufaM", &["Estufa"][..]),
        ("noMicroondasM", &["Microondas"][..]),
        ("noComputadoraM", &["Computadora"][..]),
        ("noAutomovilM", &["Automóvil", "Automovil"][..]),
        ("noTocadorM", &["Tocador"][..]),
        ("noComedorM", &["Comedor"][..]),
        ("noRefrigeradorM", &["Refrigerador"][..]),
        ("noLavadoraM", &["Lavadora"][..]),
        ("noLibreroM", &["Librero"][..]),
        ("noRadioM", &["Radio"][..]),
        (
            "noSecadoraM",
            &["Secadora de ropa", "Secadora"][..],
        ),
        ("noTelevisionM", &["Televisión", "Television"][..]),
        ("noSalaM", &["Sala"][..]),
        ("noOtroM", &["Otro"][..]),
    ] {
        insertar_campo(&mut valores, variable, &mobiliario, claves);
    }

    // Contexto: orientación legal
    let orientacion = campo_objeto_pdf(&contexto, &["OrientacionLegal"]);
    insertar_campo(&mut valores, "asesoriaAutoridad", &orientacion, &["om1"]);
    insertar_campo(&mut valores, "infoProporcionada", &orientacion, &["om2"]);
    insertar_campo(&mut valores, "orientacionJuridica", &orientacion, &["om3"]);
    insertar_campo(&mut valores, "infoLegal", &orientacion, &["om4"]);
    insertar_campo(&mut valores, "desigJuridica", &orientacion, &["om5"]);
    insertar_campo(&mut valores, "obsAsesorjuridica", &orientacion, &["om6"]);

    // Plan individualizado de atención
    let plan = arreglo_desde_valor(obtener_valor(fud, &["plan_indi"]));
    for fila_valor in plan {
        let fila = fila_objeto(&fila_valor);
        let ambito = clave_normalizada(&campo_pdf(&fila, &["ambito"]));
        let destino = if ambito.starts_with("medic") {
            Some(("ide_medico", "ser_medico"))
        } else if ambito.starts_with("mental") {
            Some(("ide_mntal", "ser_mntal"))
        } else if ambito.starts_with("abastec") {
            Some(("ide_abaste", "ser_abaste"))
        } else if ambito.starts_with("alojam") {
            Some(("ide_alojami", "ser_alojami"))
        } else if ambito.starts_with("sexual") {
            Some(("ide_sexual", "ser_sexual"))
        } else if ambito.starts_with("juridic") {
            Some(("ide_juridi", "ser_juridi"))
        } else if ambito.starts_with("funerar") {
            Some(("ide_funerario", "ser_funerario"))
        } else if ambito.starts_with("laboral") {
            Some(("ide_laborales", "ser_laborales"))
        } else if ambito.starts_with("escolar") {
            Some(("ide_escolares", "ser_escolares"))
        } else if ambito.starts_with("traslad") {
            Some(("ide_traslados", "ser_traslados"))
        } else if ambito.starts_with("vivienda") {
            Some(("ide_vivienda", "ser_vivienda"))
        } else {
            None
        };
        let Some((variable_ide, variable_ser)) = destino else {
            continue;
        };
        let identificacion = campo_pdf(
            &fila,
            &["identificacion", "Identificacion", "necesidad"],
        );
        let medida = campo_pdf(
            &fila,
            &["MedidaDeAyuda", "Servicio", "medida_ayuda", "medida"],
        );
        let institucion = campo_pdf(
            &fila,
            &["InstitucionQueProporcionar", "Institucion", "institucion"],
        );
        let observaciones = campo_pdf(&fila, &["Observaciones", "observaciones"]);
        let mut partes_servicio = Vec::new();
        for parte in [medida, institucion, observaciones] {
            let parte = parte.trim();
            if !parte.is_empty() {
                partes_servicio.push(parte.to_string());
            }
        }
        insertar_valor(&mut valores, variable_ide, identificacion);
        insertar_valor(&mut valores, variable_ser, partes_servicio.join(" | "));
    }

    // Página 13 (seguimiento): sin fuente en los datos actuales; los campos
    // ausentes se imprimen como '---------' mediante `valor_valido`.

    valores
}

fn escapar_html(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    for caracter in texto.chars() {
        match caracter {
            '&' => salida.push_str("&amp;"),
            '<' => salida.push_str("&lt;"),
            '>' => salida.push_str("&gt;"),
            '"' => salida.push_str("&quot;"),
            '\'' => salida.push_str("&#39;"),
            otro => salida.push(otro),
        }
    }
    salida
}

fn recortar_chars(texto: &str, maximo: usize) -> String {
    if texto.chars().count() <= maximo {
        return texto.to_string();
    }
    texto.chars().take(maximo).collect()
}

fn fecha_iso_a_dd_mm_aaaa(texto: &str) -> Option<String> {
    let limpio = texto.trim();
    let prefijo = limpio.get(..10)?;
    let fecha = NaiveDate::parse_from_str(prefijo, "%Y-%m-%d").ok()?;
    let resto = limpio.get(10..).unwrap_or("");
    if resto.is_empty()
        || resto.starts_with('T')
        || resto.starts_with('t')
        || resto.starts_with(' ')
    {
        Some(fecha.format("%d/%m/%Y").to_string())
    } else {
        None
    }
}

fn valor_valido(texto: &str) -> String {
    let limpio = texto.trim();
    if limpio.is_empty() || limpio == "0" || limpio.eq_ignore_ascii_case("error") {
        return "---------".to_string();
    }
    if let Some(fecha) = fecha_iso_a_dd_mm_aaaa(limpio) {
        return fecha;
    }
    texto.to_string()
}

fn radio_coincide(actual: &str, esperado: &str) -> bool {
    let esperado = esperado.trim();
    if esperado == "__verdadero__" {
        return estado_logico(actual) == Some(true);
    }
    if esperado.eq_ignore_ascii_case("true") || esperado.eq_ignore_ascii_case("false") {
        let deseado = esperado.eq_ignore_ascii_case("true");
        return estado_logico(actual) == Some(deseado);
    }
    let normal_actual = clave_normalizada(actual);
    if normal_actual.is_empty() {
        return false;
    }
    let mut normal_esperado = clave_normalizada(esperado);
    if normal_esperado == "1" {
        return estado_logico(actual) == Some(true);
    }
    if normal_esperado == "0" {
        return estado_logico(actual) == Some(false);
    }
    if normal_esperado == "si" {
        return estado_logico(actual) == Some(true);
    }
    if normal_esperado == "no" {
        return estado_logico(actual) == Some(false);
    }
    if normal_esperado == "h" {
        return matches!(normal_actual.as_str(), "h" | "hombre" | "masculino");
    }
    if normal_esperado == "m" {
        return matches!(normal_actual.as_str(), "m" | "mujer" | "femenino");
    }
    if normal_esperado == "procesoadmin"
        && matches!(
            normal_actual.as_str(),
            "procesoadministrativo" | "procedimientoadministrativo"
        )
    {
        return true;
    }
    if normal_esperado == "juicioamparo" && normal_actual == "juiciodeamparo" {
        return true;
    }
    if normal_esperado == "soltero" && normal_actual.starts_with("solter") {
        return true;
    }
    if normal_esperado == "casado" && normal_actual.starts_with("casad") {
        return true;
    }
    if normal_esperado == "medidascautelares"
        && (normal_actual == "medidascautelares" || normal_actual == "medidacautelar")
    {
        return true;
    }
    normal_esperado = normal_esperado.trim_start_matches('_').to_string();
    normal_actual == normal_esperado
}

fn renderizar_radio(nombre: &str, esperado: &str, actual: &str) -> String {
    if !radio_coincide(actual, esperado) {
        return String::new();
    }
    let valor = if esperado == "__verdadero__" {
        if actual.trim().is_empty() {
            "true"
        } else {
            actual
        }
    } else if actual.trim().is_empty() {
        esperado
    } else {
        actual
    };
    format!(
        "<input type=\"radio\" name=\"{}\" value=\"{}\" checked>",
        escapar_html(nombre),
        escapar_html(valor)
    )
}

fn renderizar_relato(relato: &str) -> String {
    let longitud = relato.len();
    let contenido = escapar_html(&valor_valido(relato));
    if longitud > 3627 && longitud < 4890 {
        format!("<div class='first256_largo2'>{contenido}</div>")
    } else if longitud > 2416 {
        format!("<div class='first256_largo1'>{contenido}</div>")
    } else if longitud < 2416 {
        format!("<h6 class='first256-txt'>{contenido}</h6>")
    } else {
        String::new()
    }
}

fn renderizar_html_fud(fud: &Map<String, Value>) -> String {
    let valores = valores_fud_pdf(fud);
    let relato = campo_pdf(fud, &["relato_hechos"]);
    let plantilla = PLANTILLA_FUD_PDF;
    let mut salida = String::with_capacity(plantilla.len() + 8192);
    let mut resto = plantilla;
    while let Some(inicio) = resto.find("[[") {
        salida.push_str(&resto[..inicio]);
        let despues = &resto[inicio + 2..];
        let Some(fin) = despues.find("]]") else {
            salida.push_str(&resto[inicio..]);
            return salida;
        };
        let marca = &despues[..fin];
        let mut partes = marca.splitn(3, ':');
        let tipo = partes.next().unwrap_or("");
        match tipo {
            "relato" => salida.push_str(&renderizar_relato(&relato)),
            "v" => {
                let nombre = partes.next().unwrap_or("");
                let maximo = partes.next().and_then(|valor| valor.parse::<usize>().ok());
                let crudo = valores.get(nombre).cloned().unwrap_or_default();
                let recortado = match maximo {
                    Some(maximo) => recortar_chars(&crudo, maximo),
                    None => crudo,
                };
                salida.push_str(&escapar_html(&valor_valido(&recortado)));
            }
            "r" => {
                let nombre = partes.next().unwrap_or("");
                let esperado = partes.next().unwrap_or("");
                let actual = valores.get(nombre).map(String::as_str).unwrap_or("");
                salida.push_str(&renderizar_radio(nombre, esperado, actual));
            }
            _ => {}
        }
        resto = &despues[fin + 2..];
    }
    salida.push_str(resto);
    salida
}

fn validar_metodo_pdf(metodo: &str) -> Result<(), FudError> {
    if metodo.trim().eq_ignore_ascii_case("POST") {
        Ok(())
    } else {
        Err(FudError::solicitud_invalida(
            "Método no permitido para esta ruta",
        ))
    }
}

async fn obtener_fud_online_pdf(
    estado: &EstadoApp,
    id: i64,
) -> Result<Map<String, Value>, FudError> {
    let pool = pool_fud(estado).await?;
    let fila: Option<String> =
        sqlx::query_scalar("SELECT to_jsonb(f)::text FROM fuds f WHERE f.id = $1")
            .bind(id)
            .fetch_optional(&pool)
            .await
            .map_err(error_datos)?;
    match fila.map(parsear_json) {
        Some(Value::Object(mapa)) => Ok(mapa),
        Some(_) => Err(FudError::interno("Respuesta inválida de la base FUD")),
        None => Err(FudError::no_encontrado("FUD no encontrado")),
    }
}

async fn cargar_fud_para_pdf(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
) -> Result<Map<String, Value>, FudError> {
    sesion.exigir("fud:imprimir")?;
    let offline = estado_cola_para_atender(estado, sesion)
        .map(|(offline, _, _)| offline)
        .unwrap_or(false);
    let mut error_online = None;
    if !offline {
        match obtener_fud_online_pdf(estado, id).await {
            Ok(fud) => return Ok(fud),
            Err(error) if error.es_no_encontrado => return Err(error),
            Err(error) => error_online = Some(error),
        }
    }
    let conexion = abrir_local(estado)?;
    match leer_cache_entidad_id(&conexion, "fud", id)? {
        Some(fud) => Ok(fud),
        None => Err(error_online.unwrap_or_else(|| {
            FudError::no_encontrado("FUD no encontrado en la caché local")
        })),
    }
}

fn rutas_navegador_pdf() -> Vec<std::path::PathBuf> {
    let mut rutas = Vec::new();
    #[cfg(windows)]
    {
        for variable in ["ProgramFiles(x86)", "ProgramFiles", "LocalAppData"] {
            if let Ok(base) = std::env::var(variable) {
                let base = std::path::PathBuf::from(base);
                rutas.push(
                    base.join("Microsoft")
                        .join("Edge")
                        .join("Application")
                        .join("msedge.exe"),
                );
                rutas.push(
                    base.join("Google")
                        .join("Chrome")
                        .join("Application")
                        .join("chrome.exe"),
                );
                rutas.push(
                    base.join("Chromium")
                        .join("Application")
                        .join("chrome.exe"),
                );
            }
        }
    }
    rutas
}

fn navegador_pdf() -> Option<std::path::PathBuf> {
    for ruta in rutas_navegador_pdf() {
        if ruta.is_file() {
            return Some(ruta);
        }
    }
    #[cfg(not(windows))]
    {
        for nombre in [
            "microsoft-edge",
            "microsoft-edge-stable",
            "chromium",
            "chromium-browser",
            "google-chrome",
        ] {
            if let Ok(salida) = Command::new("which").arg(nombre).output() {
                if salida.status.success() {
                    let ruta = String::from_utf8_lossy(&salida.stdout).trim().to_string();
                    if !ruta.is_empty() {
                        return Some(std::path::PathBuf::from(ruta));
                    }
                }
            }
        }
    }
    None
}

fn generar_pdf_con_edge(html: &str) -> Result<Vec<u8>, FudError> {
    let Some(navegador) = navegador_pdf() else {
        return Err(FudError::interno(
            "No se encontró Microsoft Edge ni un navegador Chromium para generar el PDF del FUD",
        ));
    };
    let directorio = std::env::temp_dir().join(format!("almacen-fud-pdf-{}", Uuid::new_v4()));
    let resultado = (|| -> Result<Vec<u8>, FudError> {
        let fudest = directorio.join("fudest");
        std::fs::create_dir_all(&fudest).map_err(|error| {
            FudError::interno(format!(
                "No se pudo crear el directorio temporal para el PDF del FUD: {error}"
            ))
        })?;
        std::fs::write(directorio.join("home.css"), HOME_CSS_FUD_PDF).map_err(|error| {
            FudError::interno(format!(
                "No se pudo escribir la hoja de estilos del PDF del FUD: {error}"
            ))
        })?;
        for (nombre, bytes) in IMAGENES_FUD_PDF {
            std::fs::write(fudest.join(nombre), bytes).map_err(|error| {
                FudError::interno(format!(
                    "No se pudo escribir el recurso {nombre} del PDF del FUD: {error}"
                ))
            })?;
        }
        let ruta_html = directorio.join("fud.html");
        std::fs::write(&ruta_html, html).map_err(|error| {
            FudError::interno(format!(
                "No se pudo escribir el HTML temporal del FUD: {error}"
            ))
        })?;
        let ruta_pdf = directorio.join("formulario.pdf");
        let perfil = directorio.join("perfil");
        let ruta_log = directorio.join("edge.log");
        let url = url::Url::from_file_path(&ruta_html).map_err(|_| {
            FudError::interno("No se pudo construir la URL local del PDF del FUD")
        })?;
        let archivo_log = std::fs::File::create(&ruta_log).map_err(|error| {
            FudError::interno(format!(
                "No se pudo preparar el registro del navegador para el PDF del FUD: {error}"
            ))
        })?;
        let mut comando = Command::new(&navegador);
        comando
            .arg("--headless=new")
            .arg("--disable-gpu")
            .arg("--no-pdf-header-footer")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-extensions")
            .arg("--allow-file-access-from-files")
            .arg("--run-all-compositor-stages-before-draw")
            .arg(format!("--user-data-dir={}", perfil.display()))
            .arg(format!("--print-to-pdf={}", ruta_pdf.display()))
            .arg(url.as_str())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(archivo_log));
        let mut hijo = comando.spawn().map_err(|error| {
            FudError::interno(format!(
                "No se pudo iniciar el navegador para generar el PDF del FUD: {error}"
            ))
        })?;
        let inicio = Instant::now();
        let estado = loop {
            match hijo.try_wait() {
                Ok(Some(estado)) => break estado,
                Ok(None) => {
                    if inicio.elapsed() >= TIMEOUT_GENERACION_PDF {
                        let _ = hijo.kill();
                        let _ = hijo.wait();
                        return Err(FudError::interno(
                            "Tiempo de espera agotado al generar el PDF del FUD",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(error) => {
                    let _ = hijo.kill();
                    let _ = hijo.wait();
                    return Err(FudError::interno(format!(
                        "Error al esperar la generación del PDF del FUD: {error}"
                    )));
                }
            }
        };
        if !estado.success() {
            let detalle = std::fs::read_to_string(&ruta_log).unwrap_or_default();
            let detalle = detalle.trim();
            let detalle: String = detalle.chars().take(400).collect();
            let sufijo = if detalle.is_empty() {
                String::new()
            } else {
                format!(": {detalle}")
            };
            return Err(FudError::interno(format!(
                "El navegador no pudo generar el PDF del FUD (código {estado}){sufijo}"
            )));
        }
        let bytes = std::fs::read(&ruta_pdf).map_err(|error| {
            FudError::interno(format!("No se pudo leer el PDF generado del FUD: {error}"))
        })?;
        if bytes.len() < 5 || &bytes[..4] != b"%PDF" {
            return Err(FudError::interno(
                "El archivo generado para el FUD no es un PDF válido",
            ));
        }
        Ok(bytes)
    })();
    let _ = std::fs::remove_dir_all(&directorio);
    resultado
}

async fn generar_pdf_fud(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
    app: &tauri::AppHandle,
) -> Result<Value, FudError> {
    sesion.exigir("fud:imprimir")?;
    let fud = cargar_fud_para_pdf(estado, sesion, id).await?;
    let html = renderizar_html_fud(&fud);
    let bytes = generar_pdf_con_edge(&html)?;
    let nombre = format!("formulario_{id}.pdf");
    let Some(ruta) = crate::guardar_bytes_descarga(app, &nombre, &bytes)
        .await
        .map_err(FudError::interno)?
    else {
        return Ok(json!({
            "ok": true,
            "nombre": nombre,
            "ruta": "",
        }));
    };
    Ok(json!({
        "ok": true,
        "nombre": nombre,
        "ruta": ruta,
    }))
}

fn escapar_xml_designacion(texto: &str) -> String {
    texto
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn reemplazar_marcadores_xml(
    xml: &str,
    valores: &HashMap<&'static str, String>,
    marcador_imagen: Option<&str>,
    sentinel: &str,
) -> String {
    let nodos_re = regex::Regex::new(r"(?s)<w:t(?:\s[^>]*)?>(.*?)</w:t>").expect("regex de nodos");
    let nodos: Vec<(usize, usize, String)> = nodos_re
        .captures_iter(xml)
        .filter_map(|captura| {
            captura
                .get(1)
                .map(|m| (m.start(), m.end(), m.as_str().to_string()))
        })
        .collect();
    if nodos.is_empty() {
        return xml.to_string();
    }
    let mut texto_global = String::new();
    let mut rangos = Vec::with_capacity(nodos.len());
    for (_, _, contenido) in &nodos {
        let inicio = texto_global.len();
        texto_global.push_str(contenido);
        rangos.push((inicio, texto_global.len()));
    }
    let marca_re = regex::Regex::new(r"\$\{([^{}]+)\}").expect("regex de marcas");
    let mut ediciones: Vec<Vec<(usize, usize, String)>> = vec![Vec::new(); nodos.len()];
    for captura in marca_re.captures_iter(&texto_global) {
        let Some(completa) = captura.get(0) else { continue };
        let Some(clave) = captura.get(1).map(|m| m.as_str()) else { continue };
        let reemplazo = if marcador_imagen == Some(clave) {
            sentinel.to_string()
        } else if let Some(valor) = valores.get(clave) {
            escapar_xml_designacion(valor)
        } else {
            continue;
        };
        let inicio = completa.start();
        let fin = completa.end();
        let mut primero = true;
        for (indice, (nodo_inicio, nodo_fin)) in rangos.iter().enumerate() {
            if *nodo_fin <= inicio {
                continue;
            }
            if *nodo_inicio >= fin {
                break;
            }
            let local_inicio = inicio.max(*nodo_inicio) - *nodo_inicio;
            let local_fin = fin.min(*nodo_fin) - *nodo_inicio;
            if primero {
                ediciones[indice].push((local_inicio, local_fin, reemplazo.clone()));
                primero = false;
            } else {
                ediciones[indice].push((local_inicio, local_fin, String::new()));
            }
        }
    }
    let mut nuevos = nodos
        .iter()
        .map(|(_, _, contenido)| contenido.clone())
        .collect::<Vec<_>>();
    for (indice, lista) in ediciones.iter_mut().enumerate() {
        lista.sort_by(|a, b| b.0.cmp(&a.0));
        for (inicio, fin, reemplazo) in lista {
            nuevos[indice].replace_range(*inicio..*fin, reemplazo);
        }
    }
    let mut salida = xml.to_string();
    for indice in (0..nodos.len()).rev() {
        let (inicio, fin, _) = nodos[indice];
        salida.replace_range(inicio..fin, &nuevos[indice]);
    }
    salida
}

fn insertar_imagen_qr_xml(mut xml: String, sentinel: &str, rid: &str) -> String {
    let run_re = regex::Regex::new(r"<w:r(?:\s[^>]*)?>").expect("regex de run");
    let mut contador = 1_u32;
    while let Some(posicion) = xml.find(sentinel) {
        let Some(run_start) = run_re.find_iter(&xml[..posicion]).last().map(|m| m.start()) else {
            break;
        };
        let Some(relativo_fin) = xml[posicion..].find("</w:r>") else {
            break;
        };
        let run_end = posicion + relativo_fin + "</w:r>".len();
        let drawing = format!(
            r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="542925" cy="542925"/><wp:docPr id="{contador}" name="QR_CRAD_{contador}"/><wp:cNvGraphicFramePr/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{contador}" name="qr_crad.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="542925" cy="542925"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
        );
        xml.replace_range(run_start..run_end, &drawing);
        contador += 1;
    }
    xml
}

fn generar_png_qr(datos: &str) -> Result<Vec<u8>, FudError> {
    use std::io::Cursor;
    let codigo = qrcode::QrCode::new(datos.as_bytes())
        .map_err(|error| FudError::interno(format!("No se pudo generar el código QR: {error}")))?;
    let imagen = codigo
        .render::<image::Luma<u8>>()
        .min_dimensions(57, 57)
        .quiet_zone(true)
        .build();
    let mut bytes = Vec::new();
    image::DynamicImage::ImageLuma8(imagen)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .map_err(|error| {
            FudError::interno(format!("No se pudo generar la imagen QR: {error}"))
        })?;
    Ok(bytes)
}

fn fecha_en_letra_designacion(valor: &str) -> String {
    let limpio = valor.trim();
    if limpio.is_empty() {
        return String::new();
    }
    let fecha = limpio
        .get(0..10)
        .and_then(|parte| NaiveDate::parse_from_str(parte, "%Y-%m-%d").ok())
        .or_else(|| NaiveDate::parse_from_str(limpio, "%d/%m/%Y").ok());
    let Some(fecha) = fecha else {
        return String::new();
    };
    const MESES: [&str; 12] = [
        "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre",
        "octubre", "noviembre", "diciembre",
    ];
    format!(
        "{} de {} de {}",
        fecha.day(),
        MESES[(fecha.month() - 1) as usize],
        fecha.year()
    )
}

fn partes_oficio_designacion(num_oficio: &str, fecha: &str) -> (String, String) {
    let limpio = num_oficio.trim();
    let anio_fecha = fecha
        .trim()
        .get(0..4)
        .filter(|anio| anio.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or("")
        .to_string();
    let partes: Vec<&str> = limpio
        .split('/')
        .map(str::trim)
        .filter(|parte| !parte.is_empty())
        .collect();
    if partes.len() >= 2 {
        let ultima = partes[partes.len() - 1];
        if ultima.len() == 4 && ultima.chars().all(|c| c.is_ascii_digit()) {
            return (partes[..partes.len() - 1].join("/"), ultima.to_string());
        }
    }
    (limpio.to_string(), anio_fecha)
}

fn texto_designacion(valor: Option<&Value>, clave: &str) -> String {
    match valor.and_then(|objeto| objeto.get(clave)) {
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Number(numero)) => numero.to_string(),
        _ => String::new(),
    }
}

fn generar_docx_plantilla(
    plantilla: &[u8],
    valores: &std::collections::HashMap<&'static str, String>,
) -> Result<Vec<u8>, FudError> {
    generar_docx_plantilla_imagen(plantilla, valores, None)
}

fn generar_docx_plantilla_imagen(
    plantilla: &[u8],
    valores: &std::collections::HashMap<&'static str, String>,
    imagen: Option<(&str, &[u8])>,
) -> Result<Vec<u8>, FudError> {
    use std::io::{Cursor, Read, Write};
    let mut archivo = zip::ZipArchive::new(Cursor::new(plantilla)).map_err(|error| {
        FudError::interno(format!("No se pudo abrir la plantilla Word: {error}"))
    })?;
    let mut entradas: Vec<(String, Vec<u8>)> = Vec::new();
    for indice in 0..archivo.len() {
        let mut entrada = archivo.by_index(indice).map_err(|error| {
            FudError::interno(format!("No se pudo leer la plantilla Word: {error}"))
        })?;
        if entrada.is_dir() {
            continue;
        }
        let nombre_archivo = entrada
            .name()
            .map_err(|error| {
                FudError::interno(format!("No se pudo leer la plantilla Word: {error}"))
            })?
            .into_owned();
        let mut contenido = Vec::new();
        entrada.read_to_end(&mut contenido).map_err(|error| {
            FudError::interno(format!("No se pudo leer la plantilla Word: {error}"))
        })?;
        entradas.push((nombre_archivo, contenido));
    }
    let doc_idx = entradas
        .iter()
        .position(|(nombre, _)| nombre == "word/document.xml")
        .ok_or_else(|| FudError::interno("La plantilla Word no contiene document.xml"))?;
    let sentinel = "__QR_CRAD_IMAGE__";
    let xml_original = String::from_utf8_lossy(&entradas[doc_idx].1).into_owned();
    let mut xml = reemplazar_marcadores_xml(
        &xml_original,
        valores,
        imagen.map(|(marcador, _)| marcador),
        sentinel,
    );
    if let Some((_, png)) = imagen {
        if xml.contains(sentinel) {
            let rels_idx = entradas
                .iter()
                .position(|(nombre, _)| nombre == "word/_rels/document.xml.rels");
            let mut rels = match rels_idx {
                Some(indice) => String::from_utf8_lossy(&entradas[indice].1).into_owned(),
                None => r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_string(),
            };
            let id_re = regex::Regex::new(r#"Id="([^"]+)""#).expect("regex de relaciones");
            let mut usados = std::collections::HashSet::new();
            for captura in id_re.captures_iter(&rels) {
                usados.insert(captura[1].to_string());
            }
            let mut numero = 9001_u32;
            let rid = loop {
                let candidato = format!("rId{numero}");
                if !usados.contains(&candidato) {
                    break candidato;
                }
                numero += 1;
            };
            let relacion = format!(
                r#"<Relationship Id="{rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/qr_crad.png"/>"#
            );
            if let Some(posicion) = rels.rfind("</Relationships>") {
                rels.insert_str(posicion, &relacion);
            } else {
                rels.push_str(&relacion);
            }
            if let Some(indice) = rels_idx {
                entradas[indice].1 = rels.into_bytes();
            } else {
                entradas.push((
                    "word/_rels/document.xml.rels".to_string(),
                    rels.into_bytes(),
                ));
            }
            if let Some(ct_idx) = entradas
                .iter()
                .position(|(nombre, _)| nombre == "[Content_Types].xml")
            {
                let mut content_types = String::from_utf8_lossy(&entradas[ct_idx].1).into_owned();
                if !content_types.contains(r#"Extension="png""#) {
                    if let Some(posicion) = content_types.find('>') {
                        content_types.insert_str(
                            posicion + 1,
                            r#"<Default Extension="png" ContentType="image/png"/>"#,
                        );
                    }
                }
                entradas[ct_idx].1 = content_types.into_bytes();
            }
            xml = insertar_imagen_qr_xml(xml, sentinel, &rid);
            if let Some(indice) = entradas
                .iter()
                .position(|(nombre, _)| nombre == "word/media/qr_crad.png")
            {
                entradas[indice].1 = png.to_vec();
            } else {
                entradas.push(("word/media/qr_crad.png".to_string(), png.to_vec()));
            }
        }
    }
    let espacios = regex::Regex::new(r" {2,}").expect("regex de espacios");
    xml = espacios.replace_all(&xml, " ").to_string();
    entradas[doc_idx].1 = xml.into_bytes();
    let mut salida = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opciones = || {
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
    };
    for (nombre, contenido) in entradas {
        salida.start_file(nombre, opciones()).map_err(|error| {
            FudError::interno(format!("No se pudo generar el documento Word: {error}"))
        })?;
        salida.write_all(&contenido).map_err(|error| {
            FudError::interno(format!("No se pudo generar el documento Word: {error}"))
        })?;
    }
    let cursor = salida.finish().map_err(|error| {
        FudError::interno(format!("No se pudo cerrar el documento Word: {error}"))
    })?;
    Ok(cursor.into_inner())
}

fn generar_docx_designacion(
    valores: &std::collections::HashMap<&'static str, String>,
) -> Result<Vec<u8>, FudError> {
    generar_docx_plantilla(
        include_bytes!("../assets/plantillas/designacion.docx"),
        valores,
    )
}

fn fecha_recibo_dd_mm_yyyy(valor: &str) -> String {
    let limpio = valor.trim();
    if limpio.is_empty() {
        return String::new();
    }
    let fecha = limpio
        .get(0..10)
        .and_then(|parte| NaiveDate::parse_from_str(parte, "%Y-%m-%d").ok())
        .or_else(|| NaiveDate::parse_from_str(limpio, "%d/%m/%Y").ok());
    match fecha {
        Some(fecha) => fecha.format("%d/%m/%Y").to_string(),
        None => limpio.to_string(),
    }
}

fn separar_miles(valor: i64) -> String {
    let texto = valor.to_string();
    let mut salida = String::new();
    for (indice, caracter) in texto.chars().enumerate() {
        if indice > 0 && (texto.len() - indice) % 3 == 0 {
            salida.push(',');
        }
        salida.push(caracter);
    }
    salida
}

fn numero_a_letras(valor: i64) -> String {
    const UNIDADES: [&str; 30] = [
        "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve",
        "diez", "once", "doce", "trece", "catorce", "quince", "dieciséis", "diecisiete",
        "dieciocho", "diecinueve", "veinte", "veintiuno", "veintidós", "veintitrés",
        "veinticuatro", "veinticinco", "veintiséis", "veintisiete", "veintiocho",
        "veintinueve",
    ];
    const DECENAS: [&str; 10] = [
        "", "", "", "treinta", "cuarenta", "cincuenta", "sesenta", "setenta", "ochenta",
        "noventa",
    ];
    const CENTENAS: [&str; 10] = [
        "", "ciento", "doscientos", "trescientos", "cuatrocientos", "quinientos",
        "seiscientos", "setecientos", "ochocientos", "novecientos",
    ];
    if valor < 0 {
        return format!("menos {}", numero_a_letras(-valor));
    }
    if valor < 30 {
        return UNIDADES[valor as usize].to_string();
    }
    if valor < 100 {
        let decena = (valor / 10) as usize;
        let unidad = valor % 10;
        if unidad == 0 {
            return DECENAS[decena].to_string();
        }
        return format!("{} y {}", DECENAS[decena], UNIDADES[unidad as usize]);
    }
    if valor < 1000 {
        if valor == 100 {
            return "cien".to_string();
        }
        let centena = (valor / 100) as usize;
        let resto = valor % 100;
        if resto == 0 {
            return CENTENAS[centena].to_string();
        }
        return format!("{} {}", CENTENAS[centena], numero_a_letras(resto));
    }
    if valor < 1_000_000 {
        let miles = valor / 1000;
        let resto = valor % 1000;
        let prefijo = if miles == 1 {
            "mil".to_string()
        } else {
            format!("{} mil", numero_a_letras(miles))
        };
        if resto == 0 {
            return prefijo;
        }
        return format!("{} {}", prefijo, numero_a_letras(resto));
    }
    let millones = valor / 1_000_000;
    let resto = valor % 1_000_000;
    let prefijo = if millones == 1 {
        "un millón".to_string()
    } else {
        format!("{} millones", numero_a_letras(millones))
    };
    if resto == 0 {
        return prefijo;
    }
    format!("{} {}", prefijo, numero_a_letras(resto))
}

fn monto_recibo(costo: f64) -> String {
    let centavos = (costo.max(0.0) * 100.0).round() as i64;
    let pesos = centavos / 100;
    let resto = centavos % 100;
    let importe = format!("${}.{:02}", separar_miles(pesos), resto);
    let letra = if pesos == 0 {
        "cero".to_string()
    } else if pesos == 1 {
        "un".to_string()
    } else {
        numero_a_letras(pesos)
    };
    let unidad = if pesos == 1 { "peso" } else { "pesos" };
    format!("{importe} ({letra} {unidad} {resto:02}/100 M.N.)")
}

fn generar_docx_recibo(
    valores: &std::collections::HashMap<&'static str, String>,
) -> Result<Vec<u8>, FudError> {
    generar_docx_plantilla(include_bytes!("../assets/plantillas/recibo.docx"), valores)
}

async fn generar_recibo_histo_ayuda(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
    app: &tauri::AppHandle,
) -> Result<Value, FudError> {
    sesion.exigir("fud:leer")?;
    let pool = pool_fud(estado).await?;
    let fila = sqlx::query(
        "SELECT h.fecha::text AS fecha, \
                h.tipo_ayuda::text AS tipo_ayuda, \
                h.ambito::text AS ambito, \
                h.folio::bigint AS folio, \
                h.costo::double precision AS costo, \
                COALESCE(NULLIF(btrim(h.delegacion), ''), btrim(COALESCE(h.del_otorga, ''))) AS lugar, \
                COALESCE(to_char(h.created_at, 'HH24:MI'), '') AS hora, \
                COALESCE(btrim(h.parentesco), '') AS parentesco, \
                COALESCE(NULLIF(btrim(h.comentario), ''), NULLIF(btrim(h.observaciones), ''), '') AS descripcion, \
                COALESCE(NULLIF(btrim(regexp_replace(COALESCE(h.nombre, ''), '\\s+', ' ', 'g')), ''), '') AS receptor, \
                COALESCE( \
                    NULLIF(btrim(h.nombre_victima), ''), \
                    NULLIF(btrim(regexp_replace(concat_ws(' ', f.nombre_victima, f.apellido1_victima, f.apellido2_victima), '\\s+', ' ', 'g')), ''), \
                    COALESCE(NULLIF(btrim(regexp_replace(COALESCE(h.nombre, ''), '\\s+', ' ', 'g')), ''), '') \
                ) AS victima, \
                COALESCE(NULLIF(btrim(f.unico), ''), '') AS expediente \
         FROM histo_ayudas h \
         LEFT JOIN fuds f ON f.id = h.fud_id \
         WHERE h.id = $1 AND h.estatus = 'Activo'",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let Some(fila) = fila else {
        return Err(FudError::no_encontrado("Ayuda no encontrada"));
    };
    let texto = |columna: &str| fila.get::<String, _>(columna);
    let folio = fila.get::<i64, _>("folio");
    let costo = fila.get::<f64, _>("costo");
    let mut valores: HashMap<&'static str, String> = HashMap::new();
    valores.insert("tipo", texto("tipo_ayuda"));
    valores.insert("ambito", texto("ambito"));
    valores.insert("victima", texto("victima"));
    valores.insert("expediente", texto("expediente"));
    valores.insert("lugar", texto("lugar"));
    valores.insert("hora", texto("hora"));
    valores.insert("fecha", fecha_recibo_dd_mm_yyyy(&texto("fecha")));
    valores.insert("descripcion", texto("descripcion"));
    valores.insert("receptor", texto("receptor"));
    valores.insert("parentesco", texto("parentesco"));
    valores.insert(
        "folio",
        if folio > 0 {
            folio.to_string()
        } else {
            String::new()
        },
    );
    valores.insert("costo", monto_recibo(costo));
    let bytes = generar_docx_recibo(&valores)?;
    let nombre = format!("reporte-{id}.docx");
    let Some(ruta) = crate::guardar_bytes_descarga(app, &nombre, &bytes)
        .await
        .map_err(FudError::interno)?
    else {
        return Ok(json!({ "ok": true, "nombre": nombre, "ruta": "" }));
    };
    auditar(
        estado,
        sesion,
        "GENERAR_RECIBO",
        "histo_ayuda",
        id,
        json!({"archivo": &nombre}),
    );
    Ok(json!({
        "ok": true,
        "nombre": nombre,
        "ruta": ruta,
    }))
}

fn encabezado_designacion(
    objeto: &Value,
    institucion: Option<&Value>,
    proceso: Option<&Value>,
) -> (String, String, String) {
    let usa_proceso = !texto_designacion(proceso, "juez").trim().is_empty();
    let instancia_dirige = texto_designacion(Some(objeto), "inst_dirige");
    let mp = if !instancia_dirige.trim().is_empty() {
        instancia_dirige.trim().to_string()
    } else if usa_proceso {
        texto_designacion(proceso, "juez")
    } else {
        texto_designacion(institucion, "ministeriopublico")
    };
    let unidad = if usa_proceso {
        texto_designacion(proceso, "adscripcion")
    } else {
        texto_designacion(institucion, "adscripcion")
    };
    let fecha_origen = if usa_proceso {
        texto_designacion(proceso, "fecha")
    } else {
        texto_designacion(institucion, "fecha")
    };
    let fecha_oficio = texto_designacion(Some(objeto), "fecha_oficio");
    let fechadeloficio = if !fecha_oficio.trim().is_empty() {
        fecha_oficio.trim().to_string()
    } else {
        fecha_en_letra_designacion(&fecha_origen)
    };
    (mp, unidad, fechadeloficio)
}

async fn generar_word_designacion(
    estado: &EstadoApp,
    sesion: &Sesion,
    id: i64,
    app: &tauri::AppHandle,
) -> Result<Value, FudError> {
    sesion.exigir("designaciones:leer")?;
    let pool = pool_fud(estado).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "SELECT (to_jsonb(d) || jsonb_build_object(\
            'fud_existe', f.id IS NOT NULL, \
            'asesor_existe', a.tempid IS NOT NULL, \
            'fud_unico', f.unico, \
            'victima_nombre', trim(concat_ws(' ', f.nombre_victima, f.apellido1_victima, f.apellido2_victima)), \
            'carpeta_insti', f.carpeta_insti, \
            'oficio_insti', f.oficio_insti, \
            'asesor_nombre', a.nombre, \
            'asesor_correo', a.correo, \
            'asesor_telefono', a.telefono, \
            'asesor_sexo', a.sexo\
        ))::text \
        FROM designaciones d \
        LEFT JOIN fuds f ON f.id = d.fud_id \
        LEFT JOIN asesores a ON a.tempid = d.asesor_id \
        WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let objeto = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Designación no encontrada"))?;

    let fud_existe = objeto
        .get("fud_existe")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let fud_id = objeto.get("fud_id").and_then(Value::as_i64).unwrap_or(0);
    if !fud_existe || fud_id <= 0 {
        return Err(FudError::inprocesable("La designación no tiene expediente."));
    }
    let asesor_existe = objeto
        .get("asesor_existe")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !asesor_existe {
        return Err(FudError::inprocesable("La designación no tiene asesor."));
    }
    let Some(sexo) = objeto.get("asesor_sexo").and_then(Value::as_bool) else {
        return Err(FudError::inprocesable(
            "El asesor no tiene sexo registrado.",
        ));
    };
    let fecha_designacion = texto_designacion(Some(&objeto), "fecha");
    if fecha_designacion.trim().is_empty() {
        return Err(FudError::inprocesable("La designación no tiene fecha."));
    }
    let femenino = !sexo;

    let institucion: Option<Value> = sqlx::query_scalar::<_, String>(
        "SELECT to_jsonb(i)::text FROM instituciones i WHERE i.victima_id = $1 ORDER BY i.id DESC LIMIT 1",
    )
    .bind(fud_id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?
    .map(parsear_json);
    let proceso: Option<Value> = sqlx::query_scalar::<_, String>(
        "SELECT to_jsonb(p)::text FROM procesojs p WHERE p.victima_id = $1 ORDER BY p.id DESC LIMIT 1",
    )
    .bind(fud_id)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?
    .map(parsear_json);

    let (mp, unidad, fechadeloficio) =
        encabezado_designacion(&objeto, institucion.as_ref(), proceso.as_ref());

    let carpeta_institucion = texto_designacion(institucion.as_ref(), "carpeta");
    let proceso_judicial = texto_designacion(proceso.as_ref(), "procesojudicial");
    let carpeta_fud = texto_designacion(Some(&objeto), "carpeta_insti");
    let carpeta = if !carpeta_institucion.trim().is_empty() {
        format!("CARPETA DE INVESTIGACIÓN: {carpeta_institucion}")
    } else if !proceso_judicial.trim().is_empty() {
        format!("CAUSA PENAL: {proceso_judicial}")
    } else if !carpeta_fud.trim().is_empty() {
        format!("CARPETA DE INVESTIGACIÓN: {carpeta_fud}")
    } else {
        String::new()
    };

    let oficio_fud = texto_designacion(Some(&objeto), "oficio_insti");
    let oficiom = if carpeta_institucion.trim().is_empty() {
        let oficio_proceso = texto_designacion(proceso.as_ref(), "oficiocanalizacion");
        if oficio_proceso.is_empty() {
            oficio_fud
        } else {
            oficio_proceso
        }
    } else {
        let oficio_institucion = texto_designacion(institucion.as_ref(), "oficio");
        if oficio_institucion.is_empty() {
            oficio_fud
        } else {
            oficio_institucion
        }
    };

    let (oficio, anio_oficio) = partes_oficio_designacion(
        &texto_designacion(Some(&objeto), "num_oficio_saj"),
        &fecha_designacion,
    );
    let mut valores: std::collections::HashMap<&'static str, String> =
        std::collections::HashMap::new();
    valores.insert("FECHA", fecha_en_letra_designacion(&fecha_designacion));
    valores.insert("carpeta", carpeta);
    valores.insert("OFICIO", oficio);
    valores.insert("nY", anio_oficio);
    valores.insert("mp", mp);
    valores.insert("unidad", unidad);
    valores.insert("oficiom", oficiom);
    valores.insert("fechadeloficio", fechadeloficio);
    valores.insert(
        "lalicenciada",
        if femenino {
            "a la licenciada"
        } else {
            "al licenciado"
        }
        .to_string(),
    );
    valores.insert(
        "ASESOR",
        texto_designacion(Some(&objeto), "asesor_nombre"),
    );
    valores.insert(
        "AsesoraJurídica",
        if femenino {
            "Asesora Jurídica"
        } else {
            "Asesor Jurídico"
        }
        .to_string(),
    );
    valores.insert(
        "NOMBREVICTIMA",
        texto_designacion(Some(&objeto), "victima_nombre"),
    );
    valores.insert("asesorla", if femenino { "la" } else { "el" }.to_string());
    valores.insert(
        "femmas",
        if femenino {
            "Asesora Jurídica Asignada"
        } else {
            "Asesor Jurídico Asignado"
        }
        .to_string(),
    );
    valores.insert(
        "MAIL",
        texto_designacion(Some(&objeto), "asesor_correo"),
    );
    valores.insert(
        "TELEFONO",
        texto_designacion(Some(&objeto), "asesor_telefono"),
    );
    valores.insert(
        "licla",
        if femenino { "Licda" } else { "Lic" }.to_string(),
    );
    valores.insert(
        "unico",
        texto_designacion(Some(&objeto), "fud_unico"),
    );

    let bytes = generar_docx_designacion(&valores)?;
    let crudo = format!(
        "designacion_{}_{}.docx",
        texto_designacion(Some(&objeto), "fud_unico"),
        id
    );
    let nombre: String = crudo
        .chars()
        .map(|caracter| {
            if caracter.is_ascii_alphanumeric() || matches!(caracter, '_' | '-' | '.') {
                caracter
            } else {
                '_'
            }
        })
        .collect();
    let Some(ruta) = crate::guardar_bytes_descarga(app, &nombre, &bytes)
        .await
        .map_err(FudError::interno)?
    else {
        return Ok(json!({ "ok": true, "nombre": nombre, "ruta": "" }));
    };
    sqlx::query("UPDATE designaciones SET \"NameFile\" = $1, updated_at = NOW() WHERE id = $2")
        .bind(&nombre)
        .bind(id)
        .execute(&pool)
        .await
        .map_err(error_datos)?;
    auditar(
        estado,
        sesion,
        "GENERAR_WORD",
        "designacion",
        id,
        json!({"archivo": &nombre}),
    );
    Ok(json!({
        "ok": true,
        "nombre": nombre,
        "ruta": ruta,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormatoRegistro {
    AcuerdoInicio,
    Dictamen,
    AcuerdoRegistro,
    Notificacion,
    Memorandum,
}

impl FormatoRegistro {
    fn desde_slug(valor: &str) -> Option<Self> {
        match valor {
            "acuerdo-inicio" => Some(Self::AcuerdoInicio),
            "dictamen" => Some(Self::Dictamen),
            "acuerdo-registro" => Some(Self::AcuerdoRegistro),
            "notificacion" => Some(Self::Notificacion),
            "memorandum" => Some(Self::Memorandum),
            _ => None,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::AcuerdoInicio => "acuerdo_inicio",
            Self::Dictamen => "dictamen",
            Self::AcuerdoRegistro => "acuerdo_registro",
            Self::Notificacion => "notificacion",
            Self::Memorandum => "memorandum",
        }
    }

    fn plantilla(self) -> &'static [u8] {
        match self {
            Self::AcuerdoInicio => {
                include_bytes!("../assets/plantillas/registro_acuerdo_inicio.docx")
            }
            Self::Dictamen => include_bytes!("../assets/plantillas/registro_dictamen.docx"),
            Self::AcuerdoRegistro => {
                include_bytes!("../assets/plantillas/registro_acuerdo_registro.docx")
            }
            Self::Notificacion => {
                include_bytes!("../assets/plantillas/registro_notificacion.docx")
            }
            Self::Memorandum => include_bytes!("../assets/plantillas/registro_memorandum.docx"),
        }
    }

    fn requiere_qr(self) -> bool {
        matches!(self, Self::Notificacion | Self::Memorandum)
    }
}

fn parsear_formato_registro(valor: &str) -> Result<FormatoRegistro, FudError> {
    FormatoRegistro::desde_slug(valor)
        .ok_or_else(|| FudError::solicitud_invalida("Formato de registro no permitido"))
}

fn iniciales_usuario(nombre: &str) -> String {
    let iniciales = nombre
        .split_whitespace()
        .filter_map(|parte| parte.chars().next())
        .collect::<String>();
    let recorte = iniciales.chars().take(4).collect::<String>();
    if recorte.is_empty() {
        "CRAD".to_string()
    } else {
        recorte.to_uppercase()
    }
}

fn valores_fecha_formula(formula: &str) -> (String, String, String) {
    const MESES: [&str; 12] = [
        "Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto",
        "Septiembre", "Octubre", "Noviembre", "Diciembre",
    ];
    let ahora = Local::now();
    let dia_actual = ahora.format("%d").to_string();
    let mes_actual = MESES[(ahora.month() - 1) as usize].to_string();
    let anio_actual = ahora.format("%Y").to_string();
    if formula.trim().is_empty() {
        return (dia_actual, mes_actual, anio_actual);
    }
    let partes: Vec<&str> = formula.split('/').collect();
    let dia = partes.first().copied().unwrap_or("").to_string();
    let mes = match partes.get(1) {
        Some(valor) => {
            let indice: i64 = valor.trim().parse().unwrap_or(0);
            if (1..=12).contains(&indice) {
                MESES[(indice - 1) as usize].to_string()
            } else {
                mes_actual
            }
        }
        None => mes_actual,
    };
    let anio = partes
        .get(2)
        .map(|valor| valor.to_string())
        .unwrap_or(anio_actual);
    (dia, mes, anio)
}

async fn generar_formato_registro(
    estado: &EstadoApp,
    sesion: &Sesion,
    id_db: i64,
    formato: FormatoRegistro,
    app: &tauri::AppHandle,
) -> Result<Value, FudError> {
    sesion.exigir_modulo_registro("registros:leer")?;
    let pool = pool_fud(estado).await?;
    asegurar_tabla_registros(&pool).await?;
    let fila: Option<String> = sqlx::query_scalar(
        "SELECT to_jsonb(b)::text FROM \"BD_\" b WHERE b.\"id_db\" = $1",
    )
    .bind(id_db)
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let objeto = fila
        .map(parsear_json)
        .ok_or_else(|| FudError::no_encontrado("Registro no encontrado"))?;
    let texto = |clave: &str| texto_designacion(Some(&objeto), clave);

    let fud_id = objeto
        .as_object()
        .and_then(|mapa| objeto_a_i64(mapa, "id"));
    let solicitante = match fud_id {
        Some(fid) => sqlx::query_scalar::<_, Option<i32>>(
            "SELECT solicitante FROM fuds WHERE id = $1 LIMIT 1",
        )
        .bind(fid)
        .fetch_optional(&pool)
        .await
        .map_err(error_datos)?
        .flatten(),
        None => None,
    };
    let noifmp = if solicitante == Some(4) {
        " y al Agente del Ministerio Público"
    } else {
        ""
    };

    let usuario_nombre = if sesion.correo.trim().is_empty() {
        String::new()
    } else {
        sqlx::query_scalar::<_, String>(
            "SELECT COALESCE(name, '') FROM users WHERE lower(email) = lower($1) ORDER BY id LIMIT 1",
        )
        .bind(sesion.correo.trim())
        .fetch_optional(&pool)
        .await
        .map_err(error_datos)?
        .unwrap_or_default()
    };
    let nombre_usuario = if usuario_nombre.trim().is_empty() {
        sesion.nombre.clone()
    } else {
        usuario_nombre
    };
    let iniciales = iniciales_usuario(&nombre_usuario);

    let daiv: Option<(String, String)> = sqlx::query_as(
        "SELECT COALESCE(nombre, ''), COALESCE(puesto, '') FROM destinatarios WHERE area_departamento = 'DAIV' ORDER BY id LIMIT 1",
    )
    .fetch_optional(&pool)
    .await
    .map_err(error_datos)?;
    let (nombredaiv, cargodaiv) = match daiv {
        Some((nombre, puesto)) => (
            nombre,
            if puesto.trim().is_empty() {
                "Dirección de Ayuda Inmediata a Víctimas".to_string()
            } else {
                puesto
            },
        ),
        None => (
            String::new(),
            "Dirección de Ayuda Inmediata a Víctimas".to_string(),
        ),
    };

    let (diafdf, mes, anio) = valores_fecha_formula(&texto("formula"));
    let adscritadbc = if texto("SEXOABODADO").trim().to_uppercase() == "MUJER" {
        "adscrita"
    } else {
        "adscrito"
    };
    let fracciondb = if texto("tipvictima").trim() == "Víctima Directa" {
        "I"
    } else {
        "II"
    };
    let ella = if texto("sexocol2").trim() == "Mujer" {
        "a"
    } else {
        "o"
    };

    let mut valores: HashMap<&'static str, String> = HashMap::new();
    valores.insert("FORMATO_CRAD", String::new());
    valores.insert("noifMP", noifmp.to_string());
    valores.insert("diafdf", diafdf);
    valores.insert("mes", mes);
    valores.insert("anio", anio);
    valores.insert("nombredaiv", nombredaiv);
    valores.insert("cargodaiv", cargodaiv);
    valores.insert("memoatencion", texto("memoatencion"));
    valores.insert("Oficio_archivo", texto("Oficio_archivo"));
    valores.insert("numerodedictamen", texto("numerodedictamen"));
    valores.insert("tipvictima", texto("tipvictima"));
    valores.insert("REGISTRO", texto("REGISTRO"));
    valores.insert("memodireccion", texto("memodireccion"));
    valores.insert("oficio_reg", texto("oficio_reg"));
    valores.insert("fechamemo", texto("fechamemo"));
    valores.insert("oficiomp", texto("oficiomp"));
    valores.insert("MinisterioPublico", texto("MinisterioPublico"));
    valores.insert("cargomp", texto("cargomp"));
    valores.insert("unidadespecializada", texto("unidadespecializada"));
    valores.insert("dependenciamp", texto("dependenciamp"));
    valores.insert("determinacionmp", texto("determinacionmp"));
    valores.insert("nombrevictima", texto("nombrevictima"));
    valores.insert("nombredelfamiliar", texto("nombredelfamiliar"));
    valores.insert("delitovictima", texto("delitovictima"));
    valores.insert("numeroexpediente", texto("FolioFUD"));
    valores.insert("AnioExpediente", texto("AnioExpediente"));
    valores.insert("fechaoficiomp", texto("fechaoficiomp"));
    valores.insert("adscritadbc", adscritadbc.to_string());
    valores.insert("fracciondb", fracciondb.to_string());
    valores.insert("encargado", "la Dirección".to_string());
    valores.insert("iniciales", iniciales);
    valores.insert("CCUUID", texto("id"));
    valores.insert("Ellavictima", ella.to_string());
    valores.insert("QR_CRAD", String::new());

    let qr_png = if formato.requiere_qr() {
        let datos_qr = format!("{}_{}", Uuid::new_v4(), id_db);
        match generar_png_qr(&datos_qr) {
            Ok(png) => Some(png),
            Err(error) => {
                eprintln!(
                    "[FUD] no se pudo generar el QR del registro {id_db}: {}",
                    error.mensaje
                );
                None
            }
        }
    } else {
        None
    };
    let bytes = generar_docx_plantilla_imagen(
        formato.plantilla(),
        &valores,
        qr_png
            .as_ref()
            .map(|png| ("QR_CRAD", png.as_slice())),
    )?;
    let nombre = format!("{}_{}.docx", id_db, formato.slug());
    let Some(ruta) = crate::guardar_bytes_descarga(app, &nombre, &bytes)
        .await
        .map_err(FudError::interno)?
    else {
        return Ok(json!({ "ok": true, "nombre": nombre, "ruta": "" }));
    };
    auditar(
        estado,
        sesion,
        "GENERAR_FORMATO",
        "registro",
        id_db,
        json!({"formato": formato.slug(), "archivo": &nombre}),
    );
    Ok(json!({
        "ok": true,
        "nombre": nombre,
        "ruta": ruta,
    }))
}

impl Sesion {
    fn es_administrador(&self) -> bool {
        self.roles.iter().any(|rol| rol == "ADMINISTRADOR")
    }

    fn es_perfil_registro(&self) -> bool {
        self.roles
            .iter()
            .any(|rol| rol.trim().eq_ignore_ascii_case("REGISTRO"))
    }

    fn exigir_modulo_registro(&self, permiso: &str) -> Result<(), FudError> {
        if !self.es_administrador() && !self.es_perfil_registro() {
            return Err(FudError::prohibido(
                "El módulo Registro solo está disponible para el perfil Registro y el administrador",
            ));
        }
        self.exigir(permiso)
    }

    fn puede(&self, permiso: &str) -> bool {
        self.es_administrador() || self.permisos.iter().any(|p| p == permiso)
    }

    fn exigir(&self, permiso: &str) -> Result<(), FudError> {
        if self.puede(permiso) {
            Ok(())
        } else {
            Err(FudError::prohibido(format!(
                "La operación requiere el permiso {permiso}"
            )))
        }
    }
}

fn normalizar_espacios_curp(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalizar_busqueda(texto: &str) -> String {
    normalizar_espacios_curp(texto)
        .to_lowercase()
        .chars()
        .map(|caracter| match caracter {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            otro => otro,
        })
        .collect()
}

fn es_etiqueta_curp(linea: &str) -> bool {
    let minusculas = linea.trim().to_lowercase();
    [
        "nombres",
        "nombre(s)",
        "nombre (s)",
        "nombre",
        "primer apellido",
        "apellido paterno",
        "segundo apellido",
        "apellido materno",
        "fecha de nacimiento",
        "curp",
        "sexo",
        "nacionalidad",
        "entidad de nacimiento",
    ]
    .iter()
    .any(|etiqueta| minusculas.starts_with(etiqueta))
}

fn valor_etiqueta_curp(lineas: &[String], etiquetas: &[&str]) -> Option<String> {
    for (indice, linea) in lineas.iter().enumerate() {
        let minusculas = linea.to_lowercase();
        for etiqueta in etiquetas {
            if minusculas.starts_with(etiqueta) {
                let resto = linea[etiqueta.len()..]
                    .trim_start_matches(|caracter: char| {
                        caracter == ':' || caracter == '-' || caracter.is_whitespace()
                    })
                    .trim();
                if !resto.is_empty() && !es_etiqueta_curp(resto) {
                    return Some(normalizar_espacios_curp(resto));
                }
                for siguiente in lineas.iter().skip(indice + 1) {
                    if es_etiqueta_curp(siguiente) {
                        break;
                    }
                    let valor = siguiente.trim();
                    if !valor.is_empty() {
                        return Some(normalizar_espacios_curp(valor));
                    }
                }
            }
        }
    }
    None
}

fn normalizar_fecha_curp(valor: &str) -> Option<String> {
    let fecha_dmy = regex::Regex::new(r"(\d{1,2})[/\-.](\d{1,2})[/\-.](\d{4})").ok()?;
    if let Some(capturas) = fecha_dmy.captures(valor) {
        let dia: u32 = capturas.get(1)?.as_str().parse().ok()?;
        let mes: u32 = capturas.get(2)?.as_str().parse().ok()?;
        let anio: i32 = capturas.get(3)?.as_str().parse().ok()?;
        return NaiveDate::from_ymd_opt(anio, mes, dia)
            .map(|fecha| fecha.format("%Y-%m-%d").to_string());
    }
    let fecha_iso = regex::Regex::new(r"(\d{4})-(\d{1,2})-(\d{1,2})").ok()?;
    let capturas = fecha_iso.captures(valor)?;
    let anio: i32 = capturas.get(1)?.as_str().parse().ok()?;
    let mes: u32 = capturas.get(2)?.as_str().parse().ok()?;
    let dia: u32 = capturas.get(3)?.as_str().parse().ok()?;
    NaiveDate::from_ymd_opt(anio, mes, dia)
        .map(|fecha| fecha.format("%Y-%m-%d").to_string())
}

const ENTIDADES_CURP: &[(&str, &str)] = &[
    ("AS", "Aguascalientes"),
    ("BC", "Baja California"),
    ("BS", "Baja California Sur"),
    ("CC", "Campeche"),
    ("CL", "Coahuila"),
    ("CM", "Colima"),
    ("CS", "Chiapas"),
    ("CH", "Chihuahua"),
    ("DF", "Ciudad de México"),
    ("DG", "Durango"),
    ("GT", "Guanajuato"),
    ("GR", "Guerrero"),
    ("HG", "Hidalgo"),
    ("JC", "Jalisco"),
    ("MC", "Estado de México"),
    ("MN", "Michoacán"),
    ("MS", "Morelos"),
    ("NT", "Nayarit"),
    ("NL", "Nuevo León"),
    ("OC", "Oaxaca"),
    ("PL", "Puebla"),
    ("QT", "Querétaro"),
    ("QR", "Quintana Roo"),
    ("SP", "San Luis Potosí"),
    ("SL", "Sinaloa"),
    ("SR", "Sonora"),
    ("TC", "Tabasco"),
    ("TS", "Tamaulipas"),
    ("TL", "Tlaxcala"),
    ("VZ", "Veracruz"),
    ("YN", "Yucatán"),
    ("ZS", "Zacatecas"),
    ("NE", "Nacido en el Extranjero"),
];

fn quitar_acentos_curp(texto: &str) -> String {
    texto
        .chars()
        .map(|c| match c {
            'Á' | 'á' => 'A',
            'É' | 'é' => 'E',
            'Í' | 'í' => 'I',
            'Ó' | 'ó' => 'O',
            'Ú' | 'ú' | 'Ü' | 'ü' => 'U',
            'Ñ' | 'ñ' => 'N',
            otro => otro.to_ascii_uppercase(),
        })
        .collect()
}

fn capitalizar_entidad_curp(texto: &str) -> String {
    texto
        .split_whitespace()
        .map(|palabra| {
            let mut caracteres = palabra.chars();
            match caracteres.next() {
                Some(primero) => {
                    let mut resultado = primero.to_uppercase().to_string();
                    resultado.push_str(&caracteres.as_str().to_lowercase());
                    resultado
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalizar_entidad_curp(valor: &str) -> String {
    let limpio = normalizar_espacios_curp(valor);
    if limpio.is_empty() {
        return String::new();
    }
    let clave = quitar_acentos_curp(&limpio.to_uppercase());
    for (_, nombre) in ENTIDADES_CURP {
        if quitar_acentos_curp(&nombre.to_uppercase()) == clave {
            return (*nombre).to_string();
        }
    }
    match clave.as_str() {
        "ESTADO DE MEXICO" => "Estado de México".to_string(),
        "DISTRITO FEDERAL" => "Ciudad de México".to_string(),
        "VERACRUZ DE IGNACIO DE LA LLAVE" => "Veracruz".to_string(),
        _ => capitalizar_entidad_curp(&limpio),
    }
}

fn entidad_desde_curp(curp: &str) -> String {
    let codigo: String = curp.chars().skip(11).take(2).collect();
    let codigo = codigo.to_uppercase();
    ENTIDADES_CURP
        .iter()
        .find(|(clave, _)| *clave == codigo)
        .map(|(_, nombre)| (*nombre).to_string())
        .unwrap_or_default()
}

fn normalizar_pais_curp(valor: &str) -> String {
    let limpio = normalizar_espacios_curp(valor);
    if limpio.is_empty() {
        return "México".to_string();
    }
    let clave = quitar_acentos_curp(&limpio.to_uppercase());
    if matches!(
        clave.as_str(),
        "MEXICO" | "ESTADOS UNIDOS MEXICANOS" | "MEXICANA"
    ) {
        "México".to_string()
    } else {
        capitalizar_entidad_curp(&limpio)
    }
}

fn normalizar_sexo_curp(valor: &str) -> String {
    let sexo = valor.trim().to_uppercase();
    if sexo.is_empty() {
        return String::new();
    }
    if sexo.starts_with('M') || sexo == "FEMENINO" {
        "Mujer".to_string()
    } else if sexo.starts_with('H') || sexo == "MASCULINO" {
        "Hombre".to_string()
    } else {
        String::new()
    }
}

fn sexo_desde_curp(curp: &str) -> String {
    match curp.chars().nth(10).map(|c| c.to_ascii_uppercase()) {
        Some('H') => "Hombre".to_string(),
        Some('M') => "Mujer".to_string(),
        _ => String::new(),
    }
}

fn extraer_datos_curp_texto(texto: &str) -> Result<Value, String> {
    let re_curp = regex::Regex::new(r"(?i)\b[A-Z]{4}\d{6}[HM][A-Z]{5}[A-Z0-9]\d\b")
        .map_err(|error| error.to_string())?;
    let curp = re_curp
        .find(texto)
        .map(|coincidencia| coincidencia.as_str().trim().to_uppercase())
        .ok_or_else(|| "No se encontró una CURP válida en el PDF".to_string())?;
    let lineas: Vec<String> = texto
        .lines()
        .map(|linea| linea.trim().trim_matches('\u{feff}').trim().to_string())
        .filter(|linea| !linea.is_empty())
        .collect();
    let nombre =
        valor_etiqueta_curp(&lineas, &["nombres", "nombre(s)", "nombre (s)", "nombre"])
            .unwrap_or_default();
    let apellido1 =
        valor_etiqueta_curp(&lineas, &["primer apellido", "apellido paterno"]).unwrap_or_default();
    let apellido2 =
        valor_etiqueta_curp(&lineas, &["segundo apellido", "apellido materno"]).unwrap_or_default();
    let fecha_nacimiento = valor_etiqueta_curp(&lineas, &["fecha de nacimiento"])
        .and_then(|valor| normalizar_fecha_curp(&valor))
        .unwrap_or_default();
    let pais = valor_etiqueta_curp(&lineas, &["pais", "país"])
        .map(|valor| normalizar_pais_curp(&valor))
        .unwrap_or_else(|| "México".to_string());
    let entidad = valor_etiqueta_curp(
        &lineas,
        &["entidad de registro", "entidad de nacimiento", "entidad federativa"],
    )
    .map(|valor| normalizar_entidad_curp(&valor))
    .filter(|valor| !valor.is_empty())
    .unwrap_or_else(|| entidad_desde_curp(&curp));
    let municipio = valor_etiqueta_curp(&lineas, &["municipio", "municipio de nacimiento"])
        .map(|valor| capitalizar_entidad_curp(&valor))
        .unwrap_or_default();
    if nombre.is_empty()
        && apellido1.is_empty()
        && apellido2.is_empty()
        && fecha_nacimiento.is_empty()
    {
        return Err("El PDF de CURP no contiene los datos de la víctima".to_string());
    }
    let sexo = sexo_desde_curp(&curp);
    Ok(json!({
        "nombre": nombre,
        "apellido1": apellido1,
        "apellido2": apellido2,
        "fecha_nacimiento": fecha_nacimiento,
        "curp": curp,
        "sexo": sexo,
        "pais": pais,
        "entidad": entidad,
        "municipio": municipio,
    }))
}

fn extraer_datos_curp_qr(contenido: &str) -> Option<Value> {
    let partes: Vec<&str> = contenido.split('|').collect();
    if partes.len() < 7 {
        return None;
    }
    let curp = partes[0].trim().to_uppercase();
    let re_curp = regex::Regex::new(r"(?i)^[A-Z]{4}\d{6}[HM][A-Z]{5}[A-Z0-9]\d$").ok()?;
    if !re_curp.is_match(&curp) {
        return None;
    }
    let apellido1 = normalizar_espacios_curp(partes[2]);
    let apellido2 = normalizar_espacios_curp(partes[3]);
    let nombre = normalizar_espacios_curp(partes[4]);
    let fecha_nacimiento = normalizar_fecha_curp(partes[6]).unwrap_or_default();
    if nombre.is_empty()
        && apellido1.is_empty()
        && apellido2.is_empty()
        && fecha_nacimiento.is_empty()
    {
        return None;
    }
    let sexo = normalizar_sexo_curp(partes.get(5).copied().unwrap_or(""));
    let sexo = if sexo.is_empty() {
        sexo_desde_curp(&curp)
    } else {
        sexo
    };
    let pais = "México".to_string();
    let entidad = normalizar_entidad_curp(partes.get(7).copied().unwrap_or(""));
    let entidad = if entidad.is_empty() {
        entidad_desde_curp(&curp)
    } else {
        entidad
    };
    let municipio = partes
        .get(9)
        .map(|valor| capitalizar_entidad_curp(valor))
        .unwrap_or_default();
    Some(json!({
        "nombre": nombre,
        "apellido1": apellido1,
        "apellido2": apellido2,
        "fecha_nacimiento": fecha_nacimiento,
        "curp": curp,
        "sexo": sexo,
        "pais": pais,
        "entidad": entidad,
        "municipio": municipio,
    }))
}

fn extraer_datos_curp_qr_imagen(imagen: &image::GrayImage) -> Option<Value> {
    let (ancho, alto) = image::GenericImageView::dimensions(imagen);
    if ancho == 0 || alto == 0 {
        return None;
    }
    for factor in [1u32, 2, 3, 4, 6, 8] {
        let ampliada = image::imageops::resize(
            imagen,
            ancho * factor,
            alto * factor,
            image::imageops::FilterType::Nearest,
        );
        let mut preparada = rqrr::PreparedImage::prepare_from_greyscale(
            ampliada.width() as usize,
            ampliada.height() as usize,
            |x, y| ampliada.get_pixel(x as u32, y as u32)[0],
        );
        for grid in preparada.detect_grids() {
            if let Ok((_meta, contenido)) = grid.decode() {
                if let Some(datos) = extraer_datos_curp_qr(&contenido) {
                    return Some(datos);
                }
            }
        }
    }
    None
}

fn extraer_datos_curp_qr_pdf(bytes: &[u8]) -> Option<Value> {
    let documento = lopdf::Document::load_mem(bytes).ok()?;
    for objeto in documento.objects.values() {
        let lopdf::Object::Stream(stream) = objeto else {
            continue;
        };
        let Ok(imagen) = image::load_from_memory(&stream.content) else {
            continue;
        };
        let luma = imagen.to_luma8();
        if let Some(datos) = extraer_datos_curp_qr_imagen(&luma) {
            return Some(datos);
        }
    }
    None
}

fn extraer_datos_curp_pdf(bytes: &[u8]) -> Result<Value, String> {
    if let Some(datos) = extraer_datos_curp_qr_pdf(bytes) {
        return Ok(datos);
    }
    let texto = pdf_extract::extract_text_from_mem(bytes)
        .map_err(|error| format!("No se pudo leer el PDF de CURP: {error}"))?;
    extraer_datos_curp_texto(&texto)
}

#[tauri::command]
pub async fn fud_leer_curp_binario(
    request: tauri::ipc::Request<'_>,
    _estado: tauri::State<'_, EstadoApp>,
) -> Result<Value, String> {
    let (_meta, bytes) = crate::desempaquetar_binario(&request)?;
    if bytes.is_empty() {
        return Err("El archivo está vacío".to_string());
    }
    if bytes.len() > 10 * 1024 * 1024 {
        return Err("El archivo supera el límite de 10 MiB".to_string());
    }
    if !bytes.starts_with(b"%PDF-") {
        return Err("El archivo no es un PDF válido".to_string());
    }
    extraer_datos_curp_pdf(&bytes)
}

#[cfg(test)]
mod pruebas_formatos_registro {
    use super::*;
    use std::collections::HashMap;
    use std::io::Read;

    fn valores_prueba() -> HashMap<&'static str, String> {
        let mut valores = HashMap::new();
        for (clave, valor) in [
            ("FORMATO_CRAD", "CRAD"),
            ("noifMP", " y al Agente del Ministerio Público"),
            ("diafdf", "02"),
            ("mes", "Enero"),
            ("anio", "2025"),
            ("nombredaiv", "MICHEL LORANCA SÁNCHEZ"),
            ("cargodaiv", "TITULAR DE LA DIRECCIÓN"),
            ("memoatencion", "CEEAVIPUE/DAIV/0001/2025"),
            ("Oficio_archivo", "OF-1"),
            ("numerodedictamen", "DICT-1"),
            ("tipvictima", "Víctima Directa"),
            ("REGISTRO", "42"),
            ("memodireccion", "CEEAVI/DREV/00001/2025"),
            ("oficio_reg", "CEEAVIPUE/DREV/00001/2025"),
            ("fechamemo", "02 de enero de 2025"),
            ("oficiomp", "MP-1"),
            ("MinisterioPublico", "FISCALÍA"),
            ("cargomp", "Agente del Ministerio Público"),
            ("unidadespecializada", "Unidad"),
            ("dependenciamp", "FISCALÍA GENERAL"),
            ("determinacionmp", "Determinación"),
            ("nombrevictima", "ANA PÉREZ"),
            ("nombredelfamiliar", "MARÍA PÉREZ"),
            ("delitovictima", "VIOLACIÓN A DERECHOS HUMANOS"),
            ("numeroexpediente", "00000001/2025"),
            ("AnioExpediente", "2025"),
            ("fechaoficiomp", "01/01/2025"),
            ("adscritadbc", "adscrita"),
            ("fracciondb", "I"),
            ("encargado", "la Dirección"),
            ("iniciales", "CRAD"),
            ("CCUUID", "1"),
            ("Ellavictima", "a"),
            ("QR_CRAD", ""),
        ] {
            valores.insert(clave, valor.to_string());
        }
        valores
    }

    #[test]
    fn genera_los_cinco_formatos_sin_marcadores_pendientes() {
        let valores = valores_prueba();
        let qr = generar_png_qr("uuid_prueba_1").expect("debe generar QR");
        assert!(qr.starts_with(b"\x89PNG\r\n\x1a\n"));
        for formato in [
            FormatoRegistro::AcuerdoInicio,
            FormatoRegistro::Dictamen,
            FormatoRegistro::AcuerdoRegistro,
            FormatoRegistro::Notificacion,
            FormatoRegistro::Memorandum,
        ] {
            let imagen = formato
                .requiere_qr()
                .then_some(("QR_CRAD", qr.as_slice()));
            let bytes = generar_docx_plantilla_imagen(formato.plantilla(), &valores, imagen)
                .expect("debe generar el formato");
            let mut archivo = zip::ZipArchive::new(std::io::Cursor::new(bytes))
                .expect("docx válido");
            let mut xml = String::new();
            archivo
                .by_name("word/document.xml")
                .expect("document.xml")
                .read_to_string(&mut xml)
                .expect("leer document.xml");
            let texto = regex::Regex::new(r"<[^>]+>")
                .unwrap()
                .replace_all(&xml, "")
                .into_owned();
            assert!(
                !texto.contains("${"),
                "quedaron marcadores en {}: {texto}",
                formato.slug()
            );
            assert!(!xml.contains("__QR_CRAD_IMAGE__"));
            if formato.requiere_qr() {
                assert!(xml.contains("<w:drawing"));
                assert!(archivo.by_name("word/media/qr_crad.png").is_ok());
                let mut rels = String::new();
                archivo
                    .by_name("word/_rels/document.xml.rels")
                    .expect("rels")
                    .read_to_string(&mut rels)
                    .expect("leer rels");
                assert!(rels.contains("media/qr_crad.png"));
            } else {
                assert!(archivo.by_name("word/media/qr_crad.png").is_err());
            }
        }
    }

    #[test]
    fn calcula_fecha_de_formula_e_iniciales() {
        assert_eq!(
            valores_fecha_formula("02/01/2025"),
            ("02".to_string(), "Enero".to_string(), "2025".to_string())
        );
        assert_eq!(iniciales_usuario("Ana María Pérez López"), "AMPL");
        assert_eq!(iniciales_usuario(""), "CRAD");
    }
}

#[cfg(test)]
mod pruebas_recibo {
    use super::*;
    use std::io::Read;

    #[test]
    fn formatea_fecha_recibo() {
        assert_eq!(fecha_recibo_dd_mm_yyyy("2026-02-09"), "09/02/2026");
        assert_eq!(fecha_recibo_dd_mm_yyyy("2026-02-09 00:00:00"), "09/02/2026");
        assert_eq!(fecha_recibo_dd_mm_yyyy("09/02/2026"), "09/02/2026");
    }

    #[test]
    fn genera_recibo_de_ayuda_mental_psicologica() {
        let mut valores: HashMap<&'static str, String> = HashMap::new();
        for (clave, valor) in [
            ("tipo", "MENTAL"),
            ("ambito", "Psicológico"),
            ("victima", "XIMENA NICOLE REYES HERNANDEZ"),
            ("expediente", "00005926/2026"),
            ("lugar", "CA PUE"),
            ("hora", "11:13"),
            ("fecha", "24/12/2026"),
            ("descripcion", "TERAPIA PSICOLÓGICA SIN COSTO"),
            ("receptor", "MELISSA HERNANDEZ MARTINEZ"),
            ("parentesco", "VÍCTIMA INDIRECTA/MADRE"),
            ("folio", "1529"),
            ("costo", "$0.00 (cero pesos 00/100 M.N.)"),
        ] {
            valores.insert(clave, valor.to_string());
        }
        let bytes = generar_docx_recibo(&valores).expect("debe generar el recibo");
        let mut archivo =
            zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("docx válido");
        let mut xml = String::new();
        archivo
            .by_name("word/document.xml")
            .expect("debe incluir document.xml")
            .read_to_string(&mut xml)
            .expect("debe leer document.xml");
        for esperado in [
            "MENTAL",
            "Psicológico",
            "XIMENA NICOLE REYES HERNANDEZ",
            "00005926/2026",
            "CA PUE",
            "11:13",
            "24/12/2026",
            "TERAPIA PSICOLÓGICA SIN COSTO",
            "MELISSA HERNANDEZ MARTINEZ",
            "VÍCTIMA INDIRECTA/MADRE",
            "1529",
            "$0.00 (cero pesos 00/100 M.N.)",
        ] {
            assert!(xml.contains(esperado), "falta {esperado}");
        }
        assert!(!xml.contains("${"), "quedaron marcadores sin sustituir");
        assert!(!xml.contains("JULIO GASPAR HORTA"));
        assert!(!xml.contains("DERECHOS SEXUALES Y REPRODUCTIVOS"));
    }

    #[test]
    fn formatea_monto_recibo() {
        assert_eq!(monto_recibo(0.0), "$0.00 (cero pesos 00/100 M.N.)");
        assert_eq!(
            monto_recibo(1234.56),
            "$1,234.56 (mil doscientos treinta y cuatro pesos 56/100 M.N.)"
        );
    }

    #[test]
    fn genera_designacion_con_plantilla_actualizada() {
        let mut valores = std::collections::HashMap::new();
        for (clave, valor) in [
            ("FECHA", "1 de diciembre de 2026"),
            ("carpeta", "CARPETA DE INVESTIGACIÓN: NUC-1"),
            ("OFICIO", "123"),
            ("nY", "2026"),
            ("mp", "Agente del Ministerio Público"),
            ("unidad", "Unidad de Investigación"),
            ("oficiom", "OF-1"),
            ("fechadeloficio", "30 de noviembre de 2026"),
            ("lalicenciada", "a la licenciada"),
            ("ASESOR", "Ana Pérez"),
            ("AsesoraJurídica", "Asesora Jurídica"),
            ("NOMBREVICTIMA", "Luis Aquino"),
            ("asesorla", "la"),
            ("femmas", "Asesora Jurídica Asignada"),
            ("MAIL", "ana@ejemplo.mx"),
            ("TELEFONO", "2221234567"),
            ("licla", "Licda"),
            ("unico", "00000001/2026"),
        ] {
            valores.insert(clave, valor.to_string());
        }
        let bytes = generar_docx_designacion(&valores).expect("debe generar la designación");
        let mut archivo =
            zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("docx válido");
        let mut xml = String::new();
        archivo
            .by_name("word/document.xml")
            .expect("debe incluir document.xml")
            .read_to_string(&mut xml)
            .expect("debe leer document.xml");
        assert!(xml.contains("LIC. SILVIA OLVERA DÍAZ"));
        assert!(!xml.contains("PATRICIA PROAL"));
        assert!(xml.contains("Agente del Ministerio Público"));
        assert!(xml.contains("30 de noviembre de 2026"));
        assert!(xml.contains("00000001/2026"));
        assert!(!xml.contains("${"));
    }
}

#[cfg(test)]
mod pruebas_curp {
    use super::*;

    #[test]
    fn extrae_datos_curp_desde_texto() {
        let texto = "Nombre(s)\nJUAN CARLOS\nPrimer apellido\nPEREZ\nSegundo apellido\nGOMEZ\nFecha de nacimiento\n01/01/1990\nCURP\nPEGJ900101HDFRRN08";
        let datos = extraer_datos_curp_texto(texto).expect("debe extraer datos");
        assert_eq!(datos["nombre"], "JUAN CARLOS");
        assert_eq!(datos["apellido1"], "PEREZ");
        assert_eq!(datos["apellido2"], "GOMEZ");
        assert_eq!(datos["fecha_nacimiento"], "1990-01-01");
        assert_eq!(datos["curp"], "PEGJ900101HDFRRN08");
        assert_eq!(datos["sexo"], "Hombre");
        assert_eq!(datos["pais"], "México");
        assert_eq!(datos["entidad"], "Ciudad de México");
    }

    #[test]
    fn extrae_valores_en_la_misma_linea() {
        let texto = "Nombres: ANA MARIA\nPrimer apellido: LOPEZ\nSegundo apellido: DIAZ\nFecha de nacimiento: 2001-02-03\nCURP: LODA010203MDFPZN09";
        let datos = extraer_datos_curp_texto(texto).expect("debe extraer datos");
        assert_eq!(datos["nombre"], "ANA MARIA");
        assert_eq!(datos["apellido1"], "LOPEZ");
        assert_eq!(datos["apellido2"], "DIAZ");
        assert_eq!(datos["fecha_nacimiento"], "2001-02-03");
        assert_eq!(datos["sexo"], "Mujer");
        assert_eq!(datos["pais"], "México");
        assert_eq!(datos["entidad"], "Ciudad de México");
    }

    #[test]
    fn rechaza_texto_sin_curp() {
        let resultado = extraer_datos_curp_texto("Nombre(s)\nJUAN CARLOS");
        assert!(resultado.is_err());
    }

    #[test]
    fn extrae_datos_curp_desde_qr() {
        let payload = "REDG830428MVZYZD09||REYES|DIAZ|GUADALUPE|MUJER|28/04/1983|VERACRUZ|30|";
        let datos = extraer_datos_curp_qr(payload).expect("debe extraer datos del QR");
        assert_eq!(datos["nombre"], "GUADALUPE");
        assert_eq!(datos["apellido1"], "REYES");
        assert_eq!(datos["apellido2"], "DIAZ");
        assert_eq!(datos["fecha_nacimiento"], "1983-04-28");
        assert_eq!(datos["curp"], "REDG830428MVZYZD09");
        assert_eq!(datos["sexo"], "Mujer");
        assert_eq!(datos["pais"], "México");
        assert_eq!(datos["entidad"], "Veracruz");
        assert_eq!(datos["municipio"], "");
    }

    #[test]
    fn ignora_qr_que_no_es_curp() {
        assert!(extraer_datos_curp_qr(
            "https://consultas.curp.gob.mx/CurpSP/imprimir.do?datadate=1"
        )
        .is_none());
        assert!(extraer_datos_curp_qr("REDG830428MVZYZD09||REYES|DIAZ").is_none());
    }

    #[test]
    fn extrae_datos_curp_desde_pdf_prueba() {
        let Some(ruta) = std::env::var_os("CURP_PDF_PRUEBA") else {
            return;
        };
        let bytes = std::fs::read(ruta).expect("debe leer el PDF de prueba");
        let datos =
            extraer_datos_curp_pdf(&bytes).expect("debe extraer datos del PDF de CURP");
        let curp = datos["curp"].as_str().expect("debe incluir CURP");
        assert_eq!(curp.chars().count(), 18);
        assert!(datos["nombre"].as_str().is_some_and(|valor| !valor.is_empty()));
        assert!(datos["apellido1"].as_str().is_some_and(|valor| !valor.is_empty()));
        assert!(datos["apellido2"].as_str().is_some_and(|valor| !valor.is_empty()));
        assert!(datos["fecha_nacimiento"]
            .as_str()
            .is_some_and(|valor| !valor.is_empty()));
        assert!(datos["sexo"].as_str().is_some_and(|valor| !valor.is_empty()));
        assert!(datos["pais"].as_str().is_some_and(|valor| !valor.is_empty()));
        assert!(datos["entidad"].as_str().is_some_and(|valor| !valor.is_empty()));
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn config_valida() -> ConfigFud {
        ConfigFud {
            host: "localhost".to_string(),
            port: 5432,
            database: "postgres".to_string(),
            usuario: "postgres".to_string(),
            password: "secreto".to_string(),
            ssl_mode: "prefer".to_string(),
            activo: true,
            s3_endpoint: String::new(),
            s3_bucket: String::new(),
            s3_access_key: String::new(),
            s3_secret_key: "secreto-s3".to_string(),
            s3_region: "us-east-1".to_string(),
            s3_path_style: true,
            s3_activo: false,
        }
    }

    fn config_s3_activa() -> ConfigFud {
        let mut config = config_valida();
        config.s3_endpoint = "http://rustfs.institucional.local:9000".to_string();
        config.s3_bucket = "fud-documentos".to_string();
        config.s3_access_key = "rustfs-access".to_string();
        config.s3_secret_key = "rustfs-secreto-muy-privado".to_string();
        config.s3_activo = true;
        config
    }

    fn entrada_config_valida() -> ConfigFudEntrada {
        ConfigFudEntrada {
            host: "localhost".to_string(),
            port: 5432,
            database: "postgres".to_string(),
            usuario: "postgres".to_string(),
            password: None,
            ssl_mode: "prefer".to_string(),
            activo: false,
            s3_endpoint: "http://rustfs.institucional.local:9000".to_string(),
            s3_bucket: "fud-documentos".to_string(),
            s3_access_key: "rustfs-access".to_string(),
            s3_secret_key: Some("rustfs-secreto-muy-privado".to_string()),
            s3_region: "us-east-1".to_string(),
            s3_path_style: true,
            s3_activo: true,
        }
    }

    fn estado_prueba_archivo(nombre: &str) -> (tempfile::TempDir, EstadoApp) {
        let directorio = tempfile::tempdir().unwrap();
        let ruta_db = directorio.path().join(nombre);
        let estado = EstadoApp {
            ruta_db,
            base_url: std::sync::Mutex::new(String::new()),
            sesion: std::sync::Mutex::new(None),
            refresco: tokio::sync::Mutex::new(()),
            fud_db: tokio::sync::RwLock::new(None),
        };
        (directorio, estado)
    }

    #[test]
    fn construye_url_postgres_con_password_y_ssl() {
        let url = construir_url_fud(&config_valida()).unwrap();
        let analizada = url::Url::parse(&url).unwrap();
        assert_eq!(analizada.scheme(), "postgres");
        assert_eq!(analizada.host_str(), Some("localhost"));
        assert_eq!(analizada.port(), Some(5432));
        assert_eq!(analizada.username(), "postgres");
        assert_eq!(analizada.password(), Some("secreto"));
        assert_eq!(analizada.path(), "/postgres");
        assert_eq!(analizada.query(), Some("sslmode=prefer"));

        let mut sin_password = config_valida();
        sin_password.password.clear();
        let url = construir_url_fud(&sin_password).unwrap();
        let analizada = url::Url::parse(&url).unwrap();
        assert!(analizada.password().is_none());
    }

    #[test]
    fn rechaza_datos_invalidos_de_conexion() {
        let mut config = config_valida();
        config.host = "host con espacio".to_string();
        assert!(construir_url_fud(&config).is_err());

        let mut config = config_valida();
        config.host = "host/ruta".to_string();
        assert!(construir_url_fud(&config).is_err());

        let mut config = config_valida();
        config.port = 70_000;
        assert!(construir_url_fud(&config).is_err());

        let mut config = config_valida();
        config.database = "base/otra".to_string();
        assert!(construir_url_fud(&config).is_err());

        let mut config = config_valida();
        config.usuario.clear();
        assert!(construir_url_fud(&config).is_err());
    }

    #[test]
    fn normaliza_configuracion_y_conserva_password() {
        let entrada = ConfigFudEntrada {
            host: "  10.0.0.5  ".to_string(),
            port: 5433,
            database: " fud ".to_string(),
            usuario: " usuario_fud ".to_string(),
            password: None,
            ssl_mode: " REQUIRE ".to_string(),
            activo: true,
            s3_endpoint: String::new(),
            s3_bucket: String::new(),
            s3_access_key: String::new(),
            s3_secret_key: None,
            s3_region: String::new(),
            s3_path_style: true,
            s3_activo: false,
        };
        let config = normalizar_configuracion_fud(entrada, "guardada", "s3-guardado").unwrap();
        assert_eq!(config.host, "10.0.0.5");
        assert_eq!(config.database, "fud");
        assert_eq!(config.usuario, "usuario_fud");
        assert_eq!(config.ssl_mode, "require");
        assert_eq!(config.password, "guardada");
        assert_eq!(config.s3_secret_key, "s3-guardado");
        assert_eq!(config.s3_region, "us-east-1");
        assert!(config.s3_path_style);
        assert!(!config.s3_activo);

        let entrada = ConfigFudEntrada {
            host: "localhost".to_string(),
            port: 5432,
            database: "postgres".to_string(),
            usuario: "postgres".to_string(),
            password: Some("nueva".to_string()),
            ssl_mode: "prefer".to_string(),
            activo: false,
            s3_endpoint: String::new(),
            s3_bucket: String::new(),
            s3_access_key: String::new(),
            s3_secret_key: Some(String::new()),
            s3_region: "us-west-2".to_string(),
            s3_path_style: false,
            s3_activo: false,
        };
        let config = normalizar_configuracion_fud(entrada, "guardada", "s3-guardado").unwrap();
        assert_eq!(config.password, "nueva");
        assert!(!config.activo);
        assert_eq!(config.s3_secret_key, "s3-guardado");
        assert_eq!(config.s3_region, "us-west-2");
        assert!(!config.s3_path_style);
    }

    #[test]
    fn rechaza_ssl_no_permitido() {
        let entrada = ConfigFudEntrada {
            host: "localhost".to_string(),
            port: 5432,
            database: "postgres".to_string(),
            usuario: "postgres".to_string(),
            password: None,
            ssl_mode: "inseguro".to_string(),
            activo: true,
            s3_endpoint: String::new(),
            s3_bucket: String::new(),
            s3_access_key: String::new(),
            s3_secret_key: None,
            s3_region: "us-east-1".to_string(),
            s3_path_style: true,
            s3_activo: false,
        };
        assert!(normalizar_configuracion_fud(entrada, "", "").is_err());
    }

    #[test]
    fn json_de_configuracion_no_expone_password() {
        let valor = configuracion_fud_json(&config_s3_activa(), true, "configuracion");
        assert_eq!(valor["password_configurado"], true);
        assert_eq!(valor["conectado"], true);
        assert_eq!(valor["origen"], "configuracion");
        assert!(valor.get("password").is_none());
        assert!(valor.get("s3_secret_key").is_none());
        assert_eq!(valor["s3_endpoint"], "http://rustfs.institucional.local:9000");
        assert_eq!(valor["s3_bucket"], "fud-documentos");
        assert_eq!(valor["s3_access_key"], "rustfs-access");
        assert_eq!(valor["s3_region"], "us-east-1");
        assert_eq!(valor["s3_path_style"], true);
        assert_eq!(valor["s3_activo"], true);
        assert_eq!(valor["s3_secret_configurado"], true);
        assert!(!valor.to_string().contains("rustfs-secreto-muy-privado"));
        assert_eq!(valor.as_object().unwrap().len(), 16);
    }

    #[test]
    fn configuracion_sin_campos_s3_mantiene_compatibilidad_y_no_expone_secreto() {
        let entrada: ConfigFudEntrada = serde_json::from_value(json!({
            "host": "localhost",
            "port": 5432,
            "database": "postgres",
            "usuario": "postgres",
            "ssl_mode": "prefer",
            "activo": false
        }))
        .unwrap();
        assert_eq!(entrada.s3_endpoint, "");
        assert_eq!(entrada.s3_bucket, "");
        assert_eq!(entrada.s3_access_key, "");
        assert_eq!(entrada.s3_region, "us-east-1");
        assert!(entrada.s3_path_style);
        assert!(!entrada.s3_activo);
        assert!(entrada.s3_secret_key.is_none());

        let config = normalizar_configuracion_fud(entrada, "pw-previo", "secreto-s3-previo")
            .unwrap();
        assert_eq!(config.password, "pw-previo");
        assert_eq!(config.s3_secret_key, "secreto-s3-previo");
        assert!(!config.s3_activo);

        // También acepta JSON parcial sin campos PostgreSQL (usado por el probador S3).
        let solo_s3: ConfigFudEntrada = serde_json::from_value(json!({
            "s3_endpoint": "http://rustfs.local:9000",
            "s3_bucket": "fud",
            "s3_access_key": "acceso",
            "s3_secret_key": "secreto",
            "s3_path_style": false,
            "s3_activo": false
        }))
        .unwrap();
        assert_eq!(solo_s3.host, "");
        assert_eq!(solo_s3.s3_region, "us-east-1");
        assert!(!solo_s3.s3_path_style);
        assert_eq!(solo_s3.s3_secret_key.as_deref(), Some("secreto"));
    }

    #[test]
    fn valida_s3_activo_conserva_secreto_y_permite_inactivo_vacio() {
        let valida = normalizar_configuracion_fud(entrada_config_valida(), "", "previo").unwrap();
        assert_eq!(valida.s3_endpoint, "http://rustfs.institucional.local:9000");
        assert_eq!(valida.s3_bucket, "fud-documentos");
        assert_eq!(valida.s3_access_key, "rustfs-access");
        assert_eq!(valida.s3_region, "us-east-1");
        assert!(valida.s3_path_style);
        assert!(valida.s3_activo);

        // Secreto ausente, nulo o vacío conserva el guardado; uno nuevo lo reemplaza.
        let mut entrada = entrada_config_valida();
        entrada.s3_secret_key = None;
        let conservado = normalizar_configuracion_fud(entrada, "", "previo").unwrap();
        assert_eq!(conservado.s3_secret_key, "previo");
        let mut entrada = entrada_config_valida();
        entrada.s3_secret_key = Some("   ".to_string());
        let conservado = normalizar_configuracion_fud(entrada, "", "previo").unwrap();
        assert_eq!(conservado.s3_secret_key, "previo");
        let mut entrada = entrada_config_valida();
        entrada.s3_secret_key = Some("nuevo-secreto".to_string());
        let reemplazado = normalizar_configuracion_fud(entrada, "", "previo").unwrap();
        assert_eq!(reemplazado.s3_secret_key, "nuevo-secreto");

        // Región vacía usa us-east-1; región inválida se rechaza.
        let mut entrada = entrada_config_valida();
        entrada.s3_region = "  ".to_string();
        let config = normalizar_configuracion_fud(entrada, "", "").unwrap();
        assert_eq!(config.s3_region, "us-east-1");
        let mut entrada = entrada_config_valida();
        entrada.s3_region = "us este".to_string();
        assert!(normalizar_configuracion_fud(entrada, "", "").is_err());

        // Endpoint inválido / esquema no permitido / credenciales embebidas.
        for endpoint in ["", "ftp://rustfs.local", "http://", "http://user:pw@rustfs.local"] {
            let mut entrada = entrada_config_valida();
            entrada.s3_endpoint = endpoint.to_string();
            assert!(
                normalizar_configuracion_fud(entrada, "", "").is_err(),
                "endpoint inválido aceptado: {endpoint}"
            );
        }
        let mut entrada = entrada_config_valida();
        entrada.s3_bucket = "bucket/con/barra".to_string();
        assert!(normalizar_configuracion_fud(entrada, "", "").is_err());
        let mut entrada = entrada_config_valida();
        entrada.s3_bucket = " ".to_string();
        assert!(normalizar_configuracion_fud(entrada, "", "").is_err());
        let mut entrada = entrada_config_valida();
        entrada.s3_access_key = "".to_string();
        assert!(normalizar_configuracion_fud(entrada, "", "").is_err());
        let mut entrada = entrada_config_valida();
        entrada.s3_secret_key = None;
        let error = normalizar_configuracion_fud(entrada, "", "").unwrap_err();
        assert!(error.mensaje.contains("clave secreta"));
        assert!(!error.mensaje.contains("rustfs-secreto"));

        // Inactivo permite cadenas vacías y no exige S3.
        let mut inactiva = entrada_config_valida();
        inactiva.s3_activo = false;
        inactiva.s3_endpoint.clear();
        inactiva.s3_bucket.clear();
        inactiva.s3_access_key.clear();
        inactiva.s3_secret_key = None;
        let config = normalizar_configuracion_fud(inactiva, "pw", "").unwrap();
        assert!(!config.s3_activo);
        assert_eq!(config.s3_endpoint, "");
        assert_eq!(config.s3_secret_key, "");

        // Un endpoint con contenido inválido se rechaza aunque S3 esté inactivo.
        let mut inactiva = entrada_config_valida();
        inactiva.s3_activo = false;
        inactiva.s3_endpoint = "ftp://rustfs.local".to_string();
        assert!(normalizar_configuracion_fud(inactiva, "pw", "").is_err());
    }

    #[test]
    fn probar_s3_usa_datos_recibidos_aunque_no_este_activo_y_conserva_pg() {
        let actual = config_s3_activa();
        let mut entrada = entrada_config_valida();
        entrada.host = "host-ignorado".to_string();
        entrada.port = 0;
        entrada.database.clear();
        entrada.usuario.clear();
        entrada.ssl_mode.clear();
        entrada.s3_activo = false;
        entrada.s3_secret_key = None;
        entrada.s3_bucket = "bucket-prueba".to_string();
        let config = normalizar_configuracion_s3(entrada, &actual).unwrap();
        assert_eq!(config.s3_bucket, "bucket-prueba");
        assert_eq!(config.s3_secret_key, "rustfs-secreto-muy-privado");
        assert_eq!(config.s3_endpoint, "http://rustfs.institucional.local:9000");
        assert_eq!(config.host, actual.host);
        assert_eq!(config.database, actual.database);
        assert_eq!(config.password, actual.password);
        assert!(!config.s3_activo);

        let mut entrada = entrada_config_valida();
        entrada.s3_secret_key = Some("otro-secreto".to_string());
        let config = normalizar_configuracion_s3(entrada, &actual).unwrap();
        assert_eq!(config.s3_secret_key, "otro-secreto");

        let mut entrada = entrada_config_valida();
        entrada.s3_endpoint.clear();
        assert!(normalizar_configuracion_s3(entrada, &actual).is_err());
    }

    #[test]
    fn persiste_configuracion_s3_en_sqlcipher_y_no_devuelve_secreto() {
        let (_directorio, estado) = estado_prueba_archivo("fud-s3-persistencia.sqlite");
        let config = config_s3_activa();
        guardar_configuracion_local(&estado, &config).unwrap();
        let leida = leer_configuracion_fud(&estado).unwrap();
        assert_eq!(leida, config);
        assert_eq!(leida.s3_secret_key, "rustfs-secreto-muy-privado");
        let valor = configuracion_fud_json(&leida, false, "ninguno");
        assert!(valor.get("s3_secret_key").is_none());
        assert_eq!(valor["s3_secret_configurado"], true);
        assert!(!valor.to_string().contains("rustfs-secreto-muy-privado"));

        // Guardar S3 inactivo con cadenas vacías y secreto conservado.
        let mut sin_s3 = leida.clone();
        sin_s3.s3_activo = false;
        sin_s3.s3_endpoint.clear();
        sin_s3.s3_bucket.clear();
        sin_s3.s3_access_key.clear();
        sin_s3.s3_path_style = false;
        guardar_configuracion_local(&estado, &sin_s3).unwrap();
        let leida = leer_configuracion_fud(&estado).unwrap();
        assert!(!leida.s3_activo);
        assert_eq!(leida.s3_endpoint, "");
        assert_eq!(leida.s3_secret_key, "rustfs-secreto-muy-privado");
        assert!(!leida.s3_path_style);
        assert_eq!(leida.password, "secreto");
    }

    #[test]
    fn genera_urls_s3_path_style_y_virtual_hosted() {
        let config = config_s3_activa();
        let objeto = s3_url_objeto(&config, "uploads/7/Acta Final.pdf").unwrap();
        assert_eq!(
            objeto.url,
            "http://rustfs.institucional.local:9000/fud-documentos/uploads/7/Acta%20Final.pdf"
        );
        assert_eq!(objeto.host, "rustfs.institucional.local:9000");
        assert_eq!(
            objeto.ruta_canonica,
            "/fud-documentos/uploads/7/Acta%20Final.pdf"
        );
        assert_eq!(objeto.consulta_canonica, "");

        let bucket = s3_url_bucket(&config, &[("max-keys", "1"), ("list-type", "2")]).unwrap();
        assert_eq!(
            bucket.url,
            "http://rustfs.institucional.local:9000/fud-documentos?list-type=2&max-keys=1"
        );
        assert_eq!(bucket.ruta_canonica, "/fud-documentos");

        let mut con_ruta_base = config.clone();
        con_ruta_base.s3_endpoint = "https://rustfs.institucional.local/base/".to_string();
        let objeto = s3_url_objeto(&con_ruta_base, "/uploads/a.pdf").unwrap();
        assert_eq!(
            objeto.url,
            "https://rustfs.institucional.local/base/fud-documentos/uploads/a.pdf"
        );
        assert_eq!(
            objeto.ruta_canonica,
            "/base/fud-documentos/uploads/a.pdf"
        );

        let mut virtual_host = config.clone();
        virtual_host.s3_path_style = false;
        let objeto = s3_url_objeto(&virtual_host, "uploads/a.pdf").unwrap();
        assert_eq!(
            objeto.host,
            "fud-documentos.rustfs.institucional.local:9000"
        );
        assert_eq!(
            objeto.url,
            "http://fud-documentos.rustfs.institucional.local:9000/uploads/a.pdf"
        );
        assert_eq!(objeto.ruta_canonica, "/uploads/a.pdf");
        let bucket = s3_url_bucket(&virtual_host, &[]).unwrap();
        assert_eq!(
            bucket.url,
            "http://fud-documentos.rustfs.institucional.local:9000/"
        );

        let encabezados = s3_firmar_solicitud(
            &config,
            "PUT",
            &objeto,
            b"hola",
            Some("application/pdf"),
            "20260524T120000Z",
        );
        let mapa: HashMap<String, String> = encabezados.into_iter().collect();
        assert_eq!(mapa["host"], "fud-documentos.rustfs.institucional.local:9000");
        assert_eq!(mapa["x-amz-date"], "20260524T120000Z");
        assert_eq!(mapa["x-amz-content-sha256"], s3_hash_hex(b"hola"));
        assert_eq!(mapa["content-type"], "application/pdf");
        let auth = &mapa["authorization"];
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=rustfs-access/20260524/us-east-1/s3/aws4_request, SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        assert!(!auth.contains("rustfs-secreto-muy-privado"));
    }

    #[test]
    fn firma_sigv4_coincide_con_vector_aws() {
        let vacio = s3_hash_hex(b"");
        assert_eq!(
            vacio,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let encabezados = vec![
            (
                "host".to_string(),
                "examplebucket.s3.amazonaws.com".to_string(),
            ),
            ("range".to_string(), "bytes=0-9".to_string()),
            ("x-amz-content-sha256".to_string(), vacio.clone()),
            ("x-amz-date".to_string(), "20130524T000000Z".to_string()),
        ];
        let (canonico, firmados) =
            s3_canonical_request("GET", "/test.txt", "", &encabezados, &vacio);
        assert_eq!(firmados, "host;range;x-amz-content-sha256;x-amz-date");
        let esperado_canonico = format!(
            "GET\n/test.txt\n\nhost:examplebucket.s3.amazonaws.com\nrange:bytes=0-9\nx-amz-content-sha256:{vacio}\nx-amz-date:20130524T000000Z\n\nhost;range;x-amz-content-sha256;x-amz-date\n{vacio}"
        );
        assert_eq!(canonico, esperado_canonico);
        let (sts, scope) = s3_string_to_sign("20130524T000000Z", "us-east-1", &canonico);
        assert_eq!(scope, "20130524/us-east-1/s3/aws4_request");
        assert!(sts.ends_with(
            "7344ae5b7ee6c3e7e6b0fe0640412a37625d1fbfff95c48bbb2dc43964946972"
        ));
        let auth = s3_authorization(
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
            "20130524T000000Z",
            &firmados,
            &canonico,
        );
        assert!(auth.ends_with(
            "Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        ));
        assert!(!auth.contains("wJalrXUtnFEMI"));
    }

    #[test]
    fn claves_s3_candidatas_replica_variantes_de_filament() {
        let mut con_bucket_uploads = config_s3_activa();
        con_bucket_uploads.s3_bucket = "uploads".to_string();

        assert_eq!(
            claves_s3_candidatas(&con_bucket_uploads, "uploads/31318_1793381502-1.pdf"),
            vec![
                "uploads/31318_1793381502-1.pdf".to_string(),
                "31318_1793381502-1.pdf".to_string(),
            ]
        );
        assert_eq!(
            claves_s3_candidatas(&con_bucket_uploads, "  /uploads/31318_1793381502-1.pdf "),
            vec![
                "uploads/31318_1793381502-1.pdf".to_string(),
                "31318_1793381502-1.pdf".to_string(),
            ]
        );
        assert_eq!(
            claves_s3_candidatas(&con_bucket_uploads, "31318_1793381502-1.pdf"),
            vec![
                "31318_1793381502-1.pdf".to_string(),
                "uploads/31318_1793381502-1.pdf".to_string(),
            ]
        );
        // Deduplicación preservando el orden: no se repite la misma clave.
        assert_eq!(
            claves_s3_candidatas(&con_bucket_uploads, "uploads/a.pdf"),
            vec!["uploads/a.pdf".to_string(), "a.pdf".to_string()]
        );
        assert_eq!(
            claves_s3_candidatas(&con_bucket_uploads, "a.pdf"),
            vec!["a.pdf".to_string(), "uploads/a.pdf".to_string()]
        );

        let con_bucket_distinto = config_s3_activa();
        assert_eq!(
            claves_s3_candidatas(&con_bucket_distinto, "uploads/a.pdf"),
            vec!["uploads/a.pdf".to_string(), "a.pdf".to_string()]
        );
        assert_eq!(
            claves_s3_candidatas(&con_bucket_distinto, "fud-documentos/uploads/a.pdf"),
            vec![
                "fud-documentos/uploads/a.pdf".to_string(),
                "uploads/a.pdf".to_string(),
                "a.pdf".to_string(),
            ]
        );

        let mut sin_bucket = config_s3_activa();
        sin_bucket.s3_bucket.clear();
        assert_eq!(
            claves_s3_candidatas(&sin_bucket, "uploads/a.pdf"),
            vec!["uploads/a.pdf".to_string(), "a.pdf".to_string()]
        );

        for invalida in [
            "",
            "   ",
            "/",
            "local://fud-doc/x/a.pdf",
            "LOCAL://fud-doc/x/a.pdf",
            "uploads/../secreto.pdf",
            "../secreto.pdf",
            "uploads\\a.pdf",
        ] {
            assert!(
                claves_s3_candidatas(&con_bucket_uploads, invalida).is_empty(),
                "esperaba candidatos vacíos para {invalida:?}"
            );
        }
    }

    #[test]
    fn candidatos_refrescados_recalculan_solo_si_cambia_la_ruta() {
        let config = config_s3_activa();
        let actuales = claves_s3_candidatas(&config, "uploads/viejo/a.pdf");
        let refrescado = json!({"file_path": "uploads/7/real.pdf"});
        let mapa = refrescado.as_object().unwrap();
        let nuevos = candidatos_refrescados_tras_404(&config, &actuales, mapa).unwrap();
        assert_eq!(
            nuevos,
            vec!["uploads/7/real.pdf".to_string(), "7/real.pdf".to_string()]
        );
        assert!(candidatos_refrescados_tras_404(&config, &nuevos, mapa).is_none());
        let local = json!({"file_path": "local://fud-doc/x/real.pdf"});
        assert!(
            candidatos_refrescados_tras_404(&config, &actuales, local.as_object().unwrap())
                .is_none()
        );
    }

    #[test]
    fn mensaje_de_candidatos_agotados_incluye_bucket_claves_y_no_expone_secretos() {
        let config = config_s3_activa();
        assert!(error_s3_es_bucket_inexistente(
            "<Error><Code>NoSuchBucket</Code><Message>El bucket no existe</Message></Error>",
            &config
        ));
        assert!(!error_s3_es_bucket_inexistente(
            "<Error><Code>NoSuchKey</Code><Message>The specified key does not exist.</Message></Error>",
            &config
        ));
        assert!(!error_s3_es_bucket_inexistente("", &config));

        let agotados = mensaje_descarga_s3_candidatos_agotados(
            &config,
            &[
                "uploads/7/Acta.pdf".to_string(),
                "7/Acta.pdf".to_string(),
            ],
            Some(
                "Código S3: NoSuchKey: fallo rustfs-secreto-muy-privado y rustfs-access",
            ),
        );
        assert!(agotados.contains("bucket «fud-documentos»"));
        assert!(agotados.contains("«uploads/7/Acta.pdf»"));
        assert!(agotados.contains("«7/Acta.pdf»"));
        assert!(agotados.contains("NoSuchKey"));
        assert!(!agotados.contains("rustfs-secreto-muy-privado"));
        assert!(!agotados.contains("rustfs-access"));
        assert!(agotados.contains("***"));
    }

    #[test]
    fn elige_metadatos_con_prioridad_de_postgres_y_respaldo_en_cache() {
        let cache = json!({
            "id": 42,
            "fud_id": 7,
            "name": "Acta.pdf",
            "file_path": "uploads/obsoleto/Acta.pdf"
        });
        let pg = json!({
            "id": 42,
            "fud_id": 7,
            "file_path": "uploads/7/Acta.pdf"
        });
        let elegido = elegir_metadatos_documento(Some(cache.clone()), Some(pg)).unwrap();
        assert_eq!(elegido["file_path"], "uploads/7/Acta.pdf");
        assert_eq!(elegido["name"], "Acta.pdf");

        let solo_cache = elegir_metadatos_documento(Some(cache.clone()), None).unwrap();
        assert_eq!(solo_cache["file_path"], "uploads/obsoleto/Acta.pdf");

        let solo_pg = elegir_metadatos_documento(
            None,
            Some(json!({"id": 9, "file_path": "uploads/9/b.pdf"})),
        )
        .unwrap();
        assert_eq!(solo_pg["file_path"], "uploads/9/b.pdf");

        assert!(elegir_metadatos_documento(None, None).is_none());
        assert!(elegir_metadatos_documento(Some(Value::Null), Some(Value::Null)).is_none());
        assert!(elegir_metadatos_documento(Some(Value::String("x".into())), None).is_none());
    }

    #[test]
    fn decide_reintento_tras_404_solo_sin_metadata_de_postgres() {
        assert!(debe_refrescar_documento_tras_404(true, false));
        assert!(!debe_refrescar_documento_tras_404(true, true));
        assert!(!debe_refrescar_documento_tras_404(false, false));
        assert!(!debe_refrescar_documento_tras_404(false, true));

        let refrescado = json!({"file_path": "/uploads/7/real.pdf"});
        let mapa = refrescado.as_object().unwrap();
        assert_eq!(
            clave_refrescada_tras_404("uploads/obsoleto/viejo.pdf", mapa).as_deref(),
            Some("uploads/7/real.pdf")
        );
        assert!(clave_refrescada_tras_404("uploads/7/real.pdf", mapa).is_none());
        let local = json!({"file_path": "local://fud-doc/x/real.pdf"});
        assert!(
            clave_refrescada_tras_404("uploads/7/real.pdf", local.as_object().unwrap()).is_none()
        );
        let sin_ruta = json!({"name": "x"});
        assert!(
            clave_refrescada_tras_404("uploads/7/real.pdf", sin_ruta.as_object().unwrap())
                .is_none()
        );
    }

    #[test]
    fn extrae_codigo_y_mensaje_xml_tolerante_a_namespaces() {
        let cuerpo = "<Error><Code>NoSuchBucket</Code><Message>El bucket no existe</Message></Error>";
        assert_eq!(
            extraer_etiqueta_xml(cuerpo, "Code").as_deref(),
            Some("NoSuchBucket")
        );
        assert_eq!(
            extraer_etiqueta_xml(cuerpo, "Message").as_deref(),
            Some("El bucket no existe")
        );

        let con_ns = "<?xml version=\"1.0\"?><s3:Error xmlns:s3=\"http://s3.amazonaws.com/doc/2006-03-01/\">\n  <s3:Code>  NoSuchKey  </s3:Code>\n  <s3:Message>La clave &amp; ruta no existe</s3:Message>\n</s3:Error>";
        assert_eq!(
            extraer_etiqueta_xml(con_ns, "Code").as_deref(),
            Some("NoSuchKey")
        );
        assert_eq!(
            extraer_etiqueta_xml(con_ns, "Message").as_deref(),
            Some("La clave & ruta no existe")
        );

        assert_eq!(extraer_etiqueta_xml("", "Code"), None);
        assert_eq!(extraer_etiqueta_xml("<html>Not Found</html>", "Code"), None);
        assert_eq!(
            extraer_etiqueta_xml("<Error><Code>X</Code></Error>", "Message"),
            None
        );
    }

    #[test]
    fn mensaje_404_distingue_bucket_inexistente_y_clave_ausente() {
        let config = config_s3_activa();
        let sin_bucket = mensaje_descarga_s3_404(
            &config,
            "uploads/7/Acta.pdf",
            "<Error><Code>NoSuchBucket</Code><Message>The specified bucket does not exist</Message></Error>",
        );
        assert_eq!(
            sin_bucket,
            "El bucket «fud-documentos» no existe o no está accesible en RustFS (S3). Verifique el nombre del bucket."
        );

        let sin_clave = mensaje_descarga_s3_404(
            &config,
            "uploads/7/Acta.pdf",
            "<Error><Code>NoSuchKey</Code><Message>The specified key does not exist.</Message></Error>",
        );
        assert!(sin_clave.contains("bucket «fud-documentos»"));
        assert!(sin_clave.contains("clave «uploads/7/Acta.pdf»"));
        assert!(sin_clave.contains("The specified key does not exist."));
        assert!(!sin_clave.contains("NoSuchBucket"));

        let vacio = mensaje_descarga_s3_404(&config, "uploads/7/Acta.pdf", "");
        assert!(vacio.contains("bucket «fud-documentos»"));
        assert!(vacio.contains("clave «uploads/7/Acta.pdf»"));

        let sin_codigo =
            mensaje_descarga_s3_404(&config, "uploads/7/x.pdf", "<html>404 Not Found</html>");
        assert!(sin_codigo.contains("bucket «fud-documentos»"));
        assert!(sin_codigo.contains("clave «uploads/7/x.pdf»"));

        let con_credenciales = mensaje_descarga_s3_404(
            &config,
            "uploads/7/x.pdf",
            "<Error><Code>NoSuchKey</Code><Message>fallo rustfs-secreto-muy-privado y rustfs-access</Message></Error>",
        );
        assert!(!con_credenciales.contains("rustfs-secreto-muy-privado"));
        assert!(!con_credenciales.contains("rustfs-access"));
        assert!(con_credenciales.contains("***"));

        let largo = format!(
            "<Error><Code>NoSuchKey</Code><Message>{}</Message></Error>",
            "x".repeat(400)
        );
        let truncado = mensaje_descarga_s3_404(&config, "uploads/7/x.pdf", &largo);
        assert!(truncado.chars().count() < 400);
        assert!(truncado.contains('…'));

        let detalle = detalle_error_s3(
            "<Error><Code>AccessDenied</Code><Message>Acceso denegado</Message></Error>",
            &config,
        )
        .unwrap();
        assert_eq!(detalle, "Código S3: AccessDenied: Acceso denegado");
        assert!(detalle_error_s3("", &config).is_none());
    }

    #[test]
    fn infiere_mime_y_enriquece_documentos_s3_heredados() {
        assert_eq!(inferir_mime_archivo_por_nombre("a.PDF"), Some("application/pdf"));
        assert_eq!(inferir_mime_archivo_por_nombre("a.jpg"), Some("image/jpeg"));
        assert_eq!(inferir_mime_archivo_por_nombre("a.jpeg"), Some("image/jpeg"));
        assert_eq!(inferir_mime_archivo_por_nombre("a.png"), Some("image/png"));
        assert_eq!(inferir_mime_archivo_por_nombre("a.webp"), Some("image/webp"));
        assert_eq!(inferir_mime_archivo_por_nombre("a.gif"), Some("image/gif"));
        assert_eq!(inferir_mime_archivo_por_nombre("a.exe"), None);

        let conexion = conexion_prueba();
        conexion
            .execute("UPDATE configuracion_fud SET s3_activo = 1 WHERE id = 1", [])
            .unwrap();
        let archivo = ArchivoDocumento {
            nombre: "real.pdf".to_string(),
            mime: "application/pdf".to_string(),
            contenido: b"%PDF".to_vec(),
        };
        guardar_archivo_local(&conexion, 10, 5, &archivo).unwrap();
        let mut con_blob = json!({
            "id": 10,
            "name": "otro.pdf",
            "file_path": "uploads/legacy/otro.pdf"
        });
        enriquecer_documento_archivo(Some(&conexion), &mut con_blob, 10, 5);
        assert_eq!(con_blob["archivo_nombre"], "real.pdf");
        assert_eq!(con_blob["archivo_tamano"], 4);
        assert_eq!(con_blob["previsualizable"], true);

        let mut heredado = json!({
            "id": 11,
            "name": "Escrito.pdf",
            "file_path": "uploads/legacy/Escrito.pdf"
        });
        enriquecer_documento_archivo(Some(&conexion), &mut heredado, 11, 5);
        assert_eq!(heredado["tiene_archivo"], true);
        assert_eq!(heredado["previsualizable"], true);
        assert_eq!(heredado["archivo_mime"], "application/pdf");
        assert_eq!(heredado["archivo_nombre"], "Escrito.pdf");
        assert!(heredado["archivo_tamano"].is_null());

        let mut sin_name = json!({
            "id": 12,
            "file_path": "uploads/legacy/foto.JPG"
        });
        enriquecer_documento_archivo(Some(&conexion), &mut sin_name, 12, 5);
        assert_eq!(sin_name["tiene_archivo"], true);
        assert_eq!(sin_name["archivo_nombre"], "foto.JPG");
        assert_eq!(sin_name["archivo_mime"], "image/jpeg");
        assert_eq!(sin_name["previsualizable"], true);

        let mut sin_archivo = json!({
            "id": 13,
            "name": "solo.pdf",
            "file_path": "local://fud-doc/x/solo.pdf"
        });
        enriquecer_documento_archivo(Some(&conexion), &mut sin_archivo, 13, 5);
        assert_eq!(sin_archivo["tiene_archivo"], false);
        assert_eq!(sin_archivo["previsualizable"], false);

        // Con S3 inactivo un file_path heredado no se considera archivo disponible.
        conexion
            .execute("UPDATE configuracion_fud SET s3_activo = 0 WHERE id = 1", [])
            .unwrap();
        let mut inactivo = json!({
            "id": 14,
            "name": "Escrito.pdf",
            "file_path": "uploads/legacy/Escrito.pdf"
        });
        enriquecer_documento_archivo(Some(&conexion), &mut inactivo, 14, 5);
        assert_eq!(inactivo["tiene_archivo"], false);
        assert_eq!(inactivo["previsualizable"], false);
    }

    #[test]
    fn genera_file_path_s3_solo_cuando_s3_esta_activo() {
        let archivo = ArchivoDocumento {
            nombre: "demanda.pdf".to_string(),
            mime: "application/pdf".to_string(),
            contenido: b"%PDF-1.4".to_vec(),
        };
        let mut datos = json!({
            "name": "malicioso.txt",
            "file_path": "/ruta/falsa.pdf",
            "comentario": "Adjunto"
        })
        .as_object()
        .unwrap()
        .clone();
        aplicar_metadatos_documento(&mut datos, Some(&archivo), 42, true).unwrap();
        let file_path = datos["file_path"].as_str().unwrap();
        assert!(file_path.starts_with("uploads/42/"));
        assert!(file_path.ends_with("-demanda.pdf"));
        assert_eq!(datos["name"], "demanda.pdf");
        assert_eq!(datos["comentario"], "Adjunto");
        assert!(!file_path.contains("falsa"));

        let mut datos_local = json!({
            "name": "malicioso.txt",
            "file_path": "/ruta/falsa.pdf"
        })
        .as_object()
        .unwrap()
        .clone();
        aplicar_metadatos_documento(&mut datos_local, Some(&archivo), 42, false).unwrap();
        let file_path_local = datos_local["file_path"].as_str().unwrap();
        assert!(file_path_local.starts_with("local://fud-doc/"));
        assert!(file_path_local.ends_with("/demanda.pdf"));

        let mut metadatos = json!({ "file_path": "uploads/legacy/doc.pdf" })
            .as_object()
            .unwrap()
            .clone();
        aplicar_metadatos_documento(&mut metadatos, None, 42, true).unwrap();
        assert_eq!(metadatos["file_path"], "uploads/legacy/doc.pdf");
        assert_eq!(metadatos["name"], "doc.pdf");

        let mut sin_ruta = Map::new();
        let error = aplicar_metadatos_documento(&mut sin_ruta, None, 42, true).unwrap_err();
        assert_eq!(error.mensaje, "El campo file_path es obligatorio");
    }

    #[test]
    fn sincronizacion_inyecta_archivo_local_en_post_de_documento_con_s3() {
        let (_directorio, estado) = estado_prueba_archivo("fud-sync-s3.sqlite");
        let sesion = sesion_prueba();
        let conexion = abrir_local(&estado).unwrap();
        let fud = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre_victima": "Ana" })),
        )
        .unwrap();
        let fud_id = fud["id"].as_i64().unwrap();
        let contenido = b"%PDF-1.4 inyeccion s3".to_vec();
        let documento = crear_documento_offline(
            &conexion,
            &sesion,
            fud_id,
            Some(json!({
                "archivo_base64": STANDARD.encode(&contenido),
                "archivo_mime": "application/pdf",
                "archivo_nombre": "inyectar.pdf"
            })),
        )
        .unwrap();
        let doc_id = documento["id"].as_i64().unwrap();
        let (metodo, ruta, cuerpo, temp_id): (String, String, Option<String>, i64) = conexion
            .query_row(
                "SELECT metodo, ruta, cuerpo, temp_id FROM fud_outbox
                 WHERE entidad = 'documento' AND metodo = 'POST'",
                [],
                |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?, fila.get(3)?)),
            )
            .unwrap();
        let fila_outbox = FilaOutbox {
            id: 1,
            metodo,
            ruta,
            cuerpo,
            entidad: "documento".to_string(),
            temp_id: Some(temp_id),
        };
        assert_eq!(fila_outbox.temp_id, Some(doc_id));
        assert!(documento["file_path"]
            .as_str()
            .unwrap()
            .starts_with("local://fud-doc/"));
        let b64 = STANDARD.encode(&contenido);
        assert!(!fila_outbox.cuerpo.as_deref().unwrap().contains(&b64));

        // Con S3 inactivo se conserva el comportamiento actual (sin inyectar).
        let sin_s3 = preparar_cuerpo_documento_sync(&estado, &fila_outbox)
            .unwrap()
            .unwrap();
        assert!(sin_s3.get("archivo_base64").is_none());
        assert!(sin_s3.get("archivo_mime").is_none());

        conexion
            .execute("UPDATE configuracion_fud SET s3_activo = 1 WHERE id = 1", [])
            .unwrap();
        let con_s3 = preparar_cuerpo_documento_sync(&estado, &fila_outbox)
            .unwrap()
            .unwrap();
        assert_eq!(con_s3["archivo_base64"], b64);
        assert_eq!(con_s3["archivo_mime"], "application/pdf");
        assert_eq!(con_s3["archivo_nombre"], "inyectar.pdf");
        assert_eq!(con_s3["name"], "inyectar.pdf");
        assert_eq!(con_s3["comentario"], Value::Null);

        // El outbox persistido no se modifica con el binario.
        let cuerpo_guardado: String = conexion
            .query_row(
                "SELECT cuerpo FROM fud_outbox WHERE entidad = 'documento' AND metodo = 'POST'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert!(!cuerpo_guardado.contains(&b64));

        // Si falta el BLOB local con file_path local:// se reporta conflicto.
        conexion
            .execute(
                "DELETE FROM fud_documento_archivo WHERE documento_id = ?1",
                [doc_id],
            )
            .unwrap();
        let error = preparar_cuerpo_documento_sync(&estado, &fila_outbox).unwrap_err();
        assert!(error.mensaje.contains("No se encontró el archivo local"));
    }

    #[test]
    fn interpreta_rutas_y_parametros_de_consulta() {
        let ruta = interpretar_ruta(
            "/api/v1/fuds?buscar=Ana%20P%C3%A9rez&pagina=2&tamano=50&status=true&year=2026&fud_id=7",
        )
        .unwrap();
        match ruta {
            RutaFud::Fuds(filtro) => {
                assert_eq!(filtro.buscar.as_deref(), Some("Ana Pérez"));
                assert_eq!(filtro.pagina, Some(2));
                assert_eq!(filtro.tamano, Some(50));
                assert_eq!(filtro.status, Some(true));
                assert_eq!(filtro.year, Some(2026));
                assert_eq!(filtro.fud_id, Some(7));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }

        assert!(matches!(
            interpretar_ruta("/api/v1/fuds/15").unwrap(),
            RutaFud::Fud(15)
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fuds/15/documentos").unwrap(),
            RutaFud::FudDocumentos(15)
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fuds/15/documentos/8").unwrap(),
            RutaFud::FudDocumento(15, 8)
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fuds/15/documentos/8/archivo").unwrap(),
            RutaFud::FudDocumentoArchivo(15, 8)
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/asesores?status=false").unwrap(),
            RutaFud::Asesores(FiltroLista { status: Some(false), .. })
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/asesores/4").unwrap(),
            RutaFud::Asesor(4)
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/designaciones?fud_id=9").unwrap(),
            RutaFud::Designaciones(FiltroLista { fud_id: Some(9), .. })
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/designaciones/3").unwrap(),
            RutaFud::Designacion(3)
        ));
        let ruta = interpretar_ruta(
            "/api/v1/designaciones/exportar?buscar=Ana&status=true&fud_id=9&enviado=false",
        )
        .unwrap();
        match ruta {
            RutaFud::DesignacionesExportar(filtro) => {
                assert_eq!(filtro.buscar.as_deref(), Some("Ana"));
                assert_eq!(filtro.status, Some(true));
                assert_eq!(filtro.fud_id, Some(9));
                assert_eq!(filtro.enviado, Some(false));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }
        let ruta = interpretar_ruta(
            "/api/v1/registros?buscar=Ana&con_registro=true&year=2026&tipodevictima=2&sexo=mujer&pagina=3&tamano=10",
        )
        .unwrap();
        match ruta {
            RutaFud::Registros(filtro) => {
                assert_eq!(filtro.buscar.as_deref(), Some("Ana"));
                assert_eq!(filtro.con_registro, Some(true));
                assert_eq!(filtro.year, Some(2026));
                assert_eq!(filtro.tipodevictima, Some(2));
                assert_eq!(filtro.sexo.as_deref(), Some("Mujer"));
                assert_eq!(filtro.pagina, Some(3));
                assert_eq!(filtro.tamano, Some(10));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }
        let ruta = interpretar_ruta(
            "/api/v1/registros?info_gob=ENE&controlr=2025&municipio=Puebla&numeroexpediente_desde=10&numeroexpediente_hasta=20&anio_expediente=2024",
        )
        .unwrap();
        match ruta {
            RutaFud::Registros(filtro) => {
                assert_eq!(filtro.info_gob.as_deref(), Some("ENE"));
                assert_eq!(filtro.controlr, Some(2025));
                assert_eq!(filtro.municipio.as_deref(), Some("Puebla"));
                assert_eq!(filtro.numeroexpediente_desde, Some(10));
                assert_eq!(filtro.numeroexpediente_hasta, Some(20));
                assert_eq!(filtro.anio_expediente, Some(2024));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }
        let ruta = interpretar_ruta(
            "/api/v1/registros/exportar?buscar=Ana&controlr=2025&info_gob=ENE&municipio=Puebla",
        )
        .unwrap();
        match ruta {
            RutaFud::RegistrosExportar(filtro) => {
                assert_eq!(filtro.buscar.as_deref(), Some("Ana"));
                assert_eq!(filtro.controlr, Some(2025));
                assert_eq!(filtro.info_gob.as_deref(), Some("ENE"));
                assert_eq!(filtro.municipio.as_deref(), Some("Puebla"));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }
        assert!(matches!(
            interpretar_ruta("/api/v1/registros/8").unwrap(),
            RutaFud::Registro(8)
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fud/configuracion").unwrap(),
            RutaFud::Configuracion
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fud/configuracion/probar").unwrap(),
            RutaFud::ConfiguracionProbar
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fud/configuracion/s3/probar").unwrap(),
            RutaFud::ConfiguracionS3Probar
        ));
    }

    #[test]
    fn rechaza_rutas_y_parametros_invalidos() {
        assert!(interpretar_ruta("/api/v1/pedidos").is_err());
        assert!(interpretar_ruta("/api/v1/../secretos").is_err());
        assert!(interpretar_ruta("/otra/ruta").is_err());
        assert!(interpretar_ruta("/api/v1/fuds/abc").is_err());
        assert!(interpretar_ruta("/api/v1/fuds/1/documentos/x").is_err());
        assert!(interpretar_ruta("/api/v1/fuds/1/documentos/8/archivo/extra").is_err());
        assert!(interpretar_ruta("/api/v1/fuds/1/documentos/8/archivo/").is_ok());
        assert!(interpretar_ruta("/api/v1/fuds/1/documentos/8/otro").is_err());
        assert!(interpretar_ruta("/api/v1/fuds?pagina=abc").is_err());
        assert!(interpretar_ruta("/api/v1/fuds?status=quizas").is_err());
        assert!(interpretar_ruta("/api/v1/fuds?year=2026.5").is_err());
        assert!(interpretar_ruta("/api/v1/registros/abc").is_err());
        assert!(interpretar_ruta("/api/v1/registros/1/extra").is_err());
        assert!(interpretar_ruta("/api/v1/registros?con_registro=quizas").is_err());
        assert!(interpretar_ruta("/api/v1/registros?year=2026.5").is_err());
        assert!(interpretar_ruta("/api/v1/registros?tipodevictima=4").is_err());
        assert!(interpretar_ruta("/api/v1/registros?sexo=otro").is_err());
        assert!(interpretar_ruta("/api/v1/registros?controlr=1800").is_err());
        assert!(interpretar_ruta("/api/v1/registros?anio_expediente=abc").is_err());
        assert!(interpretar_ruta("/api/v1/registros?numeroexpediente_desde=-1").is_err());
        assert!(
            interpretar_ruta(
                "/api/v1/registros?numeroexpediente_desde=20&numeroexpediente_hasta=10"
            )
            .is_err()
        );
    }

    #[test]
    fn registro_valida_campos_obligatorios_y_administrador() {
        let sesion = sesion_prueba();
        let mut datos = json!({
            "fechamemo": "01 de enero de 2026",
            "memoatencion": "Atención",
            "ORDER": "Víctima",
            "tt": "CURP123",
            "EDAD": "30",
            "sexocol2": "Mujer",
            "tipodevictima": 2,
            "delitovictima": "Robo",
            "MUNICIPIO": "Centro",
            "SEXOABODADO": "Hombre",
            "id": 77,
            "AnioExpediente": 2026,
            "CONTROLR": 2026,
            "REGISTRO": "12",
            "HOJAS": "3"
        })
        .as_object()
        .unwrap()
        .clone();
        preparar_datos_registro(&mut datos, &sesion, true).unwrap();
        assert!(!datos.contains_key("id"));
        assert!(!datos.contains_key("AnioExpediente"));
        assert!(!datos.contains_key("CONTROLR"));
        assert_eq!(datos["EDAD"], 30);
        assert_eq!(datos["REGISTRO"], 12);
        assert_eq!(datos["HOJAS"], 3);
        assert_eq!(datos["tipodevictima"], 2);
        assert_eq!(datos["tipvictima"], "Víctima Indirecta");
        assert_eq!(datos["GRUPOS"], "0");
        assert_eq!(datos["discapa"], "0");

        let admin = sesion_admin_prueba();
        let mut datos_admin = json!({
            "fechamemo": "x",
            "memoatencion": "y",
            "ORDER": "MP",
            "tt": "C",
            "EDAD": 1,
            "sexocol2": "Hombre",
            "tipvictima": "Víctima Directa",
            "delitovictima": "d",
            "MUNICIPIO": "m",
            "SEXOABODADO": "Hombre",
            "id": 77,
            "AnioExpediente": 2026,
            "CONTROLR": 2026
        })
        .as_object()
        .unwrap()
        .clone();
        preparar_datos_registro(&mut datos_admin, &admin, true).unwrap();
        assert_eq!(datos_admin["id"], 77);
        assert_eq!(datos_admin["AnioExpediente"], 2026);
        assert_eq!(datos_admin["CONTROLR"], 2026);
        assert_eq!(datos_admin["tipodevictima"], 1);
        assert_eq!(datos_admin["tipvictima"], "Víctima Directa");

        let mut faltante = json!({"fechamemo": "x", "memoatencion": "y"})
            .as_object()
            .unwrap()
            .clone();
        let error = preparar_datos_registro(&mut faltante, &sesion, true).unwrap_err();
        assert!(error.mensaje.contains("ORDER"));
        assert!(error.mensaje.contains("obligatorio"));

        let mut tipo_invalido = json!({"tipodevictima": 9})
            .as_object()
            .unwrap()
            .clone();
        let error = preparar_datos_registro(&mut tipo_invalido, &sesion, true).unwrap_err();
        assert!(error.mensaje.contains("1, 2 o 3"));

        let mut entero_invalido = json!({"EDAD": "abc"})
            .as_object()
            .unwrap()
            .clone();
        let error = preparar_datos_registro(&mut entero_invalido, &sesion, true).unwrap_err();
        assert!(error.mensaje.contains("número entero"));

        let mut edad_fuera_de_rango = json!({"EDAD": 151})
            .as_object()
            .unwrap()
            .clone();
        let error = preparar_datos_registro(&mut edad_fuera_de_rango, &sesion, false).unwrap_err();
        assert!(error.mensaje.contains("0 y 150"));

        let mut edad_negativa = json!({"EDAD": -1})
            .as_object()
            .unwrap()
            .clone();
        let error = preparar_datos_registro(&mut edad_negativa, &sesion, false).unwrap_err();
        assert!(error.mensaje.contains("0 y 150"));

        let mut tipo_texto_invalido = json!({"tipvictima": "Otra"})
            .as_object()
            .unwrap()
            .clone();
        let error =
            preparar_datos_registro(&mut tipo_texto_invalido, &sesion, false).unwrap_err();
        assert!(error.mensaje.contains("1, 2 o 3"));

        let mut actualizacion = json!({"EDAD": null})
            .as_object()
            .unwrap()
            .clone();
        let error = preparar_datos_registro(&mut actualizacion, &sesion, false).unwrap_err();
        assert!(error.mensaje.contains("EDAD"));

        let mut solo_admin = json!({"id": 99, "CONTROLR": 2025})
            .as_object()
            .unwrap()
            .clone();
        let error = preparar_datos_registro(&mut solo_admin, &sesion, false).unwrap_err();
        assert_eq!(error.mensaje, "No hay campos para actualizar");
    }

    #[test]
    fn registro_offline_crea_actualiza_lista_detalle_y_elimina() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let admin = sesion_admin_prueba();
        let cuerpo = json!({
            "fechamemo": "01 de enero de 2026",
            "memoatencion": "Atención",
            "ORDER": "Víctima",
            "tt": "CURP1",
            "EDAD": "30",
            "sexocol2": "Mujer",
            "tipodevictima": "1",
            "delitovictima": "Robo",
            "MUNICIPIO": "Centro",
            "SEXOABODADO": "Hombre",
            "id": 77,
            "AnioExpediente": 2026,
            "CONTROLR": 2026,
            "REGISTRO": 0,
            "nombrevictima": "Ana",
            "FolioFUD": "F-1"
        });
        let creado = crear_registro_offline(&conexion, &admin, Some(cuerpo)).unwrap();
        let objeto = creado.as_object().unwrap();
        let id_db = objeto["id_db"].as_i64().unwrap();
        assert!(id_db < 0);
        assert_eq!(objeto["id"], 77);
        assert_eq!(objeto["CONTROLR"], 2026);
        assert_eq!(objeto["tipodevictima"], 1);
        assert_eq!(objeto["tipvictima"], "Víctima Directa");
        assert_eq!(objeto["GRUPOS"], "0");
        assert_eq!(objeto["discapa"], "0");
        assert_eq!(objeto["HOJAS"], 0);

        let cache = leer_cache_registro(&conexion, id_db).unwrap().unwrap();
        assert_eq!(cache["id"], 77);
        assert_eq!(cache["id_db"], id_db);

        let (ruta, entidad, temp_id, cuerpo_outbox): (String, String, Option<i64>, String) =
            conexion
                .query_row(
                    "SELECT ruta, entidad, temp_id, cuerpo FROM fud_outbox
                     WHERE entidad = 'registro' AND metodo = 'POST'",
                    [],
                    |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?, fila.get(3)?)),
                )
                .unwrap();
        assert_eq!(ruta, "/api/v1/registros");
        assert_eq!(entidad, "registro");
        assert_eq!(temp_id, Some(id_db));
        let payload: Value = serde_json::from_str(&cuerpo_outbox).unwrap();
        assert!(payload.get("id_db").is_none());
        assert_eq!(payload["id"], 77);
        assert_eq!(payload["CONTROLR"], 2026);

        let listado = listar_registros_offline(&conexion, &sesion, &FiltroRegistros::default())
            .unwrap();
        assert_eq!(listado["total"], 1);
        assert_eq!(listado["elementos"][0]["id_db"], id_db);

        let buscar = FiltroRegistros {
            buscar: Some("ana".into()),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &buscar).unwrap()["total"],
            1
        );
        let sin_match = FiltroRegistros {
            buscar: Some("inexistente".into()),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &sin_match).unwrap()["total"],
            0
        );
        let por_nombre_columna = FiltroRegistros {
            columnas: std::collections::HashMap::from([(
                "nombrevictima".to_string(),
                "ana".to_string(),
            )]),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &por_nombre_columna).unwrap()["total"],
            1
        );
        let por_tipo_columna = FiltroRegistros {
            columnas: std::collections::HashMap::from([(
                "tipodevictima".to_string(),
                "directa".to_string(),
            )]),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &por_tipo_columna).unwrap()["total"],
            1
        );
        let sin_columna = FiltroRegistros {
            columnas: std::collections::HashMap::from([(
                "nombrevictima".to_string(),
                "inexistente".to_string(),
            )]),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &sin_columna).unwrap()["total"],
            0
        );

        let sin_registro = FiltroRegistros {
            con_registro: Some(false),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &sin_registro).unwrap()["total"],
            1
        );
        let con_registro = FiltroRegistros {
            con_registro: Some(true),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &con_registro).unwrap()["total"],
            0
        );
        let nuevos_filtros = FiltroRegistros {
            municipio: Some("centro".into()),
            controlr: Some(2026),
            anio_expediente: Some(2026),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &nuevos_filtros).unwrap()["total"],
            1
        );
        let municipio_distinto = FiltroRegistros {
            municipio: Some("otro".into()),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &municipio_distinto).unwrap()["total"],
            0
        );
        let por_year = FiltroRegistros {
            year: Some(2026),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &por_year).unwrap()["total"],
            1
        );
        let otro_year = FiltroRegistros {
            year: Some(2025),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &otro_year).unwrap()["total"],
            0
        );
        let por_tipo = FiltroRegistros {
            tipodevictima: Some(1),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &por_tipo).unwrap()["total"],
            1
        );
        let por_sexo = FiltroRegistros {
            sexo: Some("Mujer".into()),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &por_sexo).unwrap()["total"],
            1
        );
        let otro_sexo = FiltroRegistros {
            sexo: Some("Hombre".into()),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &otro_sexo).unwrap()["total"],
            0
        );

        let detalle = detalle_registro_offline(&conexion, &sesion, id_db).unwrap();
        assert_eq!(detalle["id"], 77);
        assert_eq!(detalle["id_db"], id_db);
        assert_eq!(detalle["seguimientos"], json!([]));

        let actualizado = actualizar_registro_offline(
            &conexion,
            &sesion,
            id_db,
            Some(json!({
                "nombrevictima": "Ana Actualizada",
                "REGISTRO": 5,
                "tipodevictima": "2"
            })),
        )
        .unwrap();
        assert_eq!(actualizado["id"], 77);
        assert_eq!(actualizado["CONTROLR"], 2026);
        assert_eq!(actualizado["REGISTRO"], 5);
        assert_eq!(actualizado["tipodevictima"], 2);
        assert_eq!(actualizado["tipvictima"], "Víctima Indirecta");
        let cache = leer_cache_registro(&conexion, id_db).unwrap().unwrap();
        assert_eq!(cache["id"], 77);
        assert_eq!(cache["CONTROLR"], 2026);
        assert_eq!(cache["nombrevictima"], "Ana Actualizada");

        let (ruta_put, cuerpo_put): (String, String) = conexion
            .query_row(
                "SELECT ruta, cuerpo FROM fud_outbox
                 WHERE entidad = 'registro' AND metodo = 'PUT'",
                [],
                |fila| Ok((fila.get(0)?, fila.get(1)?)),
            )
            .unwrap();
        assert_eq!(ruta_put, format!("/api/v1/registros/{id_db}"));
        let payload_put: Value = serde_json::from_str(&cuerpo_put).unwrap();
        assert!(payload_put.get("id_db").is_none());
        assert!(payload_put.get("id").is_none());
        assert!(payload_put.get("CONTROLR").is_none());

        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &con_registro).unwrap()["total"],
            1
        );
        let por_tipo2 = FiltroRegistros {
            tipodevictima: Some(2),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &por_tipo2).unwrap()["total"],
            1
        );
        let por_registro_columna = FiltroRegistros {
            columnas: std::collections::HashMap::from([(
                "registro".to_string(),
                "00005".to_string(),
            )]),
            ..Default::default()
        };
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &por_registro_columna).unwrap()["total"],
            1
        );

        let error = eliminar_registro_offline(&conexion, &sesion, id_db).unwrap_err();
        assert_eq!(
            error.mensaje,
            "Solo el administrador puede eliminar registros"
        );
        assert!(leer_cache_registro(&conexion, id_db).unwrap().is_some());

        let admin = sesion_admin_prueba();
        let eliminado = eliminar_registro_offline(&conexion, &admin, id_db).unwrap();
        assert_eq!(eliminado["id"], 77);
        assert!(leer_cache_registro(&conexion, id_db).unwrap().is_none());
        assert!(detalle_registro_offline(&conexion, &sesion, id_db).is_err());
        let ruta_delete: String = conexion
            .query_row(
                "SELECT ruta FROM fud_outbox
                 WHERE entidad = 'registro' AND metodo = 'DELETE'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(ruta_delete, format!("/api/v1/registros/{id_db}"));
        assert_eq!(
            listar_registros_offline(&conexion, &sesion, &FiltroRegistros::default()).unwrap()
                ["total"],
            0
        );
    }

    #[test]
    fn aplicar_exito_sync_registro_conserva_id_de_negocio_y_mapea_id_db() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let mut local = Map::new();
        local.insert("id".into(), json!(77));
        local.insert("id_db".into(), json!(-1));
        local.insert("nombrevictima".into(), json!("Temporal"));
        guardar_cache_registro(&conexion, -1, &local).unwrap();

        let fila_post = FilaOutbox {
            id: 1,
            metodo: "POST".into(),
            ruta: "/api/v1/registros".into(),
            cuerpo: None,
            entidad: "registro".into(),
            temp_id: Some(-1),
        };
        let respuesta_post = json!({
            "id_db": 500,
            "id": 77,
            "nombrevictima": "Oficial",
            "REGISTRO": 9,
            "CONTROLR": 2026
        });
        aplicar_exito_sync(&conexion, &sesion, &fila_post, &respuesta_post).unwrap();
        assert!(leer_cache_registro(&conexion, -1).unwrap().is_none());
        let guardado = leer_cache_registro(&conexion, 500).unwrap().unwrap();
        assert_eq!(guardado["id"], 77);
        assert_eq!(guardado["id_db"], 500);
        assert_eq!(guardado["nombrevictima"], "Oficial");
        assert_eq!(guardado["REGISTRO"], 9);
        let real_id: i64 = conexion
            .query_row(
                "SELECT real_id FROM fud_id_map WHERE entidad = 'registro' AND temp_id = -1",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(real_id, 500);

        let fila_put = FilaOutbox {
            id: 2,
            metodo: "PUT".into(),
            ruta: "/api/v1/registros/500".into(),
            cuerpo: None,
            entidad: "registro".into(),
            temp_id: None,
        };
        aplicar_exito_sync(
            &conexion,
            &sesion,
            &fila_put,
            &json!({"id_db": 500, "id": 77, "nombrevictima": "Actualizado"}),
        )
        .unwrap();
        let guardado = leer_cache_registro(&conexion, 500).unwrap().unwrap();
        assert_eq!(guardado["id"], 77);
        assert_eq!(guardado["nombrevictima"], "Actualizado");
        assert_eq!(guardado["REGISTRO"], 9);

        let fila_delete = FilaOutbox {
            id: 3,
            metodo: "DELETE".into(),
            ruta: "/api/v1/registros/500".into(),
            cuerpo: None,
            entidad: "registro".into(),
            temp_id: Some(-1),
        };
        aplicar_exito_sync(&conexion, &sesion, &fila_delete, &json!({})).unwrap();
        assert!(leer_cache_registro(&conexion, 500).unwrap().is_none());
    }

    #[test]
    fn permisos_y_administracion_de_sesion() {
        let mut sesion = Sesion {
            access_token: String::new(),
            access_expira_en: chrono::Utc::now(),
            refresh_token: String::new(),
            refresh_expira_en: chrono::Utc::now(),
            usuario_id: "u-1".to_string(),
            nombre: "Prueba".to_string(),
            correo: "prueba@test.mx".to_string(),
            permisos: vec!["fud:leer".to_string()],
            roles: vec!["USUARIO".to_string()],
        };
        assert!(sesion.exigir("fud:leer").is_ok());
        assert!(sesion.exigir("fud:crear").is_err());
        assert!(exigir_admin_fud(&sesion).is_err());

        sesion.roles = vec!["ADMINISTRADOR".to_string()];
        assert!(sesion.exigir("fud:eliminar").is_ok());
        assert!(exigir_admin_fud(&sesion).is_ok());
    }

    fn sesion_prueba() -> Sesion {
        Sesion {
            access_token: String::new(),
            access_expira_en: chrono::Utc::now(),
            refresh_token: String::new(),
            refresh_expira_en: chrono::Utc::now(),
            usuario_id: "u-1".to_string(),
            nombre: "Usuario Prueba".to_string(),
            correo: "prueba@test.mx".to_string(),
            permisos: vec![
                "fud:leer",
                "fud:crear",
                "fud:editar",
                "fud:eliminar",
                "fud_documentos:leer",
                "fud_documentos:crear",
                "fud_documentos:eliminar",
                "asesores:leer",
                "asesores:crear",
                "asesores:editar",
                "asesores:eliminar",
                "designaciones:leer",
                "designaciones:crear",
                "designaciones:editar",
                "designaciones:eliminar",
                "registros:leer",
                "registros:crear",
                "registros:editar",
                "registros:eliminar",
                "fud:imprimir",
            ]
            .into_iter()
            .map(str::to_string)
            .collect(),
            roles: vec!["USUARIO".to_string(), "REGISTRO".to_string()],
        }
    }

    fn sesion_admin_prueba() -> Sesion {
        let mut sesion = sesion_prueba();
        sesion.roles = vec!["ADMINISTRADOR".to_string()];
        sesion
    }

    fn conexion_prueba() -> Connection {
        crate::db::abrir_en_memoria().unwrap()
    }

    #[test]
    fn errores_de_conexion_se_clasifican_sin_confundir_validacion() {
        let io = FudError::from(sqlx::Error::Io(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "rechazada",
        )));
        assert!(io.sin_conexion);
        assert!(FudError::from(sqlx::Error::PoolTimedOut).sin_conexion);
        assert!(FudError::from(sqlx::Error::PoolClosed).sin_conexion);
        assert!(FudError::from(sqlx::Error::WorkerCrashed).sin_conexion);
        assert!(es_error_conexion_sqlx(&sqlx::Error::Protocol(
            "protocolo".to_string()
        )));
        assert!(es_error_conexion_sqlx(&sqlx::Error::Tls(
            "tls".to_string().into()
        )));
        assert!(!FudError::nuevo("base FUD no configurada").sin_conexion);
        assert!(!FudError::inprocesable("dato inválido").sin_conexion);
        assert!(!FudError::conflicto("duplicado").sin_conexion);
        let no_encontrado = FudError::no_encontrado("no existe");
        assert!(!no_encontrado.sin_conexion);
        assert!(no_encontrado.es_no_encontrado);
        assert!(!FudError::inprocesable("dato inválido").es_no_encontrado);
    }

    #[test]
    fn identidad_usuario_fud_normaliza_correo_y_usa_correo_sin_nombre() {
        let mut sesion = sesion_prueba();
        sesion.correo = "  Usuario@Ejemplo.MX ".to_string();
        sesion.nombre = "  ".to_string();
        let (nombre, correo) = identidad_usuario_fud(&sesion).unwrap();
        assert_eq!(nombre, "usuario@ejemplo.mx");
        assert_eq!(correo, "usuario@ejemplo.mx");

        sesion.nombre = "  Ana Pérez  ".to_string();
        let (nombre, _) = identidad_usuario_fud(&sesion).unwrap();
        assert_eq!(nombre, "Ana Pérez");

        sesion.correo = "   ".to_string();
        assert!(identidad_usuario_fud(&sesion).is_err());
    }

    #[test]
    fn parsea_filtros_por_columna_de_registros() {
        let filtro = parsear_filtro_registros(Some(
            "col_nombrevictima=ana&col_tipodevictima=directa&col_registro=00005",
        ))
        .unwrap();
        assert_eq!(
            filtro.columnas.get("nombrevictima").map(String::as_str),
            Some("ana")
        );
        assert_eq!(
            filtro.columnas.get("tipodevictima").map(String::as_str),
            Some("directa")
        );
        assert_eq!(
            filtro.columnas.get("registro").map(String::as_str),
            Some("00005")
        );
        assert!(parsear_filtro_registros(Some("col_inexistente=x")).is_err());
        assert!(parsear_filtro_registros(Some("col_nombrevictima=%20%20"))
            .unwrap()
            .columnas
            .is_empty());
    }

    #[test]
    fn encabezado_designacion_usa_instancia_que_dirige_y_fecha_oficio() {
        let objeto = json!({
            "inst_dirige": "ABOGADO FERNANDO MARTÍNEZ",
            "fecha_oficio": "30 de noviembre de 2026"
        });
        let proceso = json!({
            "juez": "JUEZ ANTERIOR",
            "adscripcion": "JUZGADO DE CONTROL",
            "fecha": "2026-11-01"
        });
        let (mp, unidad, fecha) =
            encabezado_designacion(&objeto, None, Some(&proceso));
        assert_eq!(mp, "ABOGADO FERNANDO MARTÍNEZ");
        assert_eq!(unidad, "JUZGADO DE CONTROL");
        assert_eq!(fecha, "30 de noviembre de 2026");
    }

    #[test]
    fn interpreta_rutas_de_sincronizacion() {
        assert!(matches!(
            interpretar_ruta("/api/v1/fud/sincronizacion").unwrap(),
            RutaFud::Sincronizacion
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fud/sincronizar").unwrap(),
            RutaFud::Sincronizar
        ));
    }

    #[test]
    fn crea_fud_offline_con_id_temporal_y_outbox() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        assert_eq!(siguiente_id_temporal(&conexion, "fud").unwrap(), -1);

        let creado = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre_victima": "Ana", "folioFUD": "F-1" })),
        )
        .unwrap();
        let year = Local::now().year();
        assert_eq!(creado["id"], -1);
        assert_eq!(creado["year"], year);
        assert_eq!(creado["expediente"], 1);
        assert_eq!(creado["status"], true);
        assert_eq!(creado["flujo_state_id"], 0);
        assert_eq!(creado["usuario_nombre"], "Usuario Prueba");
        assert_eq!(creado["total_documentos"], 0);
        assert!(creado["asesor_actual"].is_null());
        assert_eq!(
            creado["unico"].as_str().unwrap(),
            format!("{:08}/{}", 1, year)
        );
        assert_eq!(
            creado["fecha"].as_str().unwrap(),
            Local::now().format("%Y-%m-%d").to_string()
        );

        let segundo = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre_victima": "Luis" })),
        )
        .unwrap();
        assert_eq!(segundo["id"], -2);
        assert_eq!(segundo["expediente"], 2);

        let (metodo, ruta, cuerpo, entidad, temp_id): (String, String, String, String, i64) =
            conexion
                .query_row(
                    "SELECT metodo, ruta, cuerpo, entidad, temp_id FROM fud_outbox ORDER BY id LIMIT 1",
                    [],
                    |fila| {
                        Ok((
                            fila.get(0)?,
                            fila.get(1)?,
                            fila.get(2)?,
                            fila.get(3)?,
                            fila.get(4)?,
                        ))
                    },
                )
                .unwrap();
        assert_eq!(metodo, "POST");
        assert_eq!(ruta, "/api/v1/fuds");
        assert_eq!(entidad, "fud");
        assert_eq!(temp_id, -1);
        let payload: Value = serde_json::from_str(&cuerpo).unwrap();
        for campo in ["id", "user_id", "year", "unico", "status", "expediente", "flujo_state_id"] {
            assert!(
                payload.get(campo).is_none(),
                "el payload no debe incluir {campo}"
            );
        }
        assert_eq!(payload["nombre_victima"], "Ana");
        assert_eq!(payload["folioFUD"], "F-1");

        let estado = estado_sincronizacion_local(&conexion, true, &sesion.usuario_id).unwrap();
        assert_eq!(estado["configurada"], true);
        assert_eq!(estado["fuera_de_linea"], false);
        assert_eq!(estado["pendientes"], 2);
        assert_eq!(estado["conflictos"], 0);
        assert!(estado["ultimo_error"].is_null());
        assert!(estado["ultima_sync"].is_null());

        let auditoria: i64 = conexion
            .query_row(
                "SELECT count(*) FROM fud_auditoria WHERE entidad = 'fud' AND accion = 'CREAR'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(auditoria, 2);
    }

    #[test]
    fn fud_offline_rechaza_numero_unico_duplicado() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "unico": "ESP/2026", "nombre_victima": "Ana" })),
        )
        .unwrap();
        let error = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "unico": "ESP/2026", "nombre_victima": "Luis" })),
        )
        .unwrap_err();
        assert!(error.mensaje.contains("número único"));
        assert!(!error.sin_conexion);
        assert_eq!(error.mensaje, "Ya existe un FUD con el número único ESP/2026");
        let total: i64 = conexion
            .query_row("SELECT count(*) FROM fud_cache WHERE entidad = 'fud'", [], |fila| {
                fila.get(0)
            })
            .unwrap();
        assert_eq!(total, 1);
    }

    #[test]
    fn actualiza_y_elimina_fud_offline_sin_mezclar_campos_protegidos() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let creado = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre_victima": "Ana", "folioFUD": "F-1" })),
        )
        .unwrap();
        let id = creado["id"].as_i64().unwrap();
        let unico_original = creado["unico"].as_str().unwrap().to_string();
        let year_original = creado["year"].as_i64().unwrap();

        let actualizado = actualizar_fud_offline(
            &conexion,
            &sesion,
            id,
            Some(json!({
                "nombre_victima": "Nuevo",
                "id": 99,
                "user_id": 9,
                "expediente": 50,
                "year": 1999,
                "unico": "OTRO/1",
                "status": false
            })),
        )
        .unwrap();
        assert_eq!(actualizado["id"], id);
        assert_eq!(actualizado["nombre_victima"], "Nuevo");
        assert_eq!(actualizado["user_id"], 0);
        assert_eq!(actualizado["expediente"], 1);
        assert_eq!(actualizado["year"], year_original);
        assert_eq!(actualizado["unico"], unico_original);
        assert_eq!(actualizado["status"], true);

        let (metodo, ruta, cuerpo): (String, String, Option<String>) = conexion
            .query_row(
                "SELECT metodo, ruta, cuerpo FROM fud_outbox WHERE metodo = 'PUT'",
                [],
                |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?)),
            )
            .unwrap();
        assert_eq!(metodo, "PUT");
        assert_eq!(ruta, format!("/api/v1/fuds/{id}"));
        let payload: Value = serde_json::from_str(&cuerpo.unwrap()).unwrap();
        for campo in ["id", "user_id", "expediente", "year", "unico", "status"] {
            assert!(payload.get(campo).is_none(), "no debe enviar {campo}");
        }

        let admin = sesion_admin_prueba();
        let eliminado = eliminar_fud_offline(&conexion, &admin, id).unwrap();
        assert_eq!(eliminado["status"], false);
        let cache = leer_cache_entidad_id(&conexion, "fud", id).unwrap().unwrap();
        assert_eq!(cache["status"], false);
        let delete: i64 = conexion
            .query_row(
                "SELECT count(*) FROM fud_outbox WHERE metodo = 'DELETE' AND ruta = ?1",
                [format!("/api/v1/fuds/{id}")],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(delete, 1);
    }

    #[test]
    fn asesor_offline_crea_actualiza_y_elimina() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let creado = crear_asesor_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre": "  Juan  ", "correo": "juan@test.mx" })),
        )
        .unwrap();
        assert_eq!(creado["id"], -1);
        assert_eq!(creado["tempid"], -1);
        assert_eq!(creado["nombre"], "Juan");
        assert_eq!(creado["status"], 1);
        assert_eq!(creado["id_user"], 0);

        let payload: Value = serde_json::from_str(
            &conexion
                .query_row(
                    "SELECT cuerpo FROM fud_outbox WHERE id = 1",
                    [],
                    |fila| fila.get::<_, String>(0),
                )
                .unwrap(),
        )
        .unwrap();
        assert!(payload.get("id").is_none());
        assert!(payload.get("id_user").is_none());
        assert!(payload.get("tempid").is_none());
        assert_eq!(payload["nombre"], "Juan");

        let con_tempid = crear_asesor_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre": "María", "tempid": 7 })),
        )
        .unwrap();
        assert_eq!(con_tempid["id"], -2);
        assert_eq!(con_tempid["tempid"], 7);
        let payload: Value = serde_json::from_str(
            &conexion
                .query_row(
                    "SELECT cuerpo FROM fud_outbox WHERE id = 2",
                    [],
                    |fila| fila.get::<_, String>(0),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(payload["tempid"], 7);

        let duplicado = crear_asesor_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre": "Otro", "tempid": 7 })),
        )
        .unwrap_err();
        assert!(duplicado.mensaje.contains("tempid"));

        let sin_nombre = crear_asesor_offline(&conexion, &sesion, Some(json!({ "correo": "x@x.mx" })))
            .unwrap_err();
        assert_eq!(sin_nombre.mensaje, "El nombre del asesor es obligatorio");

        let actualizado = actualizar_asesor_offline(
            &conexion,
            &sesion,
            -1,
            Some(json!({ "nombre": "Pedro", "status": 0, "id": 44 })),
        )
        .unwrap();
        assert_eq!(actualizado["nombre"], "Pedro");
        assert_eq!(actualizado["status"], 0);
        assert_eq!(actualizado["id"], -1);
        assert_eq!(actualizado["tempid"], -1);

        let eliminado = eliminar_asesor_offline(&conexion, &sesion, -1).unwrap();
        assert_eq!(eliminado["status"], 0);
        let put_body: String = conexion
            .query_row(
                "SELECT cuerpo FROM fud_outbox WHERE metodo = 'PUT' AND ruta = '/api/v1/asesores/-1'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        let payload: Value = serde_json::from_str(&put_body).unwrap();
        assert!(payload.get("id").is_none());
        assert!(payload.get("tempid").is_none());
    }

    #[test]
    fn designacion_offline_crea_fud_y_valida_duplicados() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let asesor = crear_asesor_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre": "Asesor Registro" })),
        )
        .unwrap();
        let asesor_id = asesor["id"].as_i64().unwrap();

        let designacion = crear_designacion_offline(
            &conexion,
            &sesion,
            Some(json!({
                "asesor_id": asesor_id,
                "victima": "Ana Duplicada",
                "cdi_nuat_cja_toca": "CDI: 100/2026",
                "municipio": "Puebla",
                "inst_dirige": "Fiscalía",
                "num_oficio_autoridad": "OF-1"
            })),
        )
        .unwrap();
        let fud_id = designacion["fud_id"].as_i64().unwrap();
        assert!(fud_id < 0);
        let fud = leer_cache_entidad_id(&conexion, "fud", fud_id)
            .unwrap()
            .unwrap();
        assert_eq!(fud["nombre_victima"], "Ana Duplicada");
        assert_eq!(fud["carpeta_insti"], "CDI: 100/2026");

        let duplicado = crear_designacion_offline(
            &conexion,
            &sesion,
            Some(json!({
                "asesor_id": asesor_id,
                "victima": " ana duplicada ",
                "cdi_nuat_cja_toca": "CDI:  100/2026"
            })),
        )
        .unwrap_err();
        assert!(duplicado
            .mensaje
            .contains("Ya existe un expediente en FUDs"));

        let segundo = crear_designacion_offline(
            &conexion,
            &sesion,
            Some(json!({
                "asesor_id": asesor_id,
                "victima": "Ana Duplicada",
                "cdi_nuat_cja_toca": "CDI: 200/2026"
            })),
        )
        .unwrap();
        assert_ne!(segundo["fud_id"], designacion["fud_id"]);
    }

    #[test]
    fn designacion_y_documento_offline_con_ids_temporales() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let fud = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({
                "nombre_victima": "Ana",
                "apellido1_victima": "Pérez",
                "folioFUD": "F-9"
            })),
        )
        .unwrap();
        let fud_id = fud["id"].as_i64().unwrap();
        let asesor = crear_asesor_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre": "Juan" })),
        )
        .unwrap();
        let asesor_id = asesor["id"].as_i64().unwrap();

        let designacion = crear_designacion_offline(
            &conexion,
            &sesion,
            Some(json!({
                "fud_id": fud_id,
                "asesor_id": asesor_id,
                "fecha_recepcion_saj": "2026-11-30",
                "fecha_oficio": "30 de noviembre de 2026",
                "inst_dirige": "Jueza de Control"
            })),
        )
        .unwrap();
        assert_eq!(designacion["id"], -1);
        assert_eq!(designacion["fud_id"], fud_id);
        assert_eq!(designacion["asesor_id"], asesor_id);
        assert_eq!(designacion["fecha_recepcion_saj"], "2026-11-30");
        assert_eq!(designacion["fecha_oficio"], "30 de noviembre de 2026");
        assert_eq!(designacion["inst_dirige"], "Jueza de Control");
        assert_eq!(designacion["status"], true);
        assert_eq!(designacion["enviado"], false);
        assert_eq!(designacion["NameFile"], "0");
        assert_eq!(designacion["asunto"], "AA");
        assert_eq!(designacion["servidor_publico_asignado"], "Juan");
        assert_eq!(designacion["asesor_nombre"], "Juan");
        assert_eq!(designacion["fud_unico"], fud["unico"]);
        assert_eq!(designacion["fud_folio"], "F-9");
        assert_eq!(designacion["victima_nombre"], "Ana Pérez");
        assert_eq!(designacion["usuario_nombre"], "Usuario Prueba");

        let payload: Value = serde_json::from_str(
            &conexion
                .query_row(
                    "SELECT cuerpo FROM fud_outbox WHERE entidad = 'designacion'",
                    [],
                    |fila| fila.get::<_, String>(0),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(payload["fud_id"], fud_id);
        assert_eq!(payload["asesor_id"], asesor_id);
        assert_eq!(payload["fecha_oficio"], "30 de noviembre de 2026");
        assert!(payload.get("id").is_none());

        let otro_asesor = crear_asesor_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre": "María" })),
        )
        .unwrap();
        let otro_id = otro_asesor["id"].as_i64().unwrap();
        let actualizada = actualizar_designacion_offline(
            &conexion,
            &sesion,
            -1,
            Some(json!({
                "asesor_id": otro_id,
                "observacion": "Cambio",
                "fecha_oficio": "1 de diciembre de 2026"
            })),
        )
        .unwrap();
        assert_eq!(actualizada["asesor_id"], otro_id);
        assert_eq!(actualizada["asesor_nombre"], "María");
        assert_eq!(actualizada["observacion"], "Cambio");
        assert_eq!(actualizada["fecha_oficio"], "1 de diciembre de 2026");
        assert_eq!(actualizada["fud_id"], fud_id);
        assert_eq!(actualizada["fud_unico"], fud["unico"]);

        let listado = listar_designaciones_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("María".to_string()),
                status: Some(true),
                fud_id: Some(fud_id),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(listado["total"], 1);
        assert_eq!(listado["elementos"][0]["asesor_nombre"], "María");

        let detalle = detalle_fud_offline(&conexion, &sesion, fud_id).unwrap();
        assert_eq!(detalle["asesor_actual"], "María");
        assert_eq!(detalle["designacion_activa"]["id"], -1);
        assert_eq!(detalle["total_documentos"], 0);

        let sin_archivo = crear_documento_offline(
            &conexion,
            &sesion,
            fud_id,
            Some(json!({ "name": "x" })),
        )
        .unwrap_err();
        assert_eq!(sin_archivo.mensaje, "El campo file_path es obligatorio");

        let documento = crear_documento_offline(
            &conexion,
            &sesion,
            fud_id,
            Some(json!({ "file_path": "/docs/escrito.pdf" })),
        )
        .unwrap();
        assert_eq!(documento["id"], -1);
        assert_eq!(documento["name"], "escrito.pdf");
        assert_eq!(documento["nombre_doc"], "DOCUMENTO");
        assert_eq!(documento["fud_id"], fud_id);
        assert_eq!(documento["user_id"], 0);
        assert_eq!(documento["tiene_archivo"], false);
        assert_eq!(documento["previsualizable"], false);
        assert!(documento["archivo_mime"].is_null());
        assert!(documento["archivo_tamano"].is_null());
        assert!(documento["archivo_nombre"].is_null());
        assert_eq!(
            leer_cache_entidad_id(&conexion, "fud", fud_id).unwrap().unwrap()["total_documentos"],
            1
        );
        let documentos = listar_documentos_fud_offline(&conexion, &sesion, fud_id).unwrap();
        assert_eq!(documentos["total"], 1);
        assert_eq!(documentos["pagina"], 1);
        assert_eq!(documentos["tamano"], 1);

        let borrado = eliminar_documento_offline(&conexion, &sesion, fud_id, -1).unwrap();
        assert_eq!(borrado["id"], -1);
        assert!(leer_cache_entidad_id(&conexion, "documento", -1)
            .unwrap()
            .is_none());
        assert_eq!(
            leer_cache_entidad_id(&conexion, "fud", fud_id).unwrap().unwrap()["total_documentos"],
            0
        );
        let ruta_delete: String = conexion
            .query_row(
                "SELECT ruta FROM fud_outbox WHERE metodo = 'DELETE' AND entidad = 'documento'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(ruta_delete, format!("/api/v1/fuds/{fud_id}/documentos/-1"));

        let borrada_designacion = eliminar_designacion_offline(&conexion, &sesion, -1).unwrap();
        assert_eq!(borrada_designacion["status"], false);
        let detalle = detalle_fud_offline(&conexion, &sesion, fud_id).unwrap();
        assert!(detalle["designacion_activa"].is_null());
        assert!(detalle["asesor_actual"].is_null());
    }

    #[test]
    fn lecturas_offline_filtran_paginan_y_enriquecen() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        assert_eq!(
            normalizar_busqueda("  CATALINA   GARCÍA "),
            "catalina garcia"
        );
        assert_eq!(
            normalizar_busqueda("CATALINA GARCIA"),
            "catalina garcia"
        );
        guardar_cache(
            &conexion,
            "fud",
            10,
            None,
            &json!({
                "unico": "00000010/2025",
                "year": 2025,
                "status": true,
                "nombre_victima": "Ana",
                "apellido1_victima": "Pérez",
                "curp_victima": "PEPA",
                "carpeta_insti": "CARP-1",
                "usuario_nombre": "Operador"
            })
            .as_object()
            .unwrap()
            .clone(),
        )
        .unwrap();
        guardar_cache(
            &conexion,
            "fud",
            20,
            None,
            &json!({
                "unico": "00000020/2026",
                "year": 2026,
                "status": false,
                "nombre_victima": "Luis",
                "apellido1_victima": "Aquino"
            })
            .as_object()
            .unwrap()
            .clone(),
        )
        .unwrap();
        guardar_cache(
            &conexion,
            "fud",
            30,
            None,
            &json!({
                "unico": "00000030/2026",
                "folioFUD": "FOLIO-9",
                "year": 2026,
                "status": true,
                "nombre_victima": "Ana María"
            })
            .as_object()
            .unwrap()
            .clone(),
        )
        .unwrap();
        guardar_cache(
            &conexion,
            "asesor",
            7,
            None,
            &json!({
                "tempid": 1,
                "nombre": "Asesor Uno",
                "status": 1
            })
            .as_object()
            .unwrap()
            .clone(),
        )
        .unwrap();
        guardar_cache(
            &conexion,
            "designacion",
            5,
            Some(30),
            &json!({
                "fud_id": 30,
                "asesor_id": 1,
                "status": true,
                "victima": "Ana María"
            })
            .as_object()
            .unwrap()
            .clone(),
        )
        .unwrap();
        for (doc_id, nombre) in [(2_i64, "a.pdf"), (3_i64, "b.pdf")] {
            guardar_cache(
                &conexion,
                "documento",
                doc_id,
                Some(30),
                &json!({ "fud_id": 30, "name": nombre })
                    .as_object()
                    .unwrap()
                    .clone(),
            )
            .unwrap();
        }

        let todos = listar_fuds_offline(&conexion, &sesion, &FiltroLista::default()).unwrap();
        assert_eq!(todos["total"], 3);
        assert_eq!(todos["pagina"], 1);
        assert_eq!(todos["tamano"], 20);
        assert_eq!(todos["elementos"][0]["id"], 30);
        assert_eq!(todos["elementos"][1]["id"], 20);
        assert_eq!(todos["elementos"][2]["id"], 10);
        assert_eq!(todos["elementos"][0]["total_documentos"], 2);
        assert_eq!(todos["elementos"][0]["asesor_actual"], "Asesor Uno");
        assert_eq!(todos["elementos"][2]["usuario_nombre"], "Operador");

        let por_buscar = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("ana".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_buscar["total"], 2);
        assert_eq!(por_buscar["elementos"][0]["id"], 30);
        assert_eq!(por_buscar["elementos"][1]["id"], 10);

        let por_nombre_completo = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("LUIS AQUINO".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_nombre_completo["total"], 1);
        assert_eq!(por_nombre_completo["elementos"][0]["id"], 20);

        let por_nombre_sin_acentos = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("ANA MARIA".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_nombre_sin_acentos["total"], 1);
        assert_eq!(por_nombre_sin_acentos["elementos"][0]["id"], 30);

        let por_nombre_con_acentos = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("ANA MARÍA".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_nombre_con_acentos["total"], 1);
        assert_eq!(por_nombre_con_acentos["elementos"][0]["id"], 30);

        let por_curp = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("PEPA".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_curp["total"], 1);
        assert_eq!(por_curp["elementos"][0]["id"], 10);

        let por_folio = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("FOLIO-9".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_folio["total"], 1);
        assert_eq!(por_folio["elementos"][0]["id"], 30);

        let por_status = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                status: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_status["total"], 1);
        assert_eq!(por_status["elementos"][0]["id"], 20);

        let por_year = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                year: Some(2026),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(por_year["total"], 2);

        let pagina_1 = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                pagina: Some(1),
                tamano: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(pagina_1["total"], 3);
        assert_eq!(pagina_1["elementos"].as_array().unwrap().len(), 1);
        assert_eq!(pagina_1["elementos"][0]["id"], 30);

        let pagina_2 = listar_fuds_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                pagina: Some(2),
                tamano: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(pagina_2["elementos"][0]["id"], 20);

        let asesores = listar_asesores_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                buscar: Some("asesor".to_string()),
                status: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(asesores["total"], 1);
        assert_eq!(asesores["elementos"][0]["id"], 7);
        let asesores_inactivos = listar_asesores_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                status: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(asesores_inactivos["total"], 0);

        let designaciones = listar_designaciones_offline(
            &conexion,
            &sesion,
            &FiltroLista {
                fud_id: Some(30),
                status: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(designaciones["total"], 1);
        let designacion = &designaciones["elementos"][0];
        assert_eq!(designacion["fud_unico"], "00000030/2026");
        assert_eq!(designacion["fud_folio"], "FOLIO-9");
        assert_eq!(designacion["victima_nombre"], "Ana María");
        assert_eq!(designacion["asesor_nombre"], "Asesor Uno");

        let documentos = listar_documentos_fud_offline(&conexion, &sesion, 30).unwrap();
        assert_eq!(documentos["total"], 2);
        assert_eq!(documentos["tamano"], 2);
        assert_eq!(documentos["elementos"][0]["id"], 3);
        assert_eq!(documentos["elementos"][0]["fud_id"], 30);
        assert_eq!(documentos["elementos"][0]["tiene_archivo"], false);
        assert_eq!(documentos["elementos"][0]["previsualizable"], false);
        assert!(documentos["elementos"][0]["archivo_mime"].is_null());
        assert!(documentos["elementos"][0]["archivo_tamano"].is_null());
        assert!(documentos["elementos"][0]["archivo_nombre"].is_null());

        let detalle = detalle_fud_offline(&conexion, &sesion, 30).unwrap();
        assert_eq!(detalle["total_documentos"], 2);
        assert_eq!(detalle["asesor_actual"], "Asesor Uno");
        assert_eq!(detalle["documentos"].as_array().unwrap().len(), 2);
        assert_eq!(detalle["documentos"][0]["tiene_archivo"], false);
        assert_eq!(detalle["documentos"][0]["previsualizable"], false);
        assert_eq!(detalle["designacion_activa"]["id"], 5);

        let detalle_asesor = detalle_asesor_offline(&conexion, &sesion, 7).unwrap();
        assert_eq!(detalle_asesor["nombre"], "Asesor Uno");
        let detalle_designacion = detalle_designacion_offline(&conexion, &sesion, 5).unwrap();
        assert_eq!(detalle_designacion["asesor_nombre"], "Asesor Uno");

        assert_eq!(
            detalle_fud_offline(&conexion, &sesion, 999).unwrap_err().mensaje,
            "FUD no encontrado"
        );
        assert_eq!(
            detalle_asesor_offline(&conexion, &sesion, 999).unwrap_err().mensaje,
            "Asesor no encontrado"
        );
        assert_eq!(
            detalle_designacion_offline(&conexion, &sesion, 999).unwrap_err().mensaje,
            "Designación no encontrada"
        );
        assert_eq!(
            listar_documentos_fud_offline(&conexion, &sesion, 999)
                .unwrap_err()
                .mensaje,
            "FUD no encontrado"
        );
    }

    #[test]
    fn reescribe_ids_temporales_en_rutas_y_cuerpos() {
        let conexion = conexion_prueba();
        conexion
            .execute_batch(
                "INSERT INTO fud_id_map(entidad, temp_id, temp_ref, real_id, real_ref)
                 VALUES ('fud', -1, NULL, 100, NULL),
                        ('asesor', -1, -1, 8, 3),
                        ('designacion', -2, NULL, 200, NULL),
                        ('documento', -3, NULL, 300, NULL),
                        ('registro', -4, NULL, 500, NULL);",
            )
            .unwrap();
        let mapas = cargar_mapa_ids(&conexion).unwrap();
        assert_eq!(
            reescribir_ruta("/api/v1/fuds/-1/documentos/-3", &mapas),
            "/api/v1/fuds/100/documentos/300"
        );
        assert_eq!(
            reescribir_ruta("/api/v1/fuds/-1", &mapas),
            "/api/v1/fuds/100"
        );
        assert_eq!(
            reescribir_ruta("/api/v1/asesores/-1", &mapas),
            "/api/v1/asesores/8"
        );
        assert_eq!(
            reescribir_ruta("/api/v1/designaciones/-2", &mapas),
            "/api/v1/designaciones/200"
        );
        assert_eq!(
            reescribir_ruta("/api/v1/registros/-4", &mapas),
            "/api/v1/registros/500"
        );
        assert_eq!(
            reescribir_ruta("/api/v1/fuds?pagina=1", &mapas),
            "/api/v1/fuds?pagina=1"
        );
        let cuerpo = reescribir_cuerpo(
            Some(r#"{"fud_id":-1,"asesor_id":-1,"nombre":"x"}"#.to_string()),
            &mapas,
        )
        .unwrap();
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["fud_id"], 100);
        assert_eq!(valor["asesor_id"], 3);
        assert_eq!(valor["nombre"], "x");
    }

    #[test]
    fn aplicar_exito_sync_remapea_cache_y_mapas() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        guardar_cache(
            &conexion,
            "fud",
            -1,
            None,
            &json!({ "unico": "00000001/2026", "status": true })
                .as_object()
                .unwrap()
                .clone(),
        )
        .unwrap();
        guardar_cache(
            &conexion,
            "documento",
            -2,
            Some(-1),
            &json!({ "fud_id": -1, "name": "a.pdf" })
                .as_object()
                .unwrap()
                .clone(),
        )
        .unwrap();
        guardar_cache(
            &conexion,
            "designacion",
            -3,
            Some(-1),
            &json!({ "fud_id": -1, "asesor_id": -5, "status": true })
                .as_object()
                .unwrap()
                .clone(),
        )
        .unwrap();

        let fila_fud = FilaOutbox {
            id: 1,
            metodo: "POST".into(),
            ruta: "/api/v1/fuds".into(),
            cuerpo: None,
            entidad: "fud".into(),
            temp_id: Some(-1),
        };
        let respuesta_fud = json!({
            "id": 100,
            "unico": "00000001/2026",
            "folioFUD": "F-100",
            "nombre_victima": "Ana",
            "apellido1_victima": "Pérez",
            "status": true
        });
        aplicar_exito_sync(&conexion, &sesion, &fila_fud, &respuesta_fud).unwrap();
        assert!(leer_cache_entidad_id(&conexion, "fud", -1).unwrap().is_none());
        let fud = leer_cache_entidad_id(&conexion, "fud", 100).unwrap().unwrap();
        assert_eq!(fud["unico"], "00000001/2026");
        assert_eq!(fud["usuario_nombre"], "Usuario Prueba");
        assert_eq!(fud["total_documentos"], 1);

        let documento = leer_cache_entidad(&conexion, "documento").unwrap();
        assert_eq!(documento[0].1, Some(100));
        assert_eq!(documento[0].2["fud_id"], 100);

        let designacion = leer_cache_entidad_id(&conexion, "designacion", -3).unwrap().unwrap();
        assert_eq!(designacion["fud_id"], 100);
        assert_eq!(designacion["fud_unico"], "00000001/2026");
        assert_eq!(designacion["fud_folio"], "F-100");
        assert_eq!(designacion["victima_nombre"], "Ana Pérez");

        let mapa_fud: (i64, Option<i64>) = conexion
            .query_row(
                "SELECT real_id, real_ref FROM fud_id_map WHERE entidad = 'fud' AND temp_id = -1",
                [],
                |fila| Ok((fila.get(0)?, fila.get(1)?)),
            )
            .unwrap();
        assert_eq!(mapa_fud, (100, None));

        guardar_cache(
            &conexion,
            "asesor",
            -5,
            None,
            &json!({ "id": -5, "tempid": -5, "nombre": "Temp", "status": 1 })
                .as_object()
                .unwrap()
                .clone(),
        )
        .unwrap();
        let fila_asesor = FilaOutbox {
            id: 2,
            metodo: "POST".into(),
            ruta: "/api/v1/asesores".into(),
            cuerpo: None,
            entidad: "asesor".into(),
            temp_id: Some(-5),
        };
        let respuesta_asesor = json!({
            "id": 8,
            "tempid": 3,
            "nombre": "Asesor Real",
            "status": 1
        });
        aplicar_exito_sync(&conexion, &sesion, &fila_asesor, &respuesta_asesor).unwrap();
        assert!(leer_cache_entidad_id(&conexion, "asesor", -5).unwrap().is_none());
        let asesor = leer_cache_entidad_id(&conexion, "asesor", 8).unwrap().unwrap();
        assert_eq!(asesor["tempid"], 3);
        let designacion = leer_cache_entidad_id(&conexion, "designacion", -3).unwrap().unwrap();
        assert_eq!(designacion["asesor_id"], 3);
        assert_eq!(designacion["asesor_nombre"], "Asesor Real");
        let mapa_asesor: (i64, Option<i64>, i64, Option<i64>) = conexion
            .query_row(
                "SELECT temp_id, temp_ref, real_id, real_ref FROM fud_id_map
                 WHERE entidad = 'asesor' AND temp_id = -5",
                [],
                |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?, fila.get(3)?)),
            )
            .unwrap();
        assert_eq!(mapa_asesor, (-5, Some(-5), 8, Some(3)));
    }

    #[test]
    fn valida_archivo_base64_mime_tamano_y_nombre() {
        let contenido = b"%PDF-1.4 contenido".to_vec();
        let b64 = STANDARD.encode(&contenido);
        let datos = json!({
            "archivo_base64": b64,
            "archivo_mime": " Application/PDF ; charset=binary",
            "archivo_nombre": "C:\\tmp\\..\\\"Acta\"\u{0007} Final.PDF ",
        });
        let archivo = validar_archivo_documento(datos.as_object().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(archivo.mime, "application/pdf");
        assert_eq!(archivo.nombre, "Acta Final.PDF");
        assert_eq!(archivo.contenido, contenido);

        let datos = json!({
            "archivo_base64": format!("data:application/pdf;base64,{b64}"),
            "archivo_nombre": "data.pdf",
        });
        let archivo = validar_archivo_documento(datos.as_object().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(archivo.mime, "application/pdf");
        assert_eq!(archivo.contenido, contenido);

        let datos = json!({
            "archivo_base64": STANDARD.encode(b"jpeg"),
            "archivo_nombre": "foto.JPG",
        });
        let archivo = validar_archivo_documento(datos.as_object().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(archivo.mime, "image/jpeg");
        assert_eq!(archivo.nombre, "foto.JPG");

        let datos = json!({
            "archivo_base64": STANDARD.encode(b"png"),
            "archivo_mime": "image/png",
        });
        let archivo = validar_archivo_documento(datos.as_object().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(archivo.nombre, "documento.png");

        let largo = format!("{}.pdf", "a".repeat(250));
        let datos = json!({
            "archivo_base64": STANDARD.encode(b"pdf"),
            "archivo_mime": "application/pdf",
            "archivo_nombre": largo,
        });
        let archivo = validar_archivo_documento(datos.as_object().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(archivo.nombre.chars().count(), 200);
        assert!(archivo.nombre.chars().all(|caracter| caracter == 'a'));

        let sin_archivo = Map::new();
        assert!(validar_archivo_documento(&sin_archivo).unwrap().is_none());
        let vacio = json!({ "archivo_base64": "   " });
        assert!(validar_archivo_documento(vacio.as_object().unwrap())
            .unwrap()
            .is_none());

        let mime_invalido = json!({
            "archivo_base64": STANDARD.encode(b"hola"),
            "archivo_mime": "text/plain",
            "archivo_nombre": "a.pdf",
        });
        let error = validar_archivo_documento(mime_invalido.as_object().unwrap()).unwrap_err();
        assert_eq!(
            error.mensaje,
            "Solo se permiten archivos PDF, PNG, JPEG, WEBP o GIF"
        );

        let extension_invalida = json!({
            "archivo_base64": STANDARD.encode(b"hola"),
            "archivo_nombre": "a.exe",
        });
        let error =
            validar_archivo_documento(extension_invalida.as_object().unwrap()).unwrap_err();
        assert_eq!(
            error.mensaje,
            "Solo se permiten archivos PDF, PNG, JPEG, WEBP o GIF"
        );

        let base64_invalido = json!({
            "archivo_base64": "@@@no-es-base64@@@",
            "archivo_mime": "application/pdf",
        });
        let error = validar_archivo_documento(base64_invalido.as_object().unwrap()).unwrap_err();
        assert!(error.mensaje.contains("base64"));

        let vacio_data_url = json!({
            "archivo_base64": "data:application/pdf;base64,",
            "archivo_nombre": "vacio.pdf",
        });
        let error =
            validar_archivo_documento(vacio_data_url.as_object().unwrap()).unwrap_err();
        assert_eq!(error.mensaje, "El archivo está vacío");

        let demasiado_grande = json!({
            "archivo_base64": STANDARD.encode(vec![7_u8; ARCHIVO_TAMANO_MAXIMO + 1]),
            "archivo_mime": "application/pdf",
        });
        let error =
            validar_archivo_documento(demasiado_grande.as_object().unwrap()).unwrap_err();
        assert!(error.mensaje.contains("10 MiB"));
    }

    #[test]
    fn archivo_local_guarda_lee_enriquece_y_elimina_blob() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let archivo = ArchivoDocumento {
            nombre: "escrito.pdf".to_string(),
            mime: "application/pdf".to_string(),
            contenido: b"%PDF-1.4".to_vec(),
        };
        guardar_archivo_local(&conexion, -1, -10, &archivo).unwrap();
        let meta = meta_archivo_documento(&conexion, -1, -10).unwrap();
        assert_eq!(meta.nombre, "escrito.pdf");
        assert_eq!(meta.mime, "application/pdf");
        assert_eq!(meta.tamano, 8);

        let respuesta = leer_archivo_documento_local(&conexion, &sesion, -10, -1).unwrap();
        assert_eq!(respuesta["id"], -1);
        assert_eq!(respuesta["fud_id"], -10);
        assert_eq!(respuesta["nombre"], "escrito.pdf");
        assert_eq!(respuesta["mime"], "application/pdf");
        assert_eq!(respuesta["tamano"], 8);
        assert_eq!(respuesta["previsualizable"], true);
        let decodificado =
            STANDARD.decode(respuesta["contenido_base64"].as_str().unwrap()).unwrap();
        assert_eq!(decodificado, b"%PDF-1.4");

        let error = leer_archivo_documento_local(&conexion, &sesion, -11, -1).unwrap_err();
        assert_eq!(error.mensaje, "Archivo no disponible en este equipo");

        let mut sin_permiso = sesion.clone();
        sin_permiso
            .permisos
            .retain(|permiso| permiso != "fud_documentos:leer");
        assert!(leer_archivo_documento_local(&conexion, &sin_permiso, -10, -1).is_err());

        let mut documento = json!({ "id": -1, "name": "escrito.pdf" });
        enriquecer_documento_archivo(Some(&conexion), &mut documento, -1, -10);
        assert_eq!(documento["tiene_archivo"], true);
        assert_eq!(documento["archivo_mime"], "application/pdf");
        assert_eq!(documento["archivo_tamano"], 8);
        assert_eq!(documento["previsualizable"], true);
        assert_eq!(documento["archivo_nombre"], "escrito.pdf");

        eliminar_archivo_local(&conexion, -1, -10).unwrap();
        assert!(meta_archivo_documento(&conexion, -1, -10).is_none());
        let error = leer_archivo_documento_local(&conexion, &sesion, -10, -1).unwrap_err();
        assert_eq!(error.mensaje, "Archivo no disponible en este equipo");

        let mut sin_blob = json!({ "id": 5 });
        enriquecer_documento_archivo(Some(&conexion), &mut sin_blob, 5, 10);
        assert_eq!(sin_blob["tiene_archivo"], false);
        assert_eq!(sin_blob["previsualizable"], false);
        assert!(sin_blob["archivo_mime"].is_null());
        assert!(sin_blob["archivo_tamano"].is_null());
        assert!(sin_blob["archivo_nombre"].is_null());

        let mut sin_conexion = json!({ "id": 6 });
        enriquecer_documento_archivo(None, &mut sin_conexion, 6, 10);
        assert_eq!(sin_conexion["tiene_archivo"], false);
        assert_eq!(sin_conexion["previsualizable"], false);
    }

    #[test]
    fn guardado_y_compensacion_local_de_archivo_online_sin_postgres() {
        let directorio = tempfile::tempdir().unwrap();
        let estado = EstadoApp {
            ruta_db: directorio.path().join("fud-archivo-online.sqlite"),
            base_url: std::sync::Mutex::new(String::new()),
            sesion: std::sync::Mutex::new(None),
            refresco: tokio::sync::Mutex::new(()),
            fud_db: tokio::sync::RwLock::new(None),
        };
        let archivo = ArchivoDocumento {
            nombre: "online.pdf".to_string(),
            mime: "application/pdf".to_string(),
            contenido: b"%PDF-1.4 online".to_vec(),
        };
        guardar_archivo_documento_online(&estado, 501, 77, &archivo).unwrap();
        {
            let conexion = abrir_local(&estado).unwrap();
            let meta = meta_archivo_documento(&conexion, 501, 77).unwrap();
            assert_eq!(meta.nombre, "online.pdf");
            assert_eq!(meta.mime, "application/pdf");
            assert_eq!(meta.tamano, archivo.contenido.len() as i64);
        }
        compensar_archivo_documento_local(&estado, 501, 77);
        {
            let conexion = abrir_local(&estado).unwrap();
            assert!(meta_archivo_documento(&conexion, 501, 77).is_none());
            let filas: i64 = conexion
                .query_row(
                    "SELECT count(*) FROM fud_documento_archivo WHERE documento_id = 501",
                    [],
                    |fila| fila.get(0),
                )
                .unwrap();
            assert_eq!(filas, 0);
        }
        let invalido = ArchivoDocumento {
            nombre: "vacio.pdf".to_string(),
            mime: "application/pdf".to_string(),
            contenido: Vec::new(),
        };
        let error = guardar_archivo_documento_online(&estado, 502, 77, &invalido).unwrap_err();
        assert!(error
            .mensaje
            .contains("No se pudo guardar el archivo del documento"));
        assert!(!error.sin_conexion);
        let conexion = abrir_local(&estado).unwrap();
        let filas: i64 = conexion
            .query_row(
                "SELECT count(*) FROM fud_documento_archivo WHERE documento_id = 502",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(filas, 0);
    }

    #[test]
    fn documento_offline_con_archivo_guarda_blob_y_encola_solo_metadatos() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let fud = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre_victima": "Ana" })),
        )
        .unwrap();
        let fud_id = fud["id"].as_i64().unwrap();
        let contenido = b"%PDF-1.4 demanda".to_vec();
        let b64 = STANDARD.encode(&contenido);
        let documento = crear_documento_offline(
            &conexion,
            &sesion,
            fud_id,
            Some(json!({
                "archivo_base64": b64,
                "archivo_mime": "application/pdf",
                "archivo_nombre": "demanda.pdf",
                "name": "malicioso.txt",
                "file_path": "/ruta/falsa.pdf",
                "comentario": "Adjunto"
            })),
        )
        .unwrap();
        let doc_id = documento["id"].as_i64().unwrap();
        assert!(doc_id < 0);
        assert_eq!(documento["name"], "demanda.pdf");
        assert_eq!(documento["nombre_doc"], "DOCUMENTO");
        assert_eq!(documento["comentario"], "Adjunto");
        let created_at = documento["created_at"].as_str().unwrap().to_string();
        assert!(!created_at.is_empty());
        assert!(chrono::DateTime::parse_from_rfc3339(&created_at).is_ok());
        let file_path = documento["file_path"].as_str().unwrap().to_string();
        assert!(file_path.starts_with("local://fud-doc/"));
        assert!(file_path.ends_with("/demanda.pdf"));
        assert!(!file_path.contains("falsa"));
        let cache = leer_cache_entidad_id(&conexion, "documento", doc_id)
            .unwrap()
            .unwrap();
        assert_eq!(cache["name"], "demanda.pdf");
        assert_eq!(cache["file_path"], file_path);
        assert_eq!(cache["created_at"], created_at);
        assert_eq!(documento["tiene_archivo"], true);
        assert_eq!(documento["archivo_mime"], "application/pdf");
        assert_eq!(documento["archivo_tamano"], contenido.len() as i64);
        assert_eq!(documento["previsualizable"], true);
        assert_eq!(documento["archivo_nombre"], "demanda.pdf");

        let (ruta, cuerpo): (String, String) = conexion
            .query_row(
                "SELECT ruta, cuerpo FROM fud_outbox
                 WHERE entidad = 'documento' AND metodo = 'POST'",
                [],
                |fila| Ok((fila.get(0)?, fila.get(1)?)),
            )
            .unwrap();
        assert_eq!(ruta, format!("/api/v1/fuds/{fud_id}/documentos"));
        let payload: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(payload.get("archivo_base64").is_none());
        assert!(payload.get("archivo_mime").is_none());
        assert!(payload.get("archivo_nombre").is_none());
        assert_eq!(payload["file_path"], file_path);
        assert_ne!(payload["file_path"], "/ruta/falsa.pdf");
        assert_eq!(payload["name"], "demanda.pdf");
        assert_ne!(payload["name"], "malicioso.txt");
        assert_eq!(payload["nombre_doc"], "DOCUMENTO");
        assert_eq!(payload["comentario"], "Adjunto");
        assert!(payload.get("created_at").is_none());
        assert!(!cuerpo.contains("created_at"));
        assert!(!cuerpo.contains(&b64));

        let listado = listar_documentos_fud_offline(&conexion, &sesion, fud_id).unwrap();
        assert_eq!(listado["total"], 1);
        let elemento = &listado["elementos"][0];
        assert_eq!(elemento["id"], doc_id);
        assert_eq!(elemento["tiene_archivo"], true);
        assert_eq!(elemento["previsualizable"], true);
        assert_eq!(elemento["archivo_mime"], "application/pdf");
        assert_eq!(elemento["archivo_tamano"], contenido.len() as i64);
        assert_eq!(elemento["archivo_nombre"], "demanda.pdf");
        assert_eq!(elemento["created_at"], created_at);

        let detalle = detalle_fud_offline(&conexion, &sesion, fud_id).unwrap();
        assert_eq!(detalle["documentos"][0]["tiene_archivo"], true);
        assert_eq!(detalle["documentos"][0]["previsualizable"], true);
        assert_eq!(detalle["documentos"][0]["created_at"], created_at);

        let archivo = leer_archivo_documento_local(&conexion, &sesion, fud_id, doc_id).unwrap();
        assert_eq!(archivo["id"], doc_id);
        assert_eq!(archivo["fud_id"], fud_id);
        assert_eq!(archivo["nombre"], "demanda.pdf");
        assert_eq!(
            STANDARD
                .decode(archivo["contenido_base64"].as_str().unwrap())
                .unwrap(),
            contenido
        );

        let borrado = eliminar_documento_offline(&conexion, &sesion, fud_id, doc_id).unwrap();
        assert_eq!(borrado["id"], doc_id);
        assert_eq!(borrado["tiene_archivo"], false);
        let filas: i64 = conexion
            .query_row(
                "SELECT count(*) FROM fud_documento_archivo WHERE documento_id = ?1",
                [doc_id],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(filas, 0);
        let error = leer_archivo_documento_local(&conexion, &sesion, fud_id, doc_id).unwrap_err();
        assert_eq!(error.mensaje, "Archivo no disponible en este equipo");

        let sin_file_path =
            crear_documento_offline(&conexion, &sesion, fud_id, Some(json!({ "name": "x" })))
                .unwrap_err();
        assert_eq!(
            sin_file_path.mensaje,
            "El campo file_path es obligatorio"
        );
    }

    #[test]
    fn listado_y_detalle_offline_completan_created_at_desde_cache() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let mut fud = Map::new();
        fud.insert("unico".into(), json!("00000040/2026"));
        fud.insert("status".into(), json!(true));
        guardar_cache(&conexion, "fud", 40, None, &fud).unwrap();
        let mut documento = Map::new();
        documento.insert("fud_id".into(), json!(40));
        documento.insert("name".into(), json!("legacy.pdf"));
        documento.insert("nombre_doc".into(), json!("DOCUMENTO"));
        documento.insert("file_path".into(), json!("local://fud-doc/40/legacy.pdf"));
        guardar_cache(&conexion, "documento", 41, Some(40), &documento).unwrap();
        conexion
            .execute(
                "UPDATE fud_cache SET actualizado_en = '2026-12-20 10:15:30'
                 WHERE entidad = 'documento' AND id = 41",
                [],
            )
            .unwrap();

        let listado = listar_documentos_fud_offline(&conexion, &sesion, 40).unwrap();
        assert_eq!(listado["total"], 1);
        let elemento = &listado["elementos"][0];
        assert_eq!(elemento["created_at"], "2026-12-20T10:15:30Z");
        assert!(chrono::DateTime::parse_from_rfc3339(
            elemento["created_at"].as_str().unwrap()
        )
        .is_ok());

        let detalle = detalle_fud_offline(&conexion, &sesion, 40).unwrap();
        assert_eq!(
            detalle["documentos"][0]["created_at"],
            "2026-12-20T10:15:30Z"
        );
    }

    #[test]
    fn cachear_documento_online_conserva_created_at() {
        let conexion = conexion_prueba();
        let documento = json!({
            "id": 500,
            "fud_id": 77,
            "name": "online.pdf",
            "nombre_doc": "DOCUMENTO",
            "file_path": "s3://bucket/online.pdf",
            "created_at": "2026-01-02T03:04:05Z"
        });
        cachear_documento_online(&conexion, &documento, Some(77)).unwrap();
        let cache = leer_cache_entidad_id(&conexion, "documento", 500)
            .unwrap()
            .unwrap();
        assert_eq!(cache["created_at"], "2026-01-02T03:04:05Z");
    }

    #[test]
    fn siguiente_expediente_disponible_toma_primer_faltante() {
        assert_eq!(siguiente_expediente_disponible(vec![]), 1);
        assert_eq!(siguiente_expediente_disponible(vec![1, 2, 3]), 4);
        assert_eq!(siguiente_expediente_disponible(vec![1, 3]), 2);
        assert_eq!(siguiente_expediente_disponible(vec![2, 3]), 4);
    }

    #[test]
    fn registro_exige_perfil_registro_o_administrador() {
        let mut sesion = sesion_prueba();
        sesion.roles = vec!["USUARIO".to_string()];
        assert!(sesion.exigir("registros:leer").is_ok());
        assert!(sesion.exigir_modulo_registro("registros:leer").is_err());

        sesion.roles.push("REGISTRO".to_string());
        assert!(sesion.exigir_modulo_registro("registros:leer").is_ok());
        assert!(sesion.exigir_modulo_registro("registros:crear").is_ok());
        assert!(sesion.exigir_modulo_registro("registros:editar").is_ok());

        let admin = sesion_admin_prueba();
        assert!(admin.exigir_modulo_registro("registros:leer").is_ok());
    }

    #[test]
    fn eliminar_fud_exige_administrador_aunque_tenga_permiso() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        assert!(sesion
            .permisos
            .iter()
            .any(|permiso| permiso == "fud:eliminar"));
        assert!(exigir_admin_eliminar_fud(&sesion).is_err());

        let fud = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre_victima": "Ana" })),
        )
        .unwrap();
        let id = fud["id"].as_i64().unwrap();
        let error = eliminar_fud_offline(&conexion, &sesion, id).unwrap_err();
        assert_eq!(error.mensaje, "Solo el administrador puede eliminar FUDs");
        assert!(!error.sin_conexion);
        assert_eq!(
            leer_cache_entidad_id(&conexion, "fud", id)
                .unwrap()
                .unwrap()["status"],
            true
        );
        let deletes: i64 = conexion
            .query_row(
                "SELECT count(*) FROM fud_outbox WHERE metodo = 'DELETE'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(deletes, 0);

        let admin = sesion_admin_prueba();
        assert!(exigir_admin_eliminar_fud(&admin).is_ok());
        let eliminado = eliminar_fud_offline(&conexion, &admin, id).unwrap();
        assert_eq!(eliminado["status"], false);
        let deletes: i64 = conexion
            .query_row(
                "SELECT count(*) FROM fud_outbox WHERE metodo = 'DELETE'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(deletes, 1);
    }

    #[test]
    fn sincronizacion_remapea_archivo_de_documento_offline() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let fud = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre_victima": "Ana" })),
        )
        .unwrap();
        let fud_id = fud["id"].as_i64().unwrap();
        let contenido = b"%PDF-1.4 sync".to_vec();
        let documento = crear_documento_offline(
            &conexion,
            &sesion,
            fud_id,
            Some(json!({
                "archivo_base64": STANDARD.encode(&contenido),
                "archivo_mime": "application/pdf",
                "archivo_nombre": "sinc.pdf"
            })),
        )
        .unwrap();
        let doc_id = documento["id"].as_i64().unwrap();
        let created_at = documento["created_at"].as_str().unwrap().to_string();
        assert!(!created_at.is_empty());

        let fila_fud = FilaOutbox {
            id: 1,
            metodo: "POST".into(),
            ruta: "/api/v1/fuds".into(),
            cuerpo: None,
            entidad: "fud".into(),
            temp_id: Some(fud_id),
        };
        aplicar_exito_sync(
            &conexion,
            &sesion,
            &fila_fud,
            &json!({
                "id": 100,
                "unico": "00000001/2026",
                "status": true
            }),
        )
        .unwrap();

        let fila_documento = FilaOutbox {
            id: 2,
            metodo: "POST".into(),
            ruta: format!("/api/v1/fuds/{fud_id}/documentos"),
            cuerpo: None,
            entidad: "documento".into(),
            temp_id: Some(doc_id),
        };
        aplicar_exito_sync(
            &conexion,
            &sesion,
            &fila_documento,
            &json!({
                "id": 300,
                "fud_id": 100,
                "name": "sinc.pdf",
                "file_path": "local://fud-doc/x/sinc.pdf"
            }),
        )
        .unwrap();

        let temporales: i64 = conexion
            .query_row(
                "SELECT count(*) FROM fud_documento_archivo
                 WHERE documento_id = ?1 OR fud_id = ?2",
                params![doc_id, fud_id],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(temporales, 0);
        let meta = meta_archivo_documento(&conexion, 300, 100).unwrap();
        assert_eq!(meta.nombre, "sinc.pdf");
        assert_eq!(meta.tamano, contenido.len() as i64);
        let archivo = leer_archivo_documento_local(&conexion, &sesion, 100, 300).unwrap();
        assert_eq!(
            STANDARD
                .decode(archivo["contenido_base64"].as_str().unwrap())
                .unwrap(),
            contenido
        );
        let listado = listar_documentos_fud_offline(&conexion, &sesion, 100).unwrap();
        assert_eq!(listado["total"], 1);
        assert_eq!(listado["elementos"][0]["id"], 300);
        assert_eq!(listado["elementos"][0]["tiene_archivo"], true);
        assert_eq!(listado["elementos"][0]["previsualizable"], true);
        assert_eq!(listado["elementos"][0]["archivo_mime"], "application/pdf");
        assert_eq!(
            listado["elementos"][0]["archivo_tamano"],
            contenido.len() as i64
        );
        assert_eq!(listado["elementos"][0]["archivo_nombre"], "sinc.pdf");
        assert_eq!(listado["elementos"][0]["created_at"], created_at);
        let detalle = detalle_fud_offline(&conexion, &sesion, 100).unwrap();
        assert_eq!(detalle["documentos"][0]["id"], 300);
        assert_eq!(detalle["documentos"][0]["tiene_archivo"], true);
        assert_eq!(detalle["documentos"][0]["previsualizable"], true);
        assert_eq!(detalle["documentos"][0]["archivo_nombre"], "sinc.pdf");
        assert_eq!(detalle["documentos"][0]["created_at"], created_at);
    }

    #[tokio::test]
    async fn atiende_archivo_documento_por_ruta_y_rechaza_metodo() {
        let directorio = tempfile::tempdir().unwrap();
        let ruta_db = directorio.path().join("fud-archivo.sqlite");
        let estado = EstadoApp {
            ruta_db,
            base_url: std::sync::Mutex::new(String::new()),
            sesion: std::sync::Mutex::new(None),
            refresco: tokio::sync::Mutex::new(()),
            fud_db: tokio::sync::RwLock::new(None),
        };
        let sesion = sesion_prueba();
        {
            let mut guardia = estado.sesion.lock().unwrap();
            *guardia = Some(sesion.clone());
        }
        let contenido = b"%PDF-1.4 ruta".to_vec();
        let (fud_id, doc_id) = {
            let conexion = abrir_local(&estado).unwrap();
            let fud = crear_fud_offline(
                &conexion,
                &sesion,
                Some(json!({ "nombre_victima": "Ana" })),
            )
            .unwrap();
            let fud_id = fud["id"].as_i64().unwrap();
            let documento = crear_documento_offline(
                &conexion,
                &sesion,
                fud_id,
                Some(json!({
                    "archivo_base64": STANDARD.encode(&contenido),
                    "archivo_mime": "application/pdf",
                    "archivo_nombre": "ruta.pdf",
                    "name": "malicioso.txt",
                    "file_path": "/ruta/falsa.pdf"
                })),
            )
            .unwrap();
            let doc_id = documento["id"].as_i64().unwrap();
            conexion.execute("DELETE FROM fud_outbox", []).unwrap();
            escribir_meta_fud(&conexion, "fuera_de_linea", "1").unwrap();
            (fud_id, doc_id)
        };

        let ruta = format!("/api/v1/fuds/{fud_id}/documentos/{doc_id}/archivo");
        let respuesta = atender(&estado, "GET", &ruta, None).await.unwrap();
        assert_eq!(respuesta["id"], doc_id);
        assert_eq!(respuesta["fud_id"], fud_id);
        assert_eq!(respuesta["nombre"], "ruta.pdf");
        assert_eq!(respuesta["mime"], "application/pdf");
        assert_eq!(respuesta["tamano"], contenido.len() as i64);
        assert_eq!(respuesta["previsualizable"], true);
        let decodificado =
            STANDARD.decode(respuesta["contenido_base64"].as_str().unwrap()).unwrap();
        assert_eq!(decodificado, contenido);

        let inexistente = atender(
            &estado,
            "GET",
            &format!("/api/v1/fuds/{fud_id}/documentos/-999/archivo"),
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(
            inexistente.mensaje,
            "Archivo no disponible en este equipo"
        );

        let metodo = atender(&estado, "DELETE", &ruta, None).await.unwrap_err();
        assert_eq!(
            metodo.mensaje,
            "Método no permitido para esta ruta"
        );
    }

    #[tokio::test]
    async fn fallback_offline_crea_lee_y_reporta_estado_sin_postgres() {
        let directorio = tempfile::tempdir().unwrap();
        let ruta_db = directorio.path().join("fud.sqlite");
        let estado = EstadoApp {
            ruta_db,
            base_url: std::sync::Mutex::new(String::new()),
            sesion: std::sync::Mutex::new(None),
            refresco: tokio::sync::Mutex::new(()),
            fud_db: tokio::sync::RwLock::new(None),
        };
        {
            let mut guardia = estado.sesion.lock().unwrap();
            *guardia = Some(sesion_prueba());
        }
        let config = ConfigFud {
            host: "127.0.0.1".to_string(),
            port: 1,
            database: "postgres".to_string(),
            usuario: "postgres".to_string(),
            password: String::new(),
            ssl_mode: "disable".to_string(),
            activo: true,
            s3_endpoint: String::new(),
            s3_bucket: String::new(),
            s3_access_key: String::new(),
            s3_secret_key: String::new(),
            s3_region: "us-east-1".to_string(),
            s3_path_style: true,
            s3_activo: false,
        };
        guardar_configuracion_local(&estado, &config).unwrap();

        let creado = atender(
            &estado,
            "POST",
            "/api/v1/fuds",
            Some(json!({ "nombre_victima": "Ana", "folioFUD": "F-1" })),
        )
        .await
        .unwrap();
        let id = creado["id"].as_i64().unwrap();
        assert!(id < 0);

        let listado = atender(&estado, "GET", "/api/v1/fuds?buscar=Ana", None)
            .await
            .unwrap();
        assert_eq!(listado["total"], 1);
        assert_eq!(listado["elementos"][0]["id"], id);

        let estado_sync = atender(&estado, "GET", "/api/v1/fud/sincronizacion", None)
            .await
            .unwrap();
        assert_eq!(estado_sync["configurada"], true);
        assert_eq!(estado_sync["fuera_de_linea"], true);
        assert_eq!(estado_sync["pendientes"], 1);
        assert_eq!(estado_sync["conflictos"], 0);
        assert!(estado_sync["ultimo_error"].is_string());

        let sincronizado = atender(&estado, "POST", "/api/v1/fud/sincronizar", None)
            .await
            .unwrap();
        assert_eq!(sincronizado["sincronizados"], 0);
        assert_eq!(sincronizado["pendientes"], 1);
        assert_eq!(sincronizado["fuera_de_linea"], true);

        let conflicto = atender(
            &estado,
            "POST",
            "/api/v1/asesores",
            Some(json!({ "nombre": "Juan" })),
        )
        .await
        .unwrap();
        assert_eq!(conflicto["id"], -1);
        let asesores = atender(&estado, "GET", "/api/v1/asesores?buscar=juan", None)
            .await
            .unwrap();
        assert_eq!(asesores["total"], 1);

        {
            let mut guardia = estado.sesion.lock().unwrap();
            let mut admin = sesion_prueba();
            admin.roles = vec!["ADMINISTRADOR".to_string()];
            *guardia = Some(admin);
        }
        let config = atender(&estado, "GET", "/api/v1/fud/configuracion", None)
            .await
            .unwrap();
        assert_eq!(config["conectado"], false);
        assert_eq!(config["activo"], true);
        assert_eq!(config["origen"], "ninguno");
    }

    fn ids_de_listado(valor: &Value) -> Vec<i64> {
        valor["elementos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|elemento| elemento["id"].as_i64().unwrap())
            .collect()
    }

    fn fecha(valor: &str) -> NaiveDate {
        NaiveDate::parse_from_str(valor, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn interpreta_filtros_avanzados_y_rechaza_parametros_invalidos() {
        let ruta = interpretar_ruta(
            "/api/v1/fuds?buscar=Ana&status=1&year=2026&sexo_victima=Mujer&municipio_hechos=Toluca\
             &tipovictima=2&delito=robo&asesor=Laura&fecha_desde=2026-01-01&fecha_hasta=2026-12-31\
             &con_documentos=true&con_asesor=false&edad_min=18&edad_max=65&pagina=2&tamano=10",
        )
        .unwrap();
        match ruta {
            RutaFud::Fuds(filtro) => {
                assert_eq!(filtro.buscar.as_deref(), Some("Ana"));
                assert_eq!(filtro.status, Some(true));
                assert_eq!(filtro.year, Some(2026));
                assert_eq!(filtro.sexo_victima.as_deref(), Some("Mujer"));
                assert_eq!(filtro.municipio_hechos.as_deref(), Some("Toluca"));
                assert_eq!(filtro.tipovictima.as_deref(), Some("2"));
                assert_eq!(filtro.delito.as_deref(), Some("robo"));
                assert_eq!(filtro.asesor.as_deref(), Some("Laura"));
                assert_eq!(filtro.fecha_desde, Some(fecha("2026-01-01")));
                assert_eq!(filtro.fecha_hasta, Some(fecha("2026-12-31")));
                assert_eq!(filtro.con_documentos, Some(true));
                assert_eq!(filtro.con_asesor, Some(false));
                assert_eq!(filtro.edad_min, Some(18));
                assert_eq!(filtro.edad_max, Some(65));
                assert_eq!(filtro.pagina, Some(2));
                assert_eq!(filtro.tamano, Some(10));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }

        let ruta = interpretar_ruta("/api/v1/fuds?edad_min=%20%2B0%20&edad_max=150").unwrap();
        match ruta {
            RutaFud::Fuds(filtro) => {
                assert_eq!(filtro.edad_min, Some(0));
                assert_eq!(filtro.edad_max, Some(150));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }

        let ruta = interpretar_ruta(
            "/api/v1/designaciones?buscar=Ana&status=true&fud_id=9&asunto=ra&asesor=Laura\
             &fecha_desde=2026-02-01&fecha_hasta=2026-02-28&enviado=1",
        )
        .unwrap();
        match ruta {
            RutaFud::Designaciones(filtro) => {
                assert_eq!(filtro.buscar.as_deref(), Some("Ana"));
                assert_eq!(filtro.status, Some(true));
                assert_eq!(filtro.fud_id, Some(9));
                assert_eq!(filtro.asunto.as_deref(), Some("RA"));
                assert_eq!(filtro.asesor.as_deref(), Some("Laura"));
                assert_eq!(filtro.fecha_desde, Some(fecha("2026-02-01")));
                assert_eq!(filtro.fecha_hasta, Some(fecha("2026-02-28")));
                assert_eq!(filtro.enviado, Some(true));
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }

        for (consulta, esperado) in [
            ("hombre", SexoAsesorFiltro::Verdadero),
            ("mujer", SexoAsesorFiltro::Falso),
            ("sin_definir", SexoAsesorFiltro::Nulo),
            ("true", SexoAsesorFiltro::Verdadero),
            ("FALSE", SexoAsesorFiltro::Falso),
        ] {
            let ruta = interpretar_ruta(&format!(
                "/api/v1/asesores?buscar=Lau&status=false&sexo={consulta}&con_designaciones=true"
            ))
            .unwrap();
            match ruta {
                RutaFud::Asesores(filtro) => {
                    assert_eq!(filtro.buscar.as_deref(), Some("Lau"));
                    assert_eq!(filtro.status, Some(false));
                    assert_eq!(filtro.sexo, Some(esperado));
                    assert_eq!(filtro.con_designaciones, Some(true));
                }
                otra => panic!("ruta inesperada: {otra:?}"),
            }
        }

        let vacio = interpretar_ruta(
            "/api/v1/fuds?sexo_victima=&municipio_hechos=&tipovictima=&delito=&asesor=\
             &fecha_desde=&fecha_hasta=&con_documentos=&con_asesor=&edad_min=&edad_max=",
        )
        .unwrap();
        match vacio {
            RutaFud::Fuds(filtro) => {
                assert!(filtro.sexo_victima.is_none());
                assert!(filtro.municipio_hechos.is_none());
                assert!(filtro.tipovictima.is_none());
                assert!(filtro.delito.is_none());
                assert!(filtro.asesor.is_none());
                assert!(filtro.fecha_desde.is_none());
                assert!(filtro.fecha_hasta.is_none());
                assert!(filtro.con_documentos.is_none());
                assert!(filtro.con_asesor.is_none());
                assert!(filtro.edad_min.is_none());
                assert!(filtro.edad_max.is_none());
            }
            otra => panic!("ruta inesperada: {otra:?}"),
        }

        let error = interpretar_ruta("/api/v1/fuds?edad_min=151").unwrap_err();
        assert_eq!(
            error.mensaje,
            "edad_min debe ser un número entero entre 0 y 150"
        );
        let error = interpretar_ruta("/api/v1/fuds?edad_max=texto").unwrap_err();
        assert_eq!(
            error.mensaje,
            "edad_max debe ser un número entero entre 0 y 150"
        );
        let error = interpretar_ruta("/api/v1/fuds?edad_min=-1").unwrap_err();
        assert_eq!(
            error.mensaje,
            "edad_min debe ser un número entero entre 0 y 150"
        );
        let error = interpretar_ruta("/api/v1/fuds?edad_min=1.5").unwrap_err();
        assert_eq!(
            error.mensaje,
            "edad_min debe ser un número entero entre 0 y 150"
        );
        let error = interpretar_ruta("/api/v1/fuds?edad_min=50&edad_max=20").unwrap_err();
        assert_eq!(
            error.mensaje,
            "La edad mínima no puede ser mayor que la edad máxima"
        );

        let error = interpretar_ruta("/api/v1/fuds?fecha_desde=2026-02-30").unwrap_err();
        assert!(error.mensaje.contains("fecha_desde"));
        for ruta in [
            "/api/v1/fuds?fecha_hasta=31-12-2026",
            "/api/v1/fuds?fecha_desde=2026-13-01",
            "/api/v1/designaciones?fecha_desde=invalida",
            "/api/v1/designaciones?fecha_hasta=2026-02-29",
            "/api/v1/fuds?con_documentos=quizas",
            "/api/v1/fuds?con_asesor=2",
            "/api/v1/designaciones?enviado=no",
            "/api/v1/asesores?con_designaciones=si",
            "/api/v1/asesores?sexo=otro",
            "/api/v1/designaciones?asunto=XX",
        ] {
            assert!(interpretar_ruta(ruta).is_err(), "debió rechazar {ruta}");
        }
    }

    fn preparar_cache_filtros_avanzados() -> Connection {
        let conexion = conexion_prueba();
        let fuds = [
            (
                101_i64,
                json!({
                    "unico": "00000101/2026",
                    "folioFUD": "F-101",
                    "year": 2026,
                    "status": true,
                    "nombre_victima": "Ana",
                    "apellido1_victima": "López",
                    "sexo_victima": "Mujer",
                    "municipio_hechos": "Toluca",
                    "tipovictima": "2",
                    "delito_insti": "Robo con violencia",
                    "fecha": "2026-01-15",
                    "usuario_nombre": "Operador"
                }),
            ),
            (
                102_i64,
                json!({
                    "unico": "00000102/2026",
                    "year": 2026,
                    "status": true,
                    "nombre_victima": "Ana Luisa",
                    "sexo_victima": "Hombre",
                    "municipio_hechos": "Puebla",
                    "tipovictima": "1",
                    "delito_proceso_pj": "Robo de identidad",
                    "fecha": "2026-02-10T08:30:00Z"
                }),
            ),
            (
                103_i64,
                json!({
                    "unico": "00000103/2026",
                    "year": 2026,
                    "status": true,
                    "nombre_victima": "Ana María",
                    "sexo_victima": "Mujer",
                    "tipovictima": "3",
                    "delito_insti": "Desaparición",
                    "fecha": "2026-03-05"
                }),
            ),
        ];
        for (id, valor) in fuds {
            guardar_cache(
                &conexion,
                "fud",
                id,
                None,
                valor.as_object().unwrap(),
            )
            .unwrap();
        }
        let asesores = [
            (
                51_i64,
                json!({ "tempid": 1, "nombre": "Laura Méndez", "status": 1, "sexo": true }),
            ),
            (
                52_i64,
                json!({ "tempid": 2, "nombre": "Carlos Ruiz", "status": 1, "sexo": false }),
            ),
            (
                53_i64,
                json!({ "tempid": 3, "nombre": "Pedro Sin Sexo", "status": 1, "sexo": null }),
            ),
        ];
        for (id, valor) in asesores {
            guardar_cache(
                &conexion,
                "asesor",
                id,
                None,
                valor.as_object().unwrap(),
            )
            .unwrap();
        }
        let designaciones = [
            (
                11_i64,
                Some(101_i64),
                json!({
                    "fud_id": 101,
                    "asesor_id": 1,
                    "status": true,
                    "asunto": "AA",
                    "fecha": "2026-01-16",
                    "enviado": true,
                    "servidor_publico_asignado": "Laura Méndez",
                    "victima": "Ana López"
                }),
            ),
            (
                12_i64,
                Some(102_i64),
                json!({
                    "fud_id": 102,
                    "asesor_id": 2,
                    "status": true,
                    "asunto": "RA",
                    "fecha": "2026-02-11",
                    "enviado": false,
                    "servidor_publico_asignado": "Carlos Ruiz",
                    "victima": "Ana Luisa"
                }),
            ),
            (
                13_i64,
                Some(103_i64),
                json!({
                    "fud_id": 103,
                    "asesor_id": 3,
                    "status": false,
                    "asunto": "AA",
                    "fecha": "2026-03-06",
                    "enviado": false,
                    "servidor_publico_asignado": "Pedro Sin Sexo",
                    "victima": "Ana María"
                }),
            ),
        ];
        for (id, padre, valor) in designaciones {
            guardar_cache(
                &conexion,
                "designacion",
                id,
                padre,
                valor.as_object().unwrap(),
            )
            .unwrap();
        }
        guardar_cache(
            &conexion,
            "documento",
            201,
            Some(101),
            json!({ "fud_id": 101, "name": "a.pdf" })
                .as_object()
                .unwrap(),
        )
        .unwrap();
        conexion
    }

    #[test]
    fn filtros_offline_avanzados_de_fuds() {
        let conexion = preparar_cache_filtros_avanzados();
        let sesion = sesion_prueba();

        let listar = |filtro: FiltroLista| {
            listar_fuds_offline(&conexion, &sesion, &filtro).unwrap()
        };

        let por_sexo = listar(FiltroLista {
            sexo_victima: Some("mujer".to_string()),
            ..Default::default()
        });
        assert_eq!(por_sexo["total"], 2);
        assert_eq!(ids_de_listado(&por_sexo), vec![103, 101]);

        let por_municipio = listar(FiltroLista {
            municipio_hechos: Some("TOL".to_string()),
            ..Default::default()
        });
        assert_eq!(por_municipio["total"], 1);
        assert_eq!(ids_de_listado(&por_municipio), vec![101]);

        let por_tipo = listar(FiltroLista {
            tipovictima: Some("2".to_string()),
            ..Default::default()
        });
        assert_eq!(por_tipo["total"], 1);
        assert_eq!(ids_de_listado(&por_tipo), vec![101]);

        let por_delito = listar(FiltroLista {
            delito: Some("robo".to_string()),
            ..Default::default()
        });
        assert_eq!(por_delito["total"], 2);
        assert_eq!(ids_de_listado(&por_delito), vec![102, 101]);

        let por_asesor = listar(FiltroLista {
            asesor: Some("laura".to_string()),
            ..Default::default()
        });
        assert_eq!(por_asesor["total"], 1);
        assert_eq!(ids_de_listado(&por_asesor), vec![101]);

        let asesor_inactivo = listar(FiltroLista {
            asesor: Some("pedro".to_string()),
            ..Default::default()
        });
        assert_eq!(asesor_inactivo["total"], 0);

        let por_fecha = listar(FiltroLista {
            fecha_desde: Some(fecha("2026-02-10")),
            fecha_hasta: Some(fecha("2026-02-10")),
            ..Default::default()
        });
        assert_eq!(por_fecha["total"], 1);
        assert_eq!(ids_de_listado(&por_fecha), vec![102]);

        let rango_fechas = listar(FiltroLista {
            fecha_desde: Some(fecha("2026-01-15")),
            fecha_hasta: Some(fecha("2026-02-10")),
            ..Default::default()
        });
        assert_eq!(rango_fechas["total"], 2);
        assert_eq!(ids_de_listado(&rango_fechas), vec![102, 101]);

        let con_documentos = listar(FiltroLista {
            con_documentos: Some(true),
            ..Default::default()
        });
        assert_eq!(con_documentos["total"], 1);
        assert_eq!(ids_de_listado(&con_documentos), vec![101]);

        let sin_documentos = listar(FiltroLista {
            con_documentos: Some(false),
            ..Default::default()
        });
        assert_eq!(sin_documentos["total"], 2);
        assert_eq!(ids_de_listado(&sin_documentos), vec![103, 102]);

        let con_asesor = listar(FiltroLista {
            con_asesor: Some(true),
            ..Default::default()
        });
        assert_eq!(con_asesor["total"], 2);
        assert_eq!(ids_de_listado(&con_asesor), vec![102, 101]);

        let sin_asesor = listar(FiltroLista {
            con_asesor: Some(false),
            ..Default::default()
        });
        assert_eq!(sin_asesor["total"], 1);
        assert_eq!(ids_de_listado(&sin_asesor), vec![103]);

        let combinado = listar(FiltroLista {
            buscar: Some("ana".to_string()),
            status: Some(true),
            year: Some(2026),
            sexo_victima: Some("Mujer".to_string()),
            municipio_hechos: Some("tol".to_string()),
            tipovictima: Some("2".to_string()),
            delito: Some("robo".to_string()),
            asesor: Some("laura".to_string()),
            fecha_desde: Some(fecha("2026-01-01")),
            fecha_hasta: Some(fecha("2026-01-31")),
            con_documentos: Some(true),
            con_asesor: Some(true),
            ..Default::default()
        });
        assert_eq!(combinado["total"], 1);
        assert_eq!(ids_de_listado(&combinado), vec![101]);
        assert_eq!(combinado["elementos"][0]["asesor_actual"], "Laura Méndez");
        assert_eq!(combinado["elementos"][0]["total_documentos"], 1);

        let pagina_1 = listar(FiltroLista {
            buscar: Some("ana".to_string()),
            sexo_victima: Some("mujer".to_string()),
            pagina: Some(1),
            tamano: Some(1),
            ..Default::default()
        });
        assert_eq!(pagina_1["total"], 2);
        assert_eq!(ids_de_listado(&pagina_1), vec![103]);
        let pagina_2 = listar(FiltroLista {
            buscar: Some("ana".to_string()),
            sexo_victima: Some("mujer".to_string()),
            pagina: Some(2),
            tamano: Some(1),
            ..Default::default()
        });
        assert_eq!(pagina_2["total"], 2);
        assert_eq!(ids_de_listado(&pagina_2), vec![101]);
    }

    #[test]
    fn filtros_offline_por_rango_de_edades() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let fuds = [
            (201_i64, json!({ "unico": "00000201/2026", "year": 2026, "status": true, "nombre_victima": "Ana Joven", "edad_victima": "18" })),
            (202_i64, json!({ "unico": "00000202/2026", "year": 2026, "status": true, "nombre_victima": "Ana Adulta", "edad_victima": 25 })),
            (203_i64, json!({ "unico": "00000203/2026", "year": 2026, "status": true, "nombre_victima": "Ana Treinta", "edad_victima": " 30 " })),
            (204_i64, json!({ "unico": "00000204/2026", "year": 2026, "status": true, "nombre_victima": "Ana Fuera", "edad_victima": "151" })),
            (205_i64, json!({ "unico": "00000205/2026", "year": 2026, "status": true, "nombre_victima": "Ana Vacia", "edad_victima": "" })),
            (206_i64, json!({ "unico": "00000206/2026", "year": 2026, "status": true, "nombre_victima": "Ana Texto", "edad_victima": "treinta" })),
            (207_i64, json!({ "unico": "00000207/2026", "year": 2026, "status": true, "nombre_victima": "Ana Sin Dato" })),
            (208_i64, json!({ "unico": "00000208/2026", "year": 2026, "status": true, "nombre_victima": "Ana Cero", "edad_victima": 0 })),
            (209_i64, json!({ "unico": "00000209/2026", "year": 2026, "status": false, "nombre_victima": "Ana Mayor", "edad_victima": "150" })),
        ];
        for (id, valor) in fuds {
            guardar_cache(
                &conexion,
                "fud",
                id,
                None,
                valor.as_object().unwrap(),
            )
            .unwrap();
        }
        let listar = |filtro: FiltroLista| {
            listar_fuds_offline(&conexion, &sesion, &filtro).unwrap()
        };

        let todos = listar(FiltroLista::default());
        assert_eq!(todos["total"], 9);

        let rango = listar(FiltroLista {
            edad_min: Some(18),
            edad_max: Some(30),
            ..Default::default()
        });
        assert_eq!(rango["total"], 3);
        assert_eq!(ids_de_listado(&rango), vec![203, 202, 201]);

        let solo_min = listar(FiltroLista {
            edad_min: Some(30),
            ..Default::default()
        });
        assert_eq!(solo_min["total"], 2);
        assert_eq!(ids_de_listado(&solo_min), vec![209, 203]);

        let solo_max = listar(FiltroLista {
            edad_max: Some(25),
            ..Default::default()
        });
        assert_eq!(solo_max["total"], 3);
        assert_eq!(ids_de_listado(&solo_max), vec![208, 202, 201]);

        let cero = listar(FiltroLista {
            edad_min: Some(0),
            edad_max: Some(0),
            ..Default::default()
        });
        assert_eq!(cero["total"], 1);
        assert_eq!(ids_de_listado(&cero), vec![208]);

        let maximo = listar(FiltroLista {
            edad_min: Some(150),
            ..Default::default()
        });
        assert_eq!(maximo["total"], 1);
        assert_eq!(ids_de_listado(&maximo), vec![209]);

        let combinado = listar(FiltroLista {
            buscar: Some("ana".to_string()),
            status: Some(true),
            year: Some(2026),
            edad_min: Some(18),
            edad_max: Some(25),
            ..Default::default()
        });
        assert_eq!(combinado["total"], 2);
        assert_eq!(ids_de_listado(&combinado), vec![202, 201]);

        let pagina_1 = listar(FiltroLista {
            edad_min: Some(18),
            edad_max: Some(30),
            pagina: Some(1),
            tamano: Some(2),
            ..Default::default()
        });
        assert_eq!(pagina_1["total"], 3);
        assert_eq!(ids_de_listado(&pagina_1), vec![203, 202]);
        let pagina_2 = listar(FiltroLista {
            edad_min: Some(18),
            edad_max: Some(30),
            pagina: Some(2),
            tamano: Some(2),
            ..Default::default()
        });
        assert_eq!(pagina_2["total"], 3);
        assert_eq!(ids_de_listado(&pagina_2), vec![201]);
    }

    #[test]
    fn filtros_offline_avanzados_de_designaciones() {
        let conexion = preparar_cache_filtros_avanzados();
        let sesion = sesion_prueba();
        let listar = |filtro: FiltroLista| {
            listar_designaciones_offline(&conexion, &sesion, &filtro).unwrap()
        };

        let por_asunto = listar(FiltroLista {
            asunto: Some("AA".to_string()),
            ..Default::default()
        });
        assert_eq!(por_asunto["total"], 2);
        assert_eq!(ids_de_listado(&por_asunto), vec![13, 11]);

        let asunto_activo = listar(FiltroLista {
            asunto: Some("AA".to_string()),
            status: Some(true),
            ..Default::default()
        });
        assert_eq!(asunto_activo["total"], 1);
        assert_eq!(ids_de_listado(&asunto_activo), vec![11]);

        let por_asesor = listar(FiltroLista {
            asesor: Some("laura".to_string()),
            ..Default::default()
        });
        assert_eq!(por_asesor["total"], 1);
        assert_eq!(ids_de_listado(&por_asesor), vec![11]);
        assert_eq!(por_asesor["elementos"][0]["asesor_nombre"], "Laura Méndez");

        let por_asesor_pedro = listar(FiltroLista {
            asesor: Some("pedro".to_string()),
            ..Default::default()
        });
        assert_eq!(por_asesor_pedro["total"], 1);
        assert_eq!(ids_de_listado(&por_asesor_pedro), vec![13]);

        let por_fecha = listar(FiltroLista {
            fecha_desde: Some(fecha("2026-02-01")),
            fecha_hasta: Some(fecha("2026-02-28")),
            ..Default::default()
        });
        assert_eq!(por_fecha["total"], 1);
        assert_eq!(ids_de_listado(&por_fecha), vec![12]);

        let enviados = listar(FiltroLista {
            enviado: Some(true),
            ..Default::default()
        });
        assert_eq!(enviados["total"], 1);
        assert_eq!(ids_de_listado(&enviados), vec![11]);

        let no_enviados = listar(FiltroLista {
            enviado: Some(false),
            ..Default::default()
        });
        assert_eq!(no_enviados["total"], 2);
        assert_eq!(ids_de_listado(&no_enviados), vec![13, 12]);

        let combinado = listar(FiltroLista {
            asunto: Some("AA".to_string()),
            asesor: Some("pedro".to_string()),
            fecha_desde: Some(fecha("2026-03-01")),
            fecha_hasta: Some(fecha("2026-03-31")),
            enviado: Some(false),
            status: Some(false),
            ..Default::default()
        });
        assert_eq!(combinado["total"], 1);
        assert_eq!(ids_de_listado(&combinado), vec![13]);

        let paginado = listar(FiltroLista {
            enviado: Some(false),
            pagina: Some(1),
            tamano: Some(1),
            ..Default::default()
        });
        assert_eq!(paginado["total"], 2);
        assert_eq!(ids_de_listado(&paginado), vec![13]);
    }

    #[test]
    fn filtros_offline_avanzados_de_asesores() {
        let conexion = preparar_cache_filtros_avanzados();
        let sesion = sesion_prueba();
        let listar = |filtro: FiltroLista| {
            listar_asesores_offline(&conexion, &sesion, &filtro).unwrap()
        };

        let hombres = listar(FiltroLista {
            sexo: Some(SexoAsesorFiltro::Verdadero),
            ..Default::default()
        });
        assert_eq!(hombres["total"], 1);
        assert_eq!(ids_de_listado(&hombres), vec![51]);

        let mujeres = listar(FiltroLista {
            sexo: Some(SexoAsesorFiltro::Falso),
            ..Default::default()
        });
        assert_eq!(mujeres["total"], 1);
        assert_eq!(ids_de_listado(&mujeres), vec![52]);

        let sin_definir = listar(FiltroLista {
            sexo: Some(SexoAsesorFiltro::Nulo),
            ..Default::default()
        });
        assert_eq!(sin_definir["total"], 1);
        assert_eq!(ids_de_listado(&sin_definir), vec![53]);

        let con_designaciones = listar(FiltroLista {
            con_designaciones: Some(true),
            ..Default::default()
        });
        assert_eq!(con_designaciones["total"], 2);
        assert_eq!(ids_de_listado(&con_designaciones), vec![52, 51]);

        let sin_designaciones = listar(FiltroLista {
            con_designaciones: Some(false),
            ..Default::default()
        });
        assert_eq!(sin_designaciones["total"], 1);
        assert_eq!(ids_de_listado(&sin_designaciones), vec![53]);

        let combinado = listar(FiltroLista {
            buscar: Some("laura".to_string()),
            status: Some(true),
            sexo: Some(SexoAsesorFiltro::Verdadero),
            con_designaciones: Some(true),
            ..Default::default()
        });
        assert_eq!(combinado["total"], 1);
        assert_eq!(ids_de_listado(&combinado), vec![51]);

        let paginado = listar(FiltroLista {
            con_designaciones: Some(true),
            pagina: Some(1),
            tamano: Some(1),
            ..Default::default()
        });
        assert_eq!(paginado["total"], 2);
        assert_eq!(ids_de_listado(&paginado), vec![52]);
    }

    fn fud_pdf_prueba() -> Map<String, Value> {
        let valor = serde_json::from_str::<Value>(r#"{
            "id": 15,
            "unico": "00000001/2026",
            "fecha": "2026-01-15",
            "solicitante": 1,
            "parentesco": "Hija",
            "cargo": "Abogada",
            "dependencia": "CEEAVIPUE",
            "nombre_solicitante": "Ana \"A\" <x>",
            "apellido1_solicitante": "Pérez",
            "apellido2_solicitante": "Gómez",
            "correo_solicitante": "ana@example.mx",
            "movil_solicitante": "5512345678",
            "fijo_solicitante": "5555555555",
            "otro_solicitante": "Ninguno",
            "tipovictima": 1,
            "nomvictimadir_victima": "Directa",
            "parentesco_victima": "Tía",
            "especifique_victima": "Familiar",
            "nombre_victima": "María",
            "apellido1_victima": "López",
            "apellido2_victima": "Ruiz",
            "nacimiento_victima": "1990-05-20",
            "edad_victima": "35",
            "sexo_victima": "Mujer",
            "estadocivil_victima": "Soltero",
            "curp_victima": "LORU900520MDFPZR01",
            "rfc_victima": "LORU900520AB1",
            "pais_victima": "México",
            "entidad_victima": "Ciudad de México",
            "municipio_victima": "Coyoacán",
            "poblacion_victima": "Villa Coyoacán",
            "calle_domi": "Calle Falsa",
            "numInt_domi": "2",
            "numExt_domi": "10",
            "colonia_domi": "Centro",
            "municipio_domi": "Cuauhtémoc",
            "entidad_domi": "Ciudad de México",
            "cp_domi": "06000",
            "tiempo_domi": "5 años",
            "obs_domi": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "fijo_victima": "5551234567",
            "movil_victima": "5511111111",
            "fecha_hechos": "2026-01-10",
            "calle_hechos": "Avenida Siempre Viva",
            "numInt_hechos": "3",
            "numExt_hechos": "742",
            "colonia_hechos": "Springfield",
            "municipio_hechos": "Tlalpan",
            "entidad_hechos": "Ciudad de México",
            "cp_hechos": "14000",
            "relato_hechos": "Relato breve de los hechos.",
            "fisico_dano": {
                "opcDesc": "Contusión en brazo",
                "opcFisico": true,
                "opc1": true
            },
            "psico_dano": {
                "opcDesc": "Estrés",
                "opcPsicologico": 1
            },
            "sexual_dano": {
                "opcDesc": "",
                "opcSexual": "0"
            },
            "econo_dano": {"opcDesc": "Sin ingresos", "opcEconomico": "1"},
            "patri_dano": {"opcDesc": "", "opcPatrimonial": false},
            "otro_dano": {"opcDesc": "", "opcOtro": "0"},
            "carpeta_insti": "FDS/2026/001",
            "ministeriopublico_insti": "FGJ CDMX",
            "delito_insti": "Lesiones",
            "adscripcion_insti": "Coordinación",
            "competencia_insti": "Fiscalía",
            "fecha_insti": "2026-01-11",
            "investigacion_insti": "Inicial",
            "estinvestigacion_insti": "CDMX",
            "oficio_insti": "OF-001",
            "estatus_insti": "Activo",
            "tipo_proceso_pj": "Causa Penal",
            "delito_proceso_pj": "Amenazas",
            "juez_pj": "Juez Uno",
            "adscripcion_proceso_pj": "Juzgado Dos",
            "competencia_pj": "Penal",
            "proceso_pj": "Juicio",
            "oficio_pj": "OF-PJ-1",
            "entidad_competencia_pj": "CDMX",
            "estado_gestion_pj": "En trámite",
            "fecha_oficio_pj": "2026-01-12",
            "procedimiento_dh": "Recomendación",
            "autoridad_responsable_dh": "CNDH",
            "adscripcion_dh": "Visitaduría",
            "solicitante_dh": "Quejosa",
            "organismo_solicitante_dh": "Organismo local",
            "competencia_dh": "Federal",
            "expediente_dh": "DH-001",
            "oficio_dh": "OF-DH-1",
            "fecha_competencia_dh": "2026-01-13",
            "tipo_resolucion_dh": "Recomendación",
            "estado_gestion_dh": "Concluido",
            "agresor": {
                "tiporelacion": "Ex pareja",
                "ConoceAgresor": "si",
                "Nombre": "Pedro",
                "Apellido1": "Sánchez",
                "Apellido2": "Díaz",
                "Apodo": "El Pepe",
                "Domcasa": "No",
                "Pareja": "si",
                "Sexo": "H",
                "FechaNacimiento": "1985-02-02",
                "Edad": "41",
                "EstadoCivil": "Casado",
                "Idioma": "Español",
                "Religion": "Ninguna",
                "PaisOrigen": "México",
                "Estado": "CDMX",
                "LenguaIndigena": "No",
                "Especifique": "N/A",
                "DomCalle": "Calle Agresor",
                "DomNumExterior": "5",
                "DomNumInterior": "A",
                "DomColonia": "Norte",
                "DomMunicipio": "Azcapotzalco",
                "DomFederativa": "CDMX",
                "DomCP": "02000",
                "TelFijo": "5550000000",
                "TelMovil": "5510000000",
                "DomTiempo": "1 año",
                "DomObservaciones": "Portón azul",
                "DomTrabajo": "Taxista",
                "DomEscolaridad": "Preparatoria",
                "DomServicioMedico": "IMSS",
                "DomDescripcion": "Estatura media",
                "DomLeer": "si",
                "DomEscribir": "No"
            },
            "grupos": {
                "identificacion": 0,
                "NombreTutor": "Tutora",
                "Direccion": "Calle Tutor 1",
                "Tel": "5551112222",
                "ViolenciaMujer": 1,
                "Especifique": "Violencia económica",
                "PersonaMayor": 0,
                "NombreFamiliarMaryo": "",
                "TelefonoMayor": "",
                "DireccionMayor": "",
                "PersonaMigrante": 0,
                "PaisOrigenMigrante": "Honduras",
                "PaisDestinoMigrante": "México",
                "IdiomaMigrante": "Español",
                "HablaEspMigrante": 1,
                "Personavulnerables": 0,
                "Dependientevulnerables": "Ninguno",
                "Especificarvulnerables": 0,
                "Nivelvulnerables": "Alta",
                "PersonaIndigena": 0,
                "LenguaIndigena": "Náhuatl",
                "PersonaRefugiada": 0,
                "EspesifiqueRefugiada": "",
                "OrigenRefugiada": "",
                "ReceptorRefugiada": "",
                "Defensor": 1,
                "PerteneceDefensor": 1,
                "EspecifiqueDefensor": "CNDH",
                "Periodista": 0,
                "NombrePeriodista": "",
                "TipoPeriodista": "",
                "Calle": 0,
                "EspecifiqueCalle": "",
                "Libertad": 0,
                "EspecifiqueLibertad": "",
                "Vulnerabilidad": 1,
                "EspecifiqueVulnerabilidad": "Por dependencia",
                "vulnerable": 1,
                "pqvulnerable": "Depende del agresor"
            },
            "familia": {
                "familia": [
                    {"nom": "Luis", "par": "Padre", "edad": "50", "esco": "Licenciatura", "ocup": "Empleado", "expe": "EXP-1"},
                    {"nom": "Ana", "par": "Madre", "edad": "48", "esco": "Bachillerato", "ocup": "Hogar", "expe": "EXP-2"}
                ],
                "obserb": "Sin observaciones"
            },
            "redescontex": {
                "RedesDeApoyo": [
                    {"nom": "Juan", "rela": "Amigo", "telef": "555", "dir": "Calle 1", "tipo": "Emocional", "ref": "Semanal"}
                ],
                "obsgene": "Red amplia"
            },
            "contexto": {
                "opc1": "No",
                "opc2": "Si",
                "opc3": "Oficina central",
                "opc4": "No",
                "opc5": "Comparten negocio",
                "opc6": "Detalle adicional",
                "IngresosMensuales": [
                    {"fuente": "Sueldo", "fuente_cantidad": "5000.50", "fuente_obs": "Quincenal"},
                    {"fuente": "Renta", "fuente_cantidad": "1500", "fuente_obs": ""},
                    {"fuente": "Otro", "fuente_cantidad": "no numérico", "fuente_obs": "x"}
                ],
                "EgresosMensuales": [
                    {"fuente": "Servicios médicos", "fuente_cantidad": "500", "fuente_obs": "Medicinas"},
                    {"fuente": "Casa", "fuente_cantidad": "1000", "fuente_obs": ""},
                    {"fuente": "Luz", "fuente_cantidad": "250.25", "fuente_obs": "Bimestral"}
                ],
                "ConsumoSemanal": {"Leche": "2", "Café": "3", "Frutas": "5"},
                "cantiComidas": "3",
                "obserb": "Apoyo familiar",
                "ContextoVivienda": {
                    "tipo": "Casa Sola",
                    "tipoobs": "Propia",
                    "Tenencia": "Rentada",
                    "tenenciaobs": "Contrato",
                    "Servicios": ["luz", "agua de pozo", "drenaje"],
                    "serviciosobs": "Sin letrina",
                    "Techo": "Lamina",
                    "techoobs": "Metal",
                    "Piso": "Cemento",
                    "pisoobs": "Firme",
                    "Paredes": "Block",
                    "paredesobs": "Pintado",
                    "paredDor": "2",
                    "paredBa": "1",
                    "paredCo": "Cocina separada"
                },
                "ContextoMobiliario": {
                    "No de Camas": "3",
                    "Sillas": "4",
                    "Televisión": "1",
                    "Librero": "2",
                    "Radio": "1",
                    "Otro": "Ninguno"
                },
                "OrientacionLegal": {
                    "om1": true,
                    "om2": "Información previa",
                    "om3": false,
                    "om4": "Derechos",
                    "om5": true,
                    "om6": "Asesor público"
                }
            },
            "plan_indi": [
                {
                    "ambito": "Médico",
                    "Identificacion": "Lesión",
                    "MedidaDeAyuda": "Atención médica",
                    "InstitucionQueProporcionar": "IMSS",
                    "Observaciones": "Urgente"
                },
                {
                    "ambito": "Jurídico",
                    "identificacion": "Asesoría legal",
                    "Servicio": "Representación",
                    "InstitucionQueProporcionar": "Defensoría",
                    "Observaciones": ""
                },
                {
                    "ambito": "Vivienda",
                    "identificacion": "Refugio",
                    "MedidaDeAyuda": "Albergue temporal",
                    "InstitucionQueProporcionar": "DIF",
                    "Observaciones": "Temporal"
                }
            ]
        }"#).unwrap();
        valor.as_object().unwrap().clone()
    }

    #[test]
    fn rutas_pdf_y_metodo_http() {
        assert!(matches!(
            interpretar_ruta("/api/v1/fuds/42/pdf").unwrap(),
            RutaFud::FudPdf(42)
        ));
        assert!(matches!(
            interpretar_ruta("/api/v1/fuds/42/pdf?timeout=1").unwrap(),
            RutaFud::FudPdf(42)
        ));
        assert!(interpretar_ruta("/api/v1/fuds/abc/pdf").is_err());
        assert!(interpretar_ruta("/api/v1/fuds/42/pdf/extra").is_err());
        assert!(validar_metodo_pdf("POST").is_ok());
        assert!(validar_metodo_pdf("post").is_ok());
        assert!(validar_metodo_pdf("GET").is_err());
        assert!(validar_metodo_pdf("PUT").is_err());
        assert!(validar_metodo_pdf("DELETE").is_err());
    }

    #[test]
    fn valida_fechas_y_escape_html() {
        assert_eq!(valor_valido(""), "---------");
        assert_eq!(valor_valido("   "), "---------");
        assert_eq!(valor_valido("0"), "---------");
        assert_eq!(valor_valido("error"), "---------");
        assert_eq!(valor_valido("2026-03-09"), "09/03/2026");
        assert_eq!(valor_valido("2026-03-09T12:00:00Z"), "09/03/2026");
        assert_eq!(valor_valido("2026-03-09 12:00:00"), "09/03/2026");
        assert_eq!(valor_valido("no-es-fecha"), "no-es-fecha");
        assert_eq!(valor_valido("texto libre"), "texto libre");
        assert_eq!(
            escapar_html("<script>alert(\"x\") & 'y'</script>"),
            "&lt;script&gt;alert(&quot;x&quot;) &amp; &#39;y&#39;&lt;/script&gt;"
        );
        assert_eq!(recortar_chars("áéíóú", 3), "áéí");
    }

    #[test]
    fn normaliza_radios_y_booleanos() {
        assert!(radio_coincide("true", "__verdadero__"));
        assert!(radio_coincide("1", "__verdadero__"));
        assert!(radio_coincide("si", "__verdadero__"));
        assert!(!radio_coincide("0", "__verdadero__"));
        assert!(!radio_coincide("", "__verdadero__"));
        assert!(radio_coincide("Causa Penal", "CausaPenal"));
        assert!(radio_coincide("Proceso Administrativo", "ProcesoAdmin"));
        assert!(radio_coincide("Juicio de Amparo", "JuicioAmparo"));
        assert!(radio_coincide("Recomendación", "Recomendacion"));
        assert!(radio_coincide("Conciliación", "Conciliacion"));
        assert!(radio_coincide("Medidas cautelares", "Medidas_cautelares"));
        assert!(radio_coincide("Inicial", "Inicial"));
        assert!(radio_coincide("Complementaria", "Complementaria"));
        assert!(!radio_coincide("Complementaria", "Inicial"));
        assert!(radio_coincide("H", "H"));
        assert!(radio_coincide("Hombre", "H"));
        assert!(radio_coincide("M", "M"));
        assert!(radio_coincide("Mujer", "M"));
        assert!(!radio_coincide("H", "M"));
        assert!(radio_coincide("true", "True"));
        assert!(radio_coincide("1", "True"));
        assert!(radio_coincide("0", "False"));
        assert!(radio_coincide("false", "0"));
        assert!(radio_coincide("si", "1"));
        assert!(radio_coincide("No", "0"));
        assert!(!radio_coincide("", "0"));
        assert!(radio_coincide("Soltera", "soltero"));
        assert!(radio_coincide("Casado", "casado"));
    }

    #[test]
    fn extrae_valores_fud_para_pdf() {
        let fud = fud_pdf_prueba();
        let valores = valores_fud_pdf(&fud);
        let valor = |clave: &str| valores.get(clave).map(String::as_str).unwrap_or("");

        assert_eq!(valor("FolioFUD"), "00000001/2026");
        assert_eq!(valor("fecha"), "2026-01-15");
        assert_eq!(valor("nombre"), "Ana \"A\" <x>");
        assert_eq!(valor("NombreD"), "María");
        assert_eq!(valor("obsVic").chars().count(), 200);
        assert_eq!(valor("desFisico"), "Contusión en brazo");
        assert_eq!(valor("desPsicologico"), "Estrés");
        assert_eq!(valor("desEconomico"), "Sin ingresos");
        assert_eq!(valor("danioFisico"), "true");
        assert_eq!(valor("danioPsicologico"), "1");
        assert_eq!(valor("danioSexual"), "0");
        assert_eq!(valor("tipoProceso"), "Causa Penal");
        assert_eq!(valor("tipoDDHH"), "Recomendación");
        assert_eq!(valor("tipoInvestigacion"), "Inicial");
        assert_eq!(valor("fechaJud"), "2026-01-12");
        assert_eq!(valor("folioExped"), "DH-001");
        assert_eq!(valor("nombreAgresor"), "Pedro");
        assert_eq!(valor("sabeleer"), "si");
        assert_eq!(valor("sabeEscribir"), "No");
        assert_eq!(valor("sexoAgresor"), "H");
        assert_eq!(valor("personaDiscapacidad"), "0");
        assert_eq!(valor("nivelDependencia"), "Alta");
        assert_eq!(valor("porqueVictimizante"), "Depende del agresor");
        assert_eq!(valor("familiNombre"), "Luis");
        assert_eq!(valor("familiParentesco1"), "Madre");
        assert_eq!(valor("familiOcupacion6"), "");
        assert_eq!(valor("obsGeneralesfamili"), "Sin observaciones");
        assert_eq!(valor("nombreRedes"), "Juan");
        assert_eq!(valor("frecuenciaRe"), "Semanal");
        assert_eq!(valor("obsGeneralesRe"), "Red amplia");
        assert_eq!(valor("descripEconomica"), "Comparten negocio - Detalle adicional");
        assert_eq!(valor("fuenteIngresos"), "Sueldo");
        assert_eq!(valor("cantidadIngresos"), "5000.50");
        assert_eq!(valor("fuenteIngresos1"), "Renta");
        assert_eq!(valor("cantidadIngresos2"), "no numérico");
        assert_eq!(valor("totalIngresos"), "6500.5");
        assert_eq!(valor("cantidadCasa"), "1000");
        assert_eq!(valor("cantidadLuz"), "250.25");
        assert_eq!(valor("cantServicioMedico"), "500");
        assert_eq!(valor("obsServicioMedico"), "Medicinas");
        assert_eq!(valor("cantGatosvar"), "");
        assert_eq!(valor("totalConcepto"), "1750.25");
        assert_eq!(valor("solventar"), "Apoyo familiar");
        assert_eq!(valor("leche"), "2");
        assert_eq!(valor("cafe"), "3");
        assert_eq!(valor("frutas"), "5");
        assert_eq!(valor("comidasDia"), "3");
        assert_eq!(valor("tipoCasa"), "Casa Sola");
        assert_eq!(valor("tipoTenencia"), "Rentada");
        assert_eq!(valor("ServicioLuz"), "true");
        assert_eq!(valor("ServicioAgua"), "false");
        assert_eq!(valor("ServicioPozo"), "Pozo");
        assert_eq!(valor("ServicioDrenaje"), "true");
        assert_eq!(valor("ServicioLetrina"), "");
        assert_eq!(valor("tipoParedes"), "Block");
        assert_eq!(valor("nDormitorios"), "2");
        assert_eq!(valor("noCamasM"), "3");
        assert_eq!(valor("noTelevisionM"), "1");
        assert_eq!(valor("noLibreroM"), "2");
        assert_eq!(valor("noRadioM"), "1");
        assert_eq!(valor("asesoriaAutoridad"), "true");
        assert_eq!(valor("infoProporcionada"), "Información previa");
        assert_eq!(valor("orientacionJuridica"), "false");
        assert_eq!(valor("infoLegal"), "Derechos");
        assert_eq!(valor("desigJuridica"), "true");
        assert_eq!(valor("obsAsesorjuridica"), "Asesor público");
        assert_eq!(valor("ide_medico"), "Lesión");
        assert_eq!(valor("ser_medico"), "Atención médica | IMSS | Urgente");
        assert_eq!(valor("ide_juridi"), "Asesoría legal");
        assert_eq!(valor("ser_juridi"), "Representación | Defensoría");
        assert_eq!(valor("ide_vivienda"), "Refugio");
        assert_eq!(valor("ser_vivienda"), "Albergue temporal | DIF | Temporal");
        assert_eq!(valor("ide_abaste"), "");
    }

    #[test]
    fn renderiza_plantilla_fud_sin_red_ni_marcadores() {
        let fud = fud_pdf_prueba();
        let html = renderizar_html_fud(&fud);

        assert!(!html.contains("[["), "quedaron marcadores sin resolver");
        assert!(!html.contains("]]"));
        assert!(!html.contains("iframe"));
        assert!(!html.contains("google.com/maps"));
        assert!(!html.contains("@endif"));
        assert!(!html.contains("@if"));
        assert!(!html.contains("<?"));
        assert!(!html.contains("{{"));
        assert!(!html.contains("http://"));
        assert!(!html.contains("https://"));
        assert_eq!(html.matches("<img ").count(), 15);
        assert_eq!(html.matches("class=\"gfg\"").count(), 15);
        assert!(html.contains("00000001/2026"));
        assert!(html.contains("María"));
        assert!(html.contains("Ana &quot;A&quot; &lt;x&gt;"));
        assert!(html.contains("15/01/2026"));
        assert!(html.contains("name=\"tipoSolicitudVictima\""));
        assert!(html.contains("name=\"tipoProceso\" value=\"Causa Penal\" checked"));
        assert!(html.contains("name=\"tipoDDHH\" value=\"Recomendación\" checked"));
        assert!(html.contains("name=\"sexo\" value=\"Mujer\" checked"));
        assert!(html.contains("name=\"ServicioLuz\" value=\"true\" checked"));
        assert!(html.contains("name=\"ServicioPozo\" value=\"Pozo\" checked"));
        assert!(!html.contains("name=\"ServicioAgua\""));
        assert!(html.contains("name=\"desigJuridica\" value=\"true\" checked"));
        assert!(html.contains("---------"));
        assert!(html.contains("6500.5"));
        assert!(html.contains("1750.25"));
        assert!(html.contains("Lesión"));
        assert!(html.contains("Atención médica | IMSS | Urgente"));
        // obs_domi truncado a 175 caracteres por la plantilla
        assert!(html.contains(&"a".repeat(175)));
        assert!(!html.contains(&"a".repeat(176)));
        // clase del relato según longitud
        assert!(html.contains("class='first256-txt'"));
        let mut fud_medio = fud.clone();
        fud_medio.insert("relato_hechos".into(), json!("r".repeat(3000)));
        let html_medio = renderizar_html_fud(&fud_medio);
        assert!(html_medio.contains("class='first256_largo1'"));
        let mut fud_largo = fud.clone();
        fud_largo.insert("relato_hechos".into(), json!("r".repeat(4000)));
        let html_largo = renderizar_html_fud(&fud_largo);
        assert!(html_largo.contains("class='first256_largo2'"));
    }

    #[test]
    #[ignore = "requiere Microsoft Edge/Chromium instalado y bloquea algunos segundos"]
    fn genera_pdf_con_edge_manual() {
        let fud = fud_pdf_prueba();
        let html = renderizar_html_fud(&fud);
        let bytes = generar_pdf_con_edge(&html).expect("Edge debió generar el PDF");
        assert!(bytes.starts_with(b"%PDF"));
        assert!(bytes.len() > 50_000);
        let mut paginas = 0usize;
        let marcador = b"/Type /Page";
        let mut indice = 0usize;
        while indice + marcador.len() <= bytes.len() {
            if &bytes[indice..indice + marcador.len()] == marcador
                && bytes.get(indice + marcador.len()) != Some(&b's')
            {
                paginas += 1;
            }
            indice += 1;
        }
        eprintln!("PDF FUD generado: {} bytes, {} páginas", bytes.len(), paginas);
        let ruta_salida = std::env::temp_dir().join("fud_pdf_prueba.pdf");
        let _ = std::fs::write(&ruta_salida, &bytes);
        eprintln!("PDF de prueba guardado en {}", ruta_salida.display());
        assert!(paginas > 0, "el PDF debe tener al menos una página");
    }

    #[tokio::test]
    async fn pdf_offline_lee_cache_y_exige_permiso() {
        let directorio = tempfile::tempdir().unwrap();
        let estado = EstadoApp {
            ruta_db: directorio.path().join("fud-pdf.sqlite"),
            base_url: std::sync::Mutex::new(String::new()),
            sesion: std::sync::Mutex::new(None),
            refresco: tokio::sync::Mutex::new(()),
            fud_db: tokio::sync::RwLock::new(None),
        };
        let mut sesion = sesion_prueba();
        {
            let conexion = abrir_local(&estado).unwrap();
            let mut fud = fud_pdf_prueba();
            fud.insert("status".into(), json!(true));
            guardar_cache(&conexion, "fud", 15, None, &fud).unwrap();
            escribir_meta_fud(&conexion, "fuera_de_linea", "1").unwrap();
        }
        {
            let mut guardia = estado.sesion.lock().unwrap();
            *guardia = Some(sesion.clone());
        }

        let cargado = cargar_fud_para_pdf(&estado, &sesion, 15).await.unwrap();
        assert_eq!(cargado.get("unico").and_then(Value::as_str), Some("00000001/2026"));
        let html = renderizar_html_fud(&cargado);
        assert!(html.contains("María"));
        assert!(!html.contains("[["));

        let inexistente = cargar_fud_para_pdf(&estado, &sesion, 999)
            .await
            .unwrap_err();
        assert!(inexistente.es_no_encontrado);

        // Sin permiso fud:imprimir, el endpoint rechaza antes de tocar el PDF.
        sesion.permisos.retain(|permiso| permiso != "fud:imprimir");
        {
            let mut guardia = estado.sesion.lock().unwrap();
            *guardia = Some(sesion.clone());
        }
        let sin_permiso = atender(&estado, "POST", "/api/v1/fuds/15/pdf", None)
            .await
            .unwrap_err();
        assert!(sin_permiso.mensaje.contains("fud:imprimir"));

        // Con permiso, sin AppHandle (pruebas unitarias) se informa que requiere Tauri.
        let mut con_permiso = sesion.clone();
        con_permiso.permisos.push("fud:imprimir".to_string());
        {
            let mut guardia = estado.sesion.lock().unwrap();
            *guardia = Some(con_permiso);
        }
        let sin_app = atender(&estado, "POST", "/api/v1/fuds/15/pdf", None)
            .await
            .unwrap_err();
        assert!(sin_app.mensaje.contains("escritorio Tauri"));
        let metodo = atender(&estado, "GET", "/api/v1/fuds/15/pdf", None)
            .await
            .unwrap_err();
        assert_eq!(metodo.mensaje, "Método no permitido para esta ruta");
    }

    #[test]
    fn designacion_ra_offline_vincula_fud_existente_por_numero_de_expediente() {
        let conexion = conexion_prueba();
        let sesion = sesion_prueba();
        let fud = crear_fud_offline(
            &conexion,
            &sesion,
            Some(json!({
                "nombre_victima": "Ana",
                "apellido1_victima": "Pérez",
                "unico": "00001234/2026",
                "expediente": 1234,
                "year": 2026,
                "carpeta_insti": "CDI: 55/2026"
            })),
        )
        .unwrap();
        let fud_id = fud["id"].as_i64().unwrap();
        let asesor = crear_asesor_offline(
            &conexion,
            &sesion,
            Some(json!({ "nombre": "Asesor RA" })),
        )
        .unwrap();
        let asesor_id = asesor["id"].as_i64().unwrap();

        let designacion = crear_designacion_offline(
            &conexion,
            &sesion,
            Some(json!({
                "asesor_id": asesor_id,
                "asunto": "RA",
                "numero_expediente": "1234/2026"
            })),
        )
        .unwrap();
        assert_eq!(designacion["fud_id"], fud_id);
        assert_eq!(designacion["victima"], "Ana Pérez");
        assert_eq!(designacion["cdi_nuat_cja_toca"], "CDI: 55/2026");
        assert!(designacion.get("numero_expediente").is_none());

        let por_unico = crear_designacion_offline(
            &conexion,
            &sesion,
            Some(json!({
                "asesor_id": asesor_id,
                "asunto": "RA",
                "numero_expediente": "00001234/2026"
            })),
        )
        .unwrap();
        assert_eq!(por_unico["fud_id"], fud_id);
    }

    #[test]
    fn fud_sin_unico_no_toma_registro_de_folio_vacio() {
        let conexion = conexion_prueba();
        let mut fud = Map::new();
        fud.insert("unico".into(), json!(""));
        fud.insert("nombre_victima".into(), json!("Sin único"));
        guardar_cache(&conexion, "fud", 99, None, &fud).unwrap();
        let mut registro = Map::new();
        registro.insert("id".into(), Value::Null);
        registro.insert("FolioFUD".into(), json!(""));
        registro.insert("REGISTRO".into(), json!(9));
        registro.insert("DREGISTRO".into(), json!("2026"));
        guardar_cache_registro(&conexion, 99, &registro).unwrap();
        let enriquecido = enriquecer_fud_offline(&conexion, 99, fud).unwrap();
        assert!(enriquecido.get("registro").map(Value::is_null).unwrap_or(false));
        assert!(enriquecido.get("registro_clave").map(Value::is_null).unwrap_or(false));
    }
}

#[cfg(test)]
mod pruebas_limites_fud {
    use super::*;
    use serde_json::{json, Map};

    #[test]
    fn trunca_campos_de_texto_de_fud_a_la_longitud_de_columna() {
        let mut datos = Map::new();
        datos.insert("adscripcion_insti".into(), json!("á".repeat(200)));
        datos.insert("nombre_victima".into(), json!("ANA"));
        truncar_textos_fud(&mut datos);
        let adscripcion = datos["adscripcion_insti"].as_str().unwrap();
        assert_eq!(adscripcion.chars().count(), 150);
        assert!(adscripcion.chars().all(|caracter| caracter == 'á'));
        assert_eq!(datos["nombre_victima"], json!("ANA"));
    }
}
