use std::time::Duration;

use axum::{
    extract::{Path, State},
    Json,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    api::darfes::{self, CAMPOS_DOCUMENTO, LIMITE_DOCUMENTO},
    api::entrada::{ApiJson, ApiQuery},
    audit,
    auth::AuthUser,
    error::ApiError,
    AppState,
};

const CLAVE_EXPEDIENTE: &str = "EXPEDIENTE";
const CLAVE_PAPERLESS: &str = "PAPERLESS";
const CLAVE_NETBIRD: &str = "NETBIRD";

/// Valida la URL del proxy NetBird. No admite credenciales incrustadas para
/// evitar secretos en la URL, la respuesta de configuración y la auditoría.
fn validar_url_proxy(valor: &str, activo: bool) -> Result<String, ApiError> {
    let url = valor.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        if activo {
            return Err(ApiError::inprocesable(
                "La URL del proxy NetBird es obligatoria cuando la integración está activa",
            ));
        }
        return Ok(url);
    }
    if url.chars().count() > 500 {
        return Err(ApiError::inprocesable("La URL del proxy NetBird es demasiado larga"));
    }
    let analizada = url::Url::parse(&url)
        .map_err(|_| ApiError::inprocesable("La URL del proxy NetBird no es válida"))?;
    if !matches!(analizada.scheme(), "socks5" | "socks5h" | "http" | "https") {
        return Err(ApiError::inprocesable(
            "El proxy NetBird debe usar socks5, socks5h, http o https",
        ));
    }
    if analizada.host_str().map(str::is_empty).unwrap_or(true) {
        return Err(ApiError::inprocesable(
            "La URL del proxy NetBird debe incluir el host",
        ));
    }
    if analizada.port().is_none() {
        return Err(ApiError::inprocesable(
            "La URL del proxy NetBird debe incluir el puerto",
        ));
    }
    if !analizada.username().is_empty() || analizada.password().is_some() {
        return Err(ApiError::inprocesable(
            "La URL del proxy NetBird no debe incluir usuario ni contraseña",
        ));
    }
    if !analizada.path().is_empty() && analizada.path() != "/" {
        return Err(ApiError::inprocesable(
            "La URL del proxy NetBird no debe incluir una ruta",
        ));
    }
    if analizada.query().is_some() || analizada.fragment().is_some() {
        return Err(ApiError::inprocesable(
            "La URL del proxy NetBird no debe incluir consulta ni fragmento",
        ));
    }
    Ok(url)
}

fn proxy_activo(url: &str, activo: bool) -> Result<Option<String>, ApiError> {
    if !activo {
        return Ok(None);
    }
    let url = validar_url_proxy(url, true).map_err(|error| {
        ApiError::conflicto(format!(
            "La configuración del proxy NetBird no es válida: {}",
            error.mensaje
        ))
    })?;
    Ok(Some(url))
}

async fn cargar_proxy_netbird(app: &AppState) -> Result<Option<String>, ApiError> {
    let fila: Option<(String, bool)> = sqlx::query_as(
        "SELECT url, activo FROM integraciones WHERE clave = $1",
    )
    .bind(CLAVE_NETBIRD)
    .fetch_optional(&app.db)
    .await?;
    match fila {
        Some((url, activo)) => proxy_activo(&url, activo),
        None => Ok(None),
    }
}

fn construir_cliente_http(
    proxy: Option<&str>,
    timeout: Duration,
) -> Result<reqwest::Client, reqwest::Error> {
    let mut constructor = reqwest::Client::builder().timeout(timeout);
    if let Some(url) = proxy {
        constructor = constructor.proxy(reqwest::Proxy::all(url)?);
    }
    constructor.build()
}

async fn cliente_integracion(
    app: &AppState,
    timeout: Duration,
) -> Result<reqwest::Client, ApiError> {
    let proxy = cargar_proxy_netbird(app).await?;
    construir_cliente_http(proxy.as_deref(), timeout).map_err(|error| {
        ApiError::interno(format!("No se pudo preparar la conexión HTTP: {error}"))
    })
}

fn evaluar_estado_prueba_proxy(estado: reqwest::StatusCode) -> Result<String, ApiError> {
    if estado == reqwest::StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        return Err(ApiError::interno(
            "El proxy NetBird solicitó autenticación (HTTP 407); el configurador no admite credenciales en el proxy",
        ));
    }
    if estado.is_server_error() {
        return Err(ApiError::interno(format!(
            "El proxy NetBird o Paperless-ngx respondió con HTTP {}; verifique que NetBird esté conectado y la URL de Paperless",
            estado.as_u16()
        )));
    }
    if estado.is_success() {
        Ok(format!(
            "Conexión a través del proxy NetBird correcta (Paperless-ngx respondió HTTP {})",
            estado.as_u16()
        ))
    } else {
        Ok(format!(
            "El proxy NetBird funcionó; Paperless-ngx respondió HTTP {} (revise la URL y el token de Paperless)",
            estado.as_u16()
        ))
    }
}

/// Quita la barra final y el sufijo `/api` que suele copiarse de la
/// documentación de Paperless-ngx; las rutas se construyen con `/api/...`.
fn normalizar_url(url: &str) -> String {
    let mut valor = url.trim().trim_end_matches('/');
    if valor.len() >= 4 && valor[valor.len() - 4..].eq_ignore_ascii_case("/api") {
        valor = valor[..valor.len() - 4].trim_end_matches('/');
    }
    valor.to_string()
}

fn detalle_http_paperless(estado: reqwest::StatusCode) -> &'static str {
    match estado.as_u16() {
        401 | 403 => "verifique el token de API",
        404 => "verifique la URL base, sin /api",
        _ => "revise la configuración y el servidor de Paperless-ngx",
    }
}

/// Recorre la cadena de causas para mostrar el motivo real de un fallo de red
/// (por ejemplo, conexión rechazada, timeout o error de resolución DNS).
fn describir_error(error: &(dyn std::error::Error + 'static)) -> String {
    let mut detalle = error.to_string();
    let mut fuente = error.source();
    while let Some(causa) = fuente {
        let texto = causa.to_string();
        if !texto.is_empty() && !detalle.contains(&texto) {
            detalle.push_str(": ");
            detalle.push_str(&texto);
        }
        fuente = causa.source();
    }
    detalle
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegracionInput {
    pub url: String,
    #[serde(default)]
    pub token: Option<String>,
    pub activo: bool,
    #[serde(default)]
    pub config: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsultaExpedienteInput {
    pub expediente: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaperlessInput {
    pub documento_id: String,
    pub campo: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaperlessDocumentoQuery {
    pub titulo: String,
}

const LIMITE_PAPERLESS_PREVIEW: usize = 25 * 1024 * 1024;

fn normalizar_titulo_paperless(texto: &str) -> String {
    texto
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn seleccionar_documento_paperless(resultados: &[Value], titulo: &str) -> Option<(i64, String)> {
    let objetivo = normalizar_titulo_paperless(titulo);
    let mut unico = None;
    for item in resultados {
        let Some(id) = item
            .get("id")
            .and_then(|valor| {
                valor
                    .as_i64()
                    .or_else(|| valor.as_str().and_then(|texto| texto.parse::<i64>().ok()))
            })
        else {
            continue;
        };
        let nombre = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|texto| !texto.is_empty())
            .unwrap_or(titulo.trim())
            .to_string();
        let normalizado = normalizar_titulo_paperless(&nombre);
        if normalizado == objetivo
            || normalizado.starts_with(&format!("{objetivo} "))
            || normalizado.starts_with(&format!("{objetivo}."))
        {
            return Some((id, nombre));
        }
        if resultados.len() == 1 && unico.is_none() {
            unico = Some((id, nombre));
        }
    }
    unico
}

async fn obtener_bytes_paperless(
    cliente: &reqwest::Client,
    integracion: &IntegracionConfig,
    documento_id: i64,
    sufijo: &str,
) -> Result<reqwest::Response, ApiError> {
    cliente
        .get(format!(
            "{}/api/documents/{documento_id}/{sufijo}",
            integracion.url
        ))
        .header("Authorization", format!("Token {}", integracion.token))
        .send()
        .await
        .map_err(|error| {
            let detalle = describir_error(&error);
            tracing::error!(error = %detalle, "falló la conexión con Paperless");
            ApiError::interno(format!(
                "No se pudo conectar con Paperless-ngx: {detalle}"
            ))
        })
}

pub async fn documento_paperless(
    State(app): State<AppState>,
    user: AuthUser,
    ApiQuery(query): ApiQuery<PaperlessDocumentoQuery>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("designaciones:leer")?;
    let titulo = query.titulo.trim().to_string();
    if titulo.is_empty() || titulo.chars().count() > 200 {
        return Err(ApiError::inprocesable(
            "Indique el título del documento de Paperless-ngx (máximo 200 caracteres)",
        ));
    }

    let integracion = configurar(&app, CLAVE_PAPERLESS).await?;
    let cliente = cliente_integracion(&app, Duration::from_secs(30)).await?;
    let busqueda = cliente
        .get(format!("{}/api/documents/", integracion.url))
        .header("Authorization", format!("Token {}", integracion.token))
        .query(&[
            ("title__icontains", titulo.as_str()),
            ("page_size", "25"),
        ])
        .send()
        .await
        .map_err(|error| {
            let detalle = describir_error(&error);
            tracing::error!(error = %detalle, "falló la búsqueda en Paperless");
            ApiError::interno(format!(
                "No se pudo conectar con Paperless-ngx: {detalle}"
            ))
        })?;
    let estado_busqueda = busqueda.status();
    if !estado_busqueda.is_success() {
        let cuerpo = busqueda.text().await.unwrap_or_default();
        tracing::warn!(%estado_busqueda, respuesta = %cuerpo, "Paperless rechazó la búsqueda");
        return Err(ApiError::interno(format!(
            "Paperless-ngx respondió con HTTP {} ({})",
            estado_busqueda.as_u16(),
            detalle_http_paperless(estado_busqueda)
        )));
    }
    let datos: Value = busqueda.json().await.map_err(|error| {
        tracing::error!(?error, "respuesta inválida de Paperless");
        ApiError::interno("Paperless-ngx devolvió una respuesta no válida")
    })?;
    let resultados = datos
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let Some((documento_id, documento_titulo)) =
        seleccionar_documento_paperless(&resultados, &titulo)
    else {
        return Err(ApiError::no_encontrado(format!(
            "No se encontró en Paperless-ngx un documento con el título «{titulo}»"
        )));
    };

    let mut respuesta =
        obtener_bytes_paperless(&cliente, &integracion, documento_id, "preview/").await?;
    if !respuesta.status().is_success() {
        respuesta =
            obtener_bytes_paperless(&cliente, &integracion, documento_id, "download/").await?;
    }
    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        tracing::warn!(%estado, respuesta = %cuerpo, "Paperless rechazó la vista previa");
        return Err(ApiError::interno(format!(
            "Paperless-ngx respondió con HTTP {} ({})",
            estado.as_u16(),
            detalle_http_paperless(estado)
        )));
    }
    let mime = respuesta
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|valor| valor.to_str().ok())
        .map(|valor| valor.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .filter(|valor| !valor.is_empty())
        .unwrap_or_else(|| "application/pdf".to_string());
    let nombre = respuesta
        .headers()
        .get("content-disposition")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.split("filename=\"").nth(1))
        .and_then(|valor| valor.split('"').next())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{documento_titulo}.pdf"));
    let bytes = respuesta.bytes().await.map_err(|error| {
        tracing::error!(?error, "no se pudo leer el documento de Paperless");
        ApiError::interno("No se pudo leer el documento de Paperless-ngx")
    })?;
    if bytes.is_empty() || bytes.len() > LIMITE_PAPERLESS_PREVIEW {
        return Err(ApiError::inprocesable(
            "El documento de Paperless-ngx está vacío o excede el límite de 25 MiB para vista previa",
        ));
    }

    Ok(Json(json!({
        "documento_id": documento_id,
        "titulo": documento_titulo,
        "nombre": nombre,
        "mime": mime,
        "tamano": bytes.len(),
        "contenido_base64": BASE64.encode(&bytes),
    })))
}

struct IntegracionConfig {
    url: String,
    token: String,
}

pub async fn listar(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:integraciones")?;
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede consultar la configuración de integraciones",
        ));
    }
    let filas = sqlx::query_as::<_, (String, String, bool, bool, Value, DateTime<Utc>)>(
        "SELECT clave, url, (token <> '') AS token_configurado, activo, config, actualizado_en
         FROM integraciones ORDER BY clave",
    )
    .fetch_all(&app.db)
    .await?;

    let integraciones: Vec<Value> = filas
        .into_iter()
        .map(|(clave, url, token_configurado, activo, config, actualizado_en)| {
            json!({
                "clave": clave,
                "url": url,
                "token_configurado": token_configurado,
                "activo": activo,
                "config": config,
                "actualizado_en": actualizado_en,
            })
        })
        .collect();

    Ok(Json(json!({ "integraciones": integraciones })))
}

pub async fn guardar(
    State(app): State<AppState>,
    user: AuthUser,
    Path(clave): Path<String>,
    ApiJson(input): ApiJson<IntegracionInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:integraciones")?;
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede modificar la configuración de integraciones",
        ));
    }
    let clave = clave.trim().to_uppercase();
    if clave != CLAVE_EXPEDIENTE && clave != CLAVE_PAPERLESS && clave != CLAVE_NETBIRD {
        return Err(ApiError::no_encontrado("Integración no encontrada"));
    }

    let (url, token) = if clave == CLAVE_NETBIRD {
        (validar_url_proxy(&input.url, input.activo)?, None)
    } else {
        let url = normalizar_url(&input.url);
        if !url.is_empty() {
            let analizada = url::Url::parse(&url)
                .map_err(|_| ApiError::inprocesable("La URL de la integración no es válida"))?;
            if !matches!(analizada.scheme(), "http" | "https") {
                return Err(ApiError::inprocesable(
                    "La URL de la integración debe usar http o https",
                ));
            }
            if url.chars().count() > 500 {
                return Err(ApiError::inprocesable("La URL es demasiado larga"));
            }
        }
        let token = input
            .token
            .as_deref()
            .map(str::trim)
            .filter(|valor| !valor.is_empty());
        (url, token)
    };

    let fila = sqlx::query_as::<_, (String, String, bool, bool, Value, DateTime<Utc>)>(
        "UPDATE integraciones
         SET url = $2,
             token = CASE WHEN $3::text IS NULL THEN token ELSE $3 END,
             activo = $4,
             config = COALESCE($5, config),
             actualizado_en = now(),
             actualizado_por = $6
         WHERE clave = $1
         RETURNING clave, url, (token <> '') AS token_configurado, activo, config, actualizado_en",
    )
    .bind(&clave)
    .bind(&url)
    .bind(token)
    .bind(input.activo)
    .bind(&input.config)
    .bind(user.id)
    .fetch_optional(&app.db)
    .await?;

    let Some((clave, url, token_configurado, activo, config, actualizado_en)) = fila else {
        return Err(ApiError::no_encontrado("Integración no encontrada"));
    };

    let mut tx = app.db.begin().await?;
    audit::registrar(
        &mut tx,
        Some(user.id),
        "admin.integraciones.guardar",
        "integraciones",
        Uuid::nil(),
        "EXITO",
        json!({
            "clave": clave,
            "url": url,
            "activo": activo,
            "token_configurado": token_configurado,
        }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(json!({
        "clave": clave,
        "url": url,
        "token_configurado": token_configurado,
        "activo": activo,
        "config": config,
        "actualizado_en": actualizado_en,
    })))
}

async fn configurar(app: &AppState, clave: &str) -> Result<IntegracionConfig, ApiError> {
    let fila: Option<(String, String, bool)> = sqlx::query_as(
        "SELECT url, token, activo FROM integraciones WHERE clave = $1",
    )
    .bind(clave)
    .fetch_optional(&app.db)
    .await?;

    let Some((url, token, activo)) = fila else {
        return Err(ApiError::conflicto(
            "La integración no está configurada. Contacte al administrador.",
        ));
    };
    if !activo || url.trim().is_empty() {
        return Err(ApiError::conflicto(
            "La integración no está activa. Contacte al administrador.",
        ));
    }

    Ok(IntegracionConfig {
        url: normalizar_url(&url),
        token,
    })
}

pub async fn consultar_expediente(
    State(app): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<ConsultaExpedienteInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:leer")?;
    let numero = input.expediente.trim().to_string();
    if numero.is_empty() || numero.chars().count() > 100 {
        return Err(ApiError::inprocesable(
            "Capture un número de expediente válido",
        ));
    }

    let integracion = configurar(&app, CLAVE_EXPEDIENTE).await?;
    let cliente = cliente_integracion(&app, Duration::from_secs(12)).await?;

    let respuesta = cliente
        .post(&integracion.url)
        .bearer_auth(&integracion.token)
        .json(&json!({ "expediente": numero }))
        .send()
        .await
        .map_err(|error| {
            let detalle = describir_error(&error);
            tracing::error!(error = %detalle, "falló la conexión con la API de expedientes");
            ApiError::interno(format!(
                "No se pudo conectar con la API de expedientes: {detalle}"
            ))
        })?;

    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        tracing::warn!(%estado, respuesta = %cuerpo, "respuesta de la API de expedientes");
        return Err(ApiError::interno(format!(
            "La API de expedientes respondió con HTTP {}",
            estado.as_u16()
        )));
    }

    let datos: Value = respuesta.json().await.map_err(|error| {
        tracing::error!(?error, "respuesta inválida de la API de expedientes");
        ApiError::interno("La API de expedientes devolvió una respuesta no válida")
    })?;

    let texto = |clave: &str| {
        datos
            .get(clave)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|valor| !valor.is_empty())
            .map(str::to_string)
    };
    let nombre = texto("nombre");
    let correo = texto("correo").or_else(|| texto("correo2"));
    let telefono = texto("tel1").or_else(|| texto("tel2"));
    let curp = texto("curp");
    let expediente = texto("expediente").unwrap_or_else(|| numero.clone());

    Ok(Json(json!({
        "expediente": expediente,
        "nombre": nombre,
        "correo": correo,
        "telefono": telefono,
        "curp": curp,
        "curp_disponible": curp.is_some(),
        "idfud": datos.get("idfud").cloned().unwrap_or(Value::Null),
    })))
}

pub async fn probar_paperless(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:integraciones")?;
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede probar la configuración de Paperless",
        ));
    }
    let integracion = configurar(&app, CLAVE_PAPERLESS).await?;
    let cliente = cliente_integracion(&app, Duration::from_secs(12)).await?;

    let respuesta = cliente
        .get(format!("{}/api/documents/?page_size=1", integracion.url))
        .header(
            "Authorization",
            format!("Token {}", integracion.token),
        )
        .send()
        .await
        .map_err(|error| {
            let detalle = describir_error(&error);
            tracing::error!(error = %detalle, "falló la conexión con Paperless");
            ApiError::interno(format!(
                "No se pudo conectar con Paperless-ngx: {detalle}"
            ))
        })?;

    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        tracing::warn!(%estado, respuesta = %cuerpo, "Paperless rechazó la prueba");
        return Err(ApiError::interno(format!(
            "Paperless-ngx respondió con HTTP {} ({})",
            estado.as_u16(),
            detalle_http_paperless(estado)
        )));
    }

    Ok(Json(json!({
        "ok": true,
        "mensaje": "Conexión con Paperless-ngx correcta"
    })))
}

pub async fn probar_netbird(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:integraciones")?;
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede probar la configuración de NetBird",
        ));
    }
    let Some(proxy) = cargar_proxy_netbird(&app).await? else {
        return Err(ApiError::conflicto(
            "La integración NetBird no está activa o no tiene URL de proxy configurada",
        ));
    };
    let cliente = construir_cliente_http(Some(&proxy), Duration::from_secs(12)).map_err(
        |error| ApiError::interno(format!("No se pudo preparar la prueba del proxy: {error}")),
    )?;

    let paperless: Option<(String, String)> = sqlx::query_as(
        "SELECT url, token FROM integraciones WHERE clave = $1",
    )
    .bind(CLAVE_PAPERLESS)
    .fetch_optional(&app.db)
    .await?;
    let Some((url_paperless, token_paperless)) = paperless else {
        return Err(ApiError::conflicto(
            "Configure la URL base de Paperless-ngx antes de probar NetBird",
        ));
    };
    let url_paperless = normalizar_url(&url_paperless);
    if url_paperless.is_empty() {
        return Err(ApiError::conflicto(
            "Configure la URL base de Paperless-ngx antes de probar NetBird",
        ));
    }

    let mut solicitud = cliente.get(format!(
        "{}/api/documents/?page_size=1",
        url_paperless
    ));
    if !token_paperless.is_empty() {
        solicitud = solicitud.header(
            "Authorization",
            format!("Token {}", token_paperless),
        );
    }
    let respuesta = solicitud.send().await.map_err(|error| {
        let detalle = describir_error(&error);
        tracing::error!(error = %detalle, "falló la conexión a través del proxy NetBird");
        ApiError::interno(format!(
            "No se pudo conectar a través del proxy NetBird: {detalle}"
        ))
    })?;
    let estado = respuesta.status();
    let mensaje = evaluar_estado_prueba_proxy(estado)?;

    Ok(Json(json!({
        "ok": true,
        "estado_http": estado.as_u16(),
        "mensaje": mensaje,
    })))
}

pub async fn importar_paperless(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<PaperlessInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:documentos")?;

    let campo = input.campo.trim().to_uppercase();
    if !CAMPOS_DOCUMENTO.contains(&campo.as_str()) {
        return Err(ApiError::inprocesable("Campo de documento no permitido"));
    }

    let documento_id = input.documento_id.trim();
    if documento_id.is_empty()
        || documento_id.len() > 20
        || !documento_id.chars().all(|caracter| caracter.is_ascii_digit())
    {
        return Err(ApiError::inprocesable(
            "El ID del documento de Paperless debe ser numérico",
        ));
    }

    let datos_darfe: Option<(String, f64, String)> = sqlx::query_as(
        "SELECT numero_cuenta, monto::float8, nombre FROM darfes
         WHERE id = $1 AND eliminado_en IS NULL",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let Some((numero_cuenta, monto, nombre_darfe)) = datos_darfe else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };

    let integracion = configurar(&app, CLAVE_PAPERLESS).await?;
    let cliente = cliente_integracion(&app, Duration::from_secs(30)).await?;

    let respuesta = cliente
        .get(format!(
            "{}/api/documents/{documento_id}/download/",
            integracion.url
        ))
        .header(
            "Authorization",
            format!("Token {}", integracion.token),
        )
        .send()
        .await
        .map_err(|error| {
            let detalle = describir_error(&error);
            tracing::error!(error = %detalle, "falló la conexión con Paperless");
            ApiError::interno(format!(
                "No se pudo conectar con Paperless-ngx: {detalle}"
            ))
        })?;

    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        tracing::warn!(
            %estado,
            respuesta = %cuerpo,
            "Paperless rechazó la descarga del documento"
        );
        return Err(ApiError::interno(format!(
            "Paperless-ngx respondió con HTTP {} ({})",
            estado.as_u16(),
            detalle_http_paperless(estado)
        )));
    }

    if let Some(tamano) = respuesta.content_length() {
        if tamano > LIMITE_DOCUMENTO as u64 {
            return Err(ApiError::inprocesable(
                "El documento de Paperless excede el límite de 8 MiB",
            ));
        }
    }

    let mime = respuesta
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|valor| valor.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let nombre = respuesta
        .headers()
        .get("content-disposition")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.split("filename=\"").nth(1))
        .and_then(|valor| valor.split('"').next())
        .unwrap_or("documento-paperless.pdf")
        .replace('/', "_")
        .replace('\\', "_");

    let bytes = respuesta.bytes().await.map_err(|error| {
        tracing::error!(?error, "no se pudo leer el documento de Paperless");
        ApiError::interno("No se pudo leer el documento de Paperless")
    })?;
    if bytes.is_empty() || bytes.len() > LIMITE_DOCUMENTO {
        return Err(ApiError::inprocesable(
            "El documento de Paperless está vacío o excede el límite de 8 MiB",
        ));
    }

    let (datos_extraidos, coincide) = if campo == "DEPOSITO" {
        darfes::validar_deposito(&bytes, &numero_cuenta, monto, &nombre_darfe)
    } else {
        (Value::Null, None)
    };
    let contenido = bytes.to_vec();

    let mut tx = app.db.begin().await?;
    sqlx::query(
        "INSERT INTO darfe_documentos
            (darfe_id, campo, nombre, mime, tamano, contenido, datos_extraidos, coincide, creado_por)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
         ON CONFLICT (darfe_id, campo) DO UPDATE SET
             nombre=excluded.nombre, mime=excluded.mime, tamano=excluded.tamano,
             contenido=excluded.contenido, datos_extraidos=excluded.datos_extraidos,
             coincide=excluded.coincide, creado_por=excluded.creado_por, creado_en=now()",
    )
    .bind(id)
    .bind(&campo)
    .bind(&nombre)
    .bind(&mime)
    .bind(bytes.len() as i32)
    .bind(&contenido)
    .bind(&datos_extraidos)
    .bind(coincide)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.documento.paperless",
        "darfes",
        id,
        "EXITO",
        json!({
            "campo": campo,
            "documento_id": documento_id,
            "tamano": bytes.len(),
            "coincide": coincide,
        }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(json!({
        "campo": campo,
        "nombre": nombre,
        "tamano": bytes.len(),
        "coincide": coincide,
    })))
}

#[cfg(test)]
mod tests {
    use super::{
        construir_cliente_http, describir_error, evaluar_estado_prueba_proxy, proxy_activo,
        seleccionar_documento_paperless, validar_url_proxy,
    };
    use std::fmt;
    use std::time::Duration;

    #[derive(Debug)]
    struct ErrorExterno {
        fuente: std::io::Error,
    }

    impl fmt::Display for ErrorExterno {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("fallo de conexión")
        }
    }

    impl std::error::Error for ErrorExterno {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.fuente)
        }
    }

    #[test]
    fn selecciona_el_documento_de_paperless_por_titulo() {
        let resultados = vec![
            serde_json::json!({ "id": 10, "title": "Reg 45230" }),
            serde_json::json!({ "id": 11, "title": "  reg   4523 " }),
            serde_json::json!({ "id": 12, "title": "Otro" }),
        ];
        assert_eq!(
            seleccionar_documento_paperless(&resultados, "Reg 4523"),
            Some((11, "reg   4523".to_string()))
        );
        assert_eq!(
            seleccionar_documento_paperless(
                &[serde_json::json!({ "id": 7, "title": "Reg 4523.pdf" })],
                "Reg 4523"
            ),
            Some((7, "Reg 4523.pdf".to_string()))
        );
        assert_eq!(
            seleccionar_documento_paperless(
                &[serde_json::json!({ "id": 8, "title": "Reg 4523 bis" })],
                "Reg 4523"
            ),
            Some((8, "Reg 4523 bis".to_string()))
        );
        assert_eq!(
            seleccionar_documento_paperless(
                &[
                    serde_json::json!({ "id": 9, "title": "Reg 45230" }),
                    serde_json::json!({ "id": 10, "title": "Otro" })
                ],
                "Reg 4523"
            ),
            None
        );
    }

    #[test]
    fn incluye_las_causas_subyacentes() {
        let error = ErrorExterno {
            fuente: std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                "conexión rechazada",
            ),
        };
        assert_eq!(
            describir_error(&error),
            "fallo de conexión: conexión rechazada"
        );
    }

    #[test]
    fn acepta_proxies_socks_y_http() {
        assert_eq!(
            validar_url_proxy(" socks5h://netbird:1080 ", true).unwrap(),
            "socks5h://netbird:1080"
        );
        assert_eq!(
            validar_url_proxy("http://127.0.0.1:3128/", true).unwrap(),
            "http://127.0.0.1:3128"
        );
        assert!(validar_url_proxy("socks5://10.0.0.2:1080", false).is_ok());
        assert_eq!(validar_url_proxy("   ", false).unwrap(), "");
    }

    #[test]
    fn rechaza_proxies_invalidos() {
        let invalidos = [
            "",
            "ftp://host:21",
            "socks5h://host",
            "http://host",
            "socks5h://usuario:clave@host:1080",
            "socks5h://host:1080/ruta",
            "socks5h://host:1080?consulta=1",
            "socks5h://host:1080#fragmento",
        ];
        for url in invalidos {
            assert!(validar_url_proxy(url, true).is_err(), "debió rechazar {url}");
        }
    }

    #[test]
    fn construye_cliente_con_y_sin_proxy() {
        let con_socks = construir_cliente_http(
            Some("socks5h://127.0.0.1:1080"),
            Duration::from_secs(5),
        )
        .expect("debe aceptar proxy socks5h");
        drop(con_socks);
        let con_http = construir_cliente_http(
            Some("http://127.0.0.1:3128"),
            Duration::from_secs(5),
        )
        .expect("debe aceptar proxy http");
        drop(con_http);
        let sin_proxy = construir_cliente_http(None, Duration::from_secs(5))
            .expect("debe construir cliente sin proxy");
        drop(sin_proxy);
    }

    #[test]
    fn proxy_inactivo_no_se_aplica() {
        assert!(proxy_activo("socks5h://netbird:1080", false)
            .unwrap()
            .is_none());
        assert_eq!(
            proxy_activo("socks5h://netbird:1080", true)
                .unwrap()
                .as_deref(),
            Some("socks5h://netbird:1080")
        );
    }

    #[test]
    fn proxy_activo_sin_url_falla() {
        assert!(proxy_activo("", true).is_err());
    }

    #[test]
    fn clasifica_la_respuesta_de_la_prueba_del_proxy() {
        assert!(evaluar_estado_prueba_proxy(reqwest::StatusCode::OK)
            .unwrap()
            .contains("HTTP 200"));
        assert!(evaluar_estado_prueba_proxy(reqwest::StatusCode::UNAUTHORIZED)
            .unwrap()
            .contains("HTTP 401"));
        assert!(evaluar_estado_prueba_proxy(reqwest::StatusCode::PROXY_AUTHENTICATION_REQUIRED).is_err());
        assert!(evaluar_estado_prueba_proxy(reqwest::StatusCode::BAD_GATEWAY).is_err());
    }
}
