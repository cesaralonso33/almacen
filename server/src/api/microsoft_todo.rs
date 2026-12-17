use std::time::Duration;

use axum::{extract::State, http::header, Json};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{api::entrada::ApiJson, audit, auth::AuthUser, error::ApiError, AppState};

const CLAVE: &str = "MICROSOFT_TODO";
const GRAPH_PREDETERMINADO: &str = "https://graph.microsoft.com/v1.0";
const OAUTH_PREDETERMINADO: &str = "https://login.microsoftonline.com";
const SCOPE: &str = "Tasks.ReadWrite offline_access User.Read";
const LIMITE_ADJUNTO_SIMPLE: usize = 3 * 1024 * 1024;
const TAMANO_BLOQUE: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ConfigTodo {
    tenant: String,
    client_id: String,
    client_secret: String,
    list_id: String,
    graph_url: String,
    oauth_url: String,
    refresh_token: String,
    activo: bool,
    cuenta: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicrosoftTodoInput {
    #[serde(default)]
    pub tenant: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub list_id: String,
    #[serde(default)]
    pub activo: bool,
    #[serde(default)]
    pub graph_url: Option<String>,
    #[serde(default)]
    pub oauth_url: Option<String>,
}

pub struct MicrosoftTodo {
    cliente: reqwest::Client,
    config: ConfigTodo,
    access_token: String,
    pub list_id: String,
}

fn exigir_admin(user: &AuthUser) -> Result<(), ApiError> {
    user.exigir("admin:integraciones")?;
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede configurar Microsoft To Do",
        ));
    }
    Ok(())
}

fn url_valida(valor: String, campo: &str) -> Result<String, ApiError> {
    let url = valor.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        return Err(ApiError::solicitud_invalida(format!(
            "La URL de {campo} es obligatoria"
        )));
    }
    if url.len() > 500 || !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ApiError::solicitud_invalida(format!(
            "La URL de {campo} debe iniciar con http:// o https:// y tener máximo 500 caracteres"
        )));
    }
    Ok(url)
}

fn tenant_valido(valor: &str) -> Result<String, ApiError> {
    let tenant = valor.trim();
    let tenant = if tenant.is_empty() { "common" } else { tenant };
    if tenant.len() > 100
        || !tenant
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(ApiError::solicitud_invalida(
            "El inquilino (tenant) de Microsoft no es válido",
        ));
    }
    Ok(tenant.to_string())
}

fn cadena_o_vacia(valor: &Value, clave: &str) -> String {
    valor
        .get(clave)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

fn cadena_o(valor: &Value, clave: &str, predeterminado: &str) -> String {
    let encontrada = cadena_o_vacia(valor, clave);
    if encontrada.is_empty() {
        predeterminado.to_string()
    } else {
        encontrada
    }
}

fn objeto(valor: Value) -> Value {
    if valor.is_object() {
        valor
    } else {
        json!({})
    }
}

fn limpiar_dispositivo(credenciales: &mut Value) {
    if let Some(mapa) = credenciales.as_object_mut() {
        mapa.remove("device_code");
        mapa.remove("device_code_expira");
        mapa.remove("device_code_intervalo");
    }
}

fn cliente_http() -> Result<reqwest::Client, ApiError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| {
            ApiError::interno(format!("No se pudo inicializar el cliente HTTP: {error}"))
        })
}

fn formulario(pares: &[(&str, &str)]) -> String {
    let mut serializador = url::form_urlencoded::Serializer::new(String::new());
    for (clave, valor) in pares {
        serializador.append_pair(clave, valor);
    }
    serializador.finish()
}

fn oauth_endpoint(config: &ConfigTodo, sufijo: &str) -> String {
    format!(
        "{}/{}/oauth2/v2.0/{}",
        config.oauth_url.trim_end_matches('/'),
        config.tenant,
        sufijo
    )
}

async fn leer_error(respuesta: reqwest::Response) -> String {
    let estado = respuesta.status();
    let texto = respuesta.text().await.unwrap_or_default();
    let detalle = serde_json::from_str::<Value>(&texto)
        .ok()
        .and_then(|valor| {
            valor
                .pointer("/error_description")
                .and_then(Value::as_str)
                .or_else(|| valor.pointer("/error/message").and_then(Value::as_str))
                .or_else(|| valor.get("error").and_then(Value::as_str))
                .map(str::to_string)
        })
        .unwrap_or_else(|| texto.trim().to_string());
    let recorte: String = detalle.chars().take(300).collect();
    if recorte.is_empty() {
        format!("HTTP {estado}")
    } else {
        format!("HTTP {estado}: {recorte}")
    }
}

fn pista_oauth(detalle: &str) -> Option<&'static str> {
    let texto = detalle.to_lowercase();
    if texto.contains("aadsts7000215") {
        Some("El secreto del cliente configurado no es válido (puede haber capturado el ID en lugar del valor). En el flujo de código de dispositivo no se usa secreto; puede dejarlo vacío o eliminarlo.")
    } else if texto.contains("aadsts7000218") {
        Some("Habilite \"Permitir flujos de cliente público\" (Allow public client flows) en Autenticación de la aplicación de Microsoft Entra ID y vuelva a intentar.")
    } else if texto.contains("aadsts700016") || texto.contains("invalid_client") {
        Some("Verifique el Directorio (tenant) y el ID de aplicación; si la aplicación es confidencial, capture el secreto del cliente.")
    } else if texto.contains("aadsts65001")
        || texto.contains("consent_required")
        || texto.contains("invalid_scope")
    {
        Some("Conceda consentimiento a los permisos delegados Tasks.ReadWrite, User.Read y offline_access en Microsoft Entra ID.")
    } else if texto.contains("expired_token") || texto.contains("bad_verification_code") {
        Some("El código expiró o no es válido; haga clic en \"Conectar cuenta\" para generar uno nuevo.")
    } else if texto.contains("authorization_declined") {
        Some("La autorización fue rechazada en el navegador. Vuelva a intentarlo y acepte los permisos.")
    } else {
        None
    }
}

async fn cargar_config(app: &AppState) -> Result<ConfigTodo, ApiError> {
    let fila: Option<(String, bool, Value, Value)> = sqlx::query_as(
        "SELECT token, activo, config, credenciales FROM integraciones WHERE clave=$1",
    )
    .bind(CLAVE)
    .fetch_optional(&app.db)
    .await?;
    let Some((token, activo, config, credenciales)) = fila else {
        return Err(ApiError::conflicto(
            "La integración con Microsoft To Do no está inicializada",
        ));
    };
    Ok(ConfigTodo {
        tenant: tenant_valido(&cadena_o(&config, "tenant", "common"))
            .unwrap_or_else(|_| "common".to_string()),
        client_id: cadena_o_vacia(&config, "client_id"),
        client_secret: token.trim().to_string(),
        list_id: cadena_o_vacia(&config, "list_id"),
        graph_url: cadena_o(&config, "graph_url", GRAPH_PREDETERMINADO)
            .trim_end_matches('/')
            .to_string(),
        oauth_url: cadena_o(&config, "oauth_url", OAUTH_PREDETERMINADO)
            .trim_end_matches('/')
            .to_string(),
        refresh_token: cadena_o_vacia(&credenciales, "refresh_token"),
        activo,
        cuenta: cadena_o_vacia(&config, "cuenta"),
    })
}

fn respuesta_publica(config: &ConfigTodo) -> Value {
    json!({
        "tenant": &config.tenant,
        "client_id": &config.client_id,
        "client_secret_configurado": !config.client_secret.is_empty(),
        "list_id": &config.list_id,
        "graph_url": &config.graph_url,
        "oauth_url": &config.oauth_url,
        "activo": config.activo,
        "conectado": !config.refresh_token.is_empty(),
        "cuenta": if config.cuenta.is_empty() { None } else { Some(&config.cuenta) },
    })
}

pub async fn obtener(State(app): State<AppState>, user: AuthUser) -> Result<Json<Value>, ApiError> {
    exigir_admin(&user)?;
    let config = cargar_config(&app).await?;
    Ok(Json(respuesta_publica(&config)))
}

pub async fn guardar(
    State(app): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<MicrosoftTodoInput>,
) -> Result<Json<Value>, ApiError> {
    exigir_admin(&user)?;
    let tenant = tenant_valido(&input.tenant)?;
    let client_id = input.client_id.trim().to_string();
    if client_id.len() > 200 {
        return Err(ApiError::solicitud_invalida(
            "El Client ID de Microsoft es demasiado largo",
        ));
    }
    let list_id = input.list_id.trim().to_string();
    if list_id.len() > 300 || list_id.contains('/') {
        return Err(ApiError::solicitud_invalida(
            "El identificador de la lista de Microsoft To Do no es válido",
        ));
    }
    let graph_url = match input.graph_url {
        Some(valor) if !valor.trim().is_empty() => url_valida(valor, "Microsoft Graph")?,
        _ => GRAPH_PREDETERMINADO.to_string(),
    };
    let oauth_url = match input.oauth_url {
        Some(valor) if !valor.trim().is_empty() => url_valida(valor, "Microsoft OAuth")?,
        _ => OAUTH_PREDETERMINADO.to_string(),
    };
    let secreto = input
        .client_secret
        .map(|valor| valor.trim().to_string())
        .filter(|valor| !valor.is_empty());
    let actual = cargar_config(&app).await?;
    let cambio_cliente = actual.tenant != tenant || actual.client_id != client_id;

    let mut tx = app.db.begin().await?;
    let fila: (Value, Value) =
        sqlx::query_as("SELECT config, credenciales FROM integraciones WHERE clave=$1 FOR UPDATE")
            .bind(CLAVE)
            .fetch_one(&mut *tx)
            .await?;
    let credenciales = if cambio_cliente {
        json!({})
    } else {
        objeto(fila.1)
    };
    let cuenta = if cambio_cliente {
        String::new()
    } else {
        actual.cuenta.clone()
    };
    let config = json!({
        "tenant": &tenant,
        "client_id": &client_id,
        "list_id": &list_id,
        "graph_url": &graph_url,
        "oauth_url": &oauth_url,
        "cuenta": &cuenta,
    });
    sqlx::query(
        "UPDATE integraciones
         SET url=$2,
             token=CASE WHEN $3::text IS NULL THEN token ELSE $3 END,
             activo=$4,
             config=$5,
             credenciales=$6,
             actualizado_en=now(),
             actualizado_por=$7
         WHERE clave=$1",
    )
    .bind(CLAVE)
    .bind(&graph_url)
    .bind(secreto)
    .bind(input.activo)
    .bind(&config)
    .bind(&credenciales)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::registrar(
        &mut tx,
        Some(user.id),
        "admin.microsoft_todo.guardar",
        "integraciones",
        Uuid::nil(),
        "EXITO",
        json!({
            "tenant": &tenant,
            "activo": input.activo,
            "conectado": !cambio_cliente && !actual.refresh_token.is_empty(),
        }),
    )
    .await?;
    tx.commit().await?;

    let nueva = cargar_config(&app).await?;
    Ok(Json(respuesta_publica(&nueva)))
}

pub async fn iniciar_dispositivo(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    exigir_admin(&user)?;
    let config = cargar_config(&app).await?;
    if !config.activo {
        return Err(ApiError::conflicto(
            "Active la integración con Microsoft To Do antes de conectar la cuenta",
        ));
    }
    if config.client_id.is_empty() {
        return Err(ApiError::conflicto(
            "Capture el Client ID de Microsoft antes de conectar la cuenta",
        ));
    }
    let cliente = cliente_http()?;
    let cuerpo = formulario(&[("client_id", &config.client_id), ("scope", SCOPE)]);
    let respuesta = cliente
        .post(oauth_endpoint(&config, "devicecode"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(cuerpo)
        .send()
        .await
        .map_err(|error| {
            ApiError::interno(format!("No se pudo conectar con Microsoft: {error}"))
        })?;
    if !respuesta.status().is_success() {
        let detalle = leer_error(respuesta).await;
        let mensaje = match pista_oauth(&detalle) {
            Some(pista) => format!("Microsoft rechazó la solicitud de código: {detalle}. {pista}"),
            None => format!("Microsoft rechazó la solicitud de código: {detalle}"),
        };
        return Err(ApiError::solicitud_invalida(mensaje));
    }
    let datos: Value = respuesta
        .json()
        .await
        .map_err(|error| ApiError::interno(format!("Respuesta inválida de Microsoft: {error}")))?;
    let device_code = datos["device_code"].as_str().unwrap_or("").to_string();
    let user_code = datos["user_code"].as_str().unwrap_or("").to_string();
    let verification_uri = datos["verification_uri"].as_str().unwrap_or("").to_string();
    let message = datos["message"].as_str().unwrap_or("").to_string();
    let expires_in = datos["expires_in"].as_i64().unwrap_or(900);
    let interval = datos["interval"].as_i64().unwrap_or(5).max(1);
    if device_code.is_empty() || user_code.is_empty() || verification_uri.is_empty() {
        return Err(ApiError::interno(
            "Microsoft no devolvió el código de verificación del dispositivo",
        ));
    }

    let mut tx = app.db.begin().await?;
    let fila: (Value, Value) =
        sqlx::query_as("SELECT config, credenciales FROM integraciones WHERE clave=$1 FOR UPDATE")
            .bind(CLAVE)
            .fetch_one(&mut *tx)
            .await?;
    let mut credenciales = objeto(fila.1);
    credenciales["device_code"] = json!(device_code);
    credenciales["device_code_expira"] = json!(Utc::now().timestamp() + expires_in);
    credenciales["device_code_intervalo"] = json!(interval);
    sqlx::query("UPDATE integraciones SET credenciales=$2 WHERE clave=$1")
        .bind(CLAVE)
        .bind(&credenciales)
        .execute(&mut *tx)
        .await?;
    audit::registrar(
        &mut tx,
        Some(user.id),
        "admin.microsoft_todo.dispositivo.iniciar",
        "integraciones",
        Uuid::nil(),
        "EXITO",
        json!({}),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(json!({
        "user_code": user_code,
        "verification_uri": verification_uri,
        "message": message,
        "expires_in": expires_in,
        "interval": interval,
    })))
}

async fn guardar_credenciales(
    app: &AppState,
    user_id: Option<Uuid>,
    config: Option<Value>,
    credenciales: &Value,
    accion: &str,
) -> Result<(), ApiError> {
    let mut tx = app.db.begin().await?;
    if let Some(config) = config {
        sqlx::query(
            "UPDATE integraciones
             SET config=$2, credenciales=$3, actualizado_en=now(), actualizado_por=$4
             WHERE clave=$1",
        )
        .bind(CLAVE)
        .bind(config)
        .bind(credenciales)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE integraciones
             SET credenciales=$2, actualizado_en=now(), actualizado_por=$3
             WHERE clave=$1",
        )
        .bind(CLAVE)
        .bind(credenciales)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(actor) = user_id {
        audit::registrar(
            &mut tx,
            Some(actor),
            accion,
            "integraciones",
            Uuid::nil(),
            "EXITO",
            json!({}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn obtener_cuenta(config: &ConfigTodo, access_token: &str) -> Result<String, ApiError> {
    let cliente = cliente_http()?;
    let respuesta = cliente
        .get(format!(
            "{}/me?$select=displayName,userPrincipalName",
            config.graph_url.trim_end_matches('/')
        ))
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|error| ApiError::interno(format!("No se pudo consultar el perfil: {error}")))?;
    if !respuesta.status().is_success() {
        return Err(ApiError::interno(format!(
            "No se pudo consultar el perfil de Microsoft: {}",
            leer_error(respuesta).await
        )));
    }
    let datos: Value = respuesta.json().await.map_err(|error| {
        ApiError::interno(format!(
            "Respuesta inválida del perfil de Microsoft: {error}"
        ))
    })?;
    let nombre = datos["displayName"].as_str().unwrap_or("").trim();
    let correo = datos["userPrincipalName"].as_str().unwrap_or("").trim();
    Ok(match (nombre.is_empty(), correo.is_empty()) {
        (false, false) => format!("{nombre} ({correo})"),
        (false, true) => nombre.to_string(),
        (true, false) => correo.to_string(),
        (true, true) => "Cuenta de Microsoft".to_string(),
    })
}

pub async fn completar_dispositivo(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    exigir_admin(&user)?;
    let config = cargar_config(&app).await?;
    let fila: (Value, Value) =
        sqlx::query_as("SELECT config, credenciales FROM integraciones WHERE clave=$1")
            .bind(CLAVE)
            .fetch_one(&app.db)
            .await?;
    let config_json = objeto(fila.0);
    let mut credenciales = objeto(fila.1);
    let device_code = cadena_o_vacia(&credenciales, "device_code");
    if device_code.is_empty() {
        return Err(ApiError::conflicto(
            "No hay una conexión pendiente con Microsoft To Do. Inicie la conexión nuevamente",
        ));
    }
    let expira = credenciales
        .get("device_code_expira")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if expira > 0 && Utc::now().timestamp() > expira {
        limpiar_dispositivo(&mut credenciales);
        guardar_credenciales(
            &app,
            Some(user.id),
            None,
            &credenciales,
            "admin.microsoft_todo.dispositivo.expirado",
        )
        .await?;
        return Err(ApiError::solicitud_invalida(
            "El código de verificación de Microsoft expiró; inicie la conexión nuevamente",
        ));
    }

    let cliente = cliente_http()?;
    let pares = vec![
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("client_id", config.client_id.as_str()),
        ("device_code", device_code.as_str()),
    ];
    let cuerpo = formulario(&pares);
    let respuesta = cliente
        .post(oauth_endpoint(&config, "token"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(cuerpo)
        .send()
        .await
        .map_err(|error| {
            ApiError::interno(format!("No se pudo conectar con Microsoft: {error}"))
        })?;
    let exito = respuesta.status().is_success();
    let texto = respuesta.text().await.unwrap_or_default();
    let datos: Value = serde_json::from_str(&texto).unwrap_or_else(|_| {
        json!({
            "error_description": texto.trim().chars().take(300).collect::<String>()
        })
    });
    if !exito {
        let error = datos["error"].as_str().unwrap_or("");
        if error == "authorization_pending" || error == "slow_down" {
            let mensaje = datos["error_description"]
                .as_str()
                .unwrap_or("Esperando la autorización en Microsoft...");
            return Ok(Json(json!({
                "conectado": false,
                "estado": "pendiente",
                "mensaje": mensaje,
            })));
        }
        limpiar_dispositivo(&mut credenciales);
        guardar_credenciales(
            &app,
            Some(user.id),
            None,
            &credenciales,
            "admin.microsoft_todo.dispositivo.error",
        )
        .await?;
        let detalle = datos["error_description"]
            .as_str()
            .or_else(|| datos["error"].as_str())
            .unwrap_or("Error al conectar con Microsoft");
        let recorte: String = detalle.chars().take(300).collect();
        let mensaje = match pista_oauth(&recorte) {
            Some(pista) => {
                format!("No se pudo conectar con Microsoft To Do: {recorte}. {pista}")
            }
            None => format!("No se pudo conectar con Microsoft To Do: {recorte}"),
        };
        return Err(ApiError::solicitud_invalida(mensaje));
    }

    let access_token = datos["access_token"]
        .as_str()
        .filter(|valor| !valor.is_empty())
        .unwrap_or("")
        .to_string();
    let refresh_token = datos["refresh_token"]
        .as_str()
        .filter(|valor| !valor.is_empty())
        .ok_or_else(|| {
            ApiError::interno(
                "Microsoft no devolvió un token de actualización; verifique el permiso offline_access",
            )
        })?
        .to_string();
    let cuenta = match access_token.is_empty() {
        false => obtener_cuenta(&config, &access_token)
            .await
            .unwrap_or_else(|_| String::new()),
        true => String::new(),
    };
    limpiar_dispositivo(&mut credenciales);
    credenciales["refresh_token"] = json!(refresh_token);
    let mut config_actualizada = config_json;
    if !cuenta.is_empty() {
        config_actualizada["cuenta"] = json!(cuenta);
    }
    guardar_credenciales(
        &app,
        Some(user.id),
        Some(config_actualizada),
        &credenciales,
        "admin.microsoft_todo.conectar",
    )
    .await?;
    let actual = cargar_config(&app).await?;
    Ok(Json(json!({
        "conectado": true,
        "cuenta": if actual.cuenta.is_empty() { None } else { Some(actual.cuenta) },
    })))
}

pub async fn desconectar(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    exigir_admin(&user)?;
    let fila: (Value, Value) =
        sqlx::query_as("SELECT config, credenciales FROM integraciones WHERE clave=$1")
            .bind(CLAVE)
            .fetch_one(&app.db)
            .await?;
    let mut credenciales = objeto(fila.1);
    if let Some(mapa) = credenciales.as_object_mut() {
        mapa.remove("refresh_token");
    }
    limpiar_dispositivo(&mut credenciales);
    let mut config = objeto(fila.0);
    if let Some(mapa) = config.as_object_mut() {
        mapa.remove("cuenta");
    }
    guardar_credenciales(
        &app,
        Some(user.id),
        Some(config),
        &credenciales,
        "admin.microsoft_todo.desconectar",
    )
    .await?;
    let actual = cargar_config(&app).await?;
    Ok(Json(respuesta_publica(&actual)))
}

async fn refrescar_token(
    app: &AppState,
    cliente: &reqwest::Client,
    config: &ConfigTodo,
) -> Result<String, ApiError> {
    if config.refresh_token.is_empty() {
        return Err(ApiError::conflicto(
            "Microsoft To Do no está conectado; conéctelo desde Configuración",
        ));
    }
    let pares = vec![
        ("grant_type", "refresh_token"),
        ("client_id", config.client_id.as_str()),
        ("refresh_token", config.refresh_token.as_str()),
        ("scope", SCOPE),
    ];
    let cuerpo = formulario(&pares);
    let respuesta = cliente
        .post(oauth_endpoint(config, "token"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(cuerpo)
        .send()
        .await
        .map_err(|error| {
            ApiError::interno(format!("No se pudo conectar con Microsoft: {error}"))
        })?;
    let exito = respuesta.status().is_success();
    let texto = respuesta.text().await.unwrap_or_default();
    let datos: Value = serde_json::from_str(&texto).unwrap_or_else(|_| json!({}));
    if !exito {
        let error = datos["error"].as_str().unwrap_or("");
        if error == "invalid_grant" {
            let _ = sqlx::query(
                "UPDATE integraciones
                 SET credenciales = credenciales - 'refresh_token',
                     config = config - 'cuenta',
                     actualizado_en=now()
                 WHERE clave=$1",
            )
            .bind(CLAVE)
            .execute(&app.db)
            .await;
            return Err(ApiError::conflicto(
                "La conexión con Microsoft To Do expiró o fue revocada; vuelva a conectar desde Configuración",
            ));
        }
        let detalle = datos["error_description"]
            .as_str()
            .or_else(|| datos["error"].as_str())
            .unwrap_or("Error al renovar el acceso");
        let recorte: String = detalle.chars().take(300).collect();
        let mensaje = match pista_oauth(&recorte) {
            Some(pista) => format!("Microsoft rechazó la renovación del token: {recorte}. {pista}"),
            None => format!("Microsoft rechazó la renovación del token: {recorte}"),
        };
        return Err(ApiError::interno(mensaje));
    }
    let access_token = datos["access_token"]
        .as_str()
        .filter(|valor| !valor.is_empty())
        .unwrap_or("")
        .to_string();
    if access_token.is_empty() {
        return Err(ApiError::interno(
            "Microsoft no devolvió un token de acceso",
        ));
    }
    if let Some(nuevo_refresh) = datos["refresh_token"]
        .as_str()
        .filter(|valor| !valor.is_empty())
    {
        let _ = sqlx::query(
            "UPDATE integraciones
             SET credenciales = jsonb_set(credenciales, '{refresh_token}', to_jsonb($2::text), true),
                 actualizado_en=now()
             WHERE clave=$1",
        )
        .bind(CLAVE)
        .bind(nuevo_refresh)
        .execute(&app.db)
        .await;
    }
    Ok(access_token)
}

async fn resolver_lista(
    cliente: &reqwest::Client,
    config: &ConfigTodo,
    access_token: &str,
) -> Result<String, ApiError> {
    if !config.list_id.is_empty() {
        return Ok(config.list_id.clone());
    }
    let respuesta = cliente
        .get(format!(
            "{}/me/todo/lists?$top=50&$select=id,displayName,wellknownListName",
            config.graph_url.trim_end_matches('/')
        ))
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|error| {
            ApiError::interno(format!("No se pudo conectar con Microsoft Graph: {error}"))
        })?;
    if !respuesta.status().is_success() {
        return Err(ApiError::interno(format!(
            "No se pudieron consultar las listas de Microsoft To Do: {}",
            leer_error(respuesta).await
        )));
    }
    let datos: Value = respuesta.json().await.map_err(|error| {
        ApiError::interno(format!("Respuesta inválida de Microsoft Graph: {error}"))
    })?;
    let listas = datos["value"].as_array().cloned().unwrap_or_default();
    let predeterminada = listas
        .iter()
        .find(|lista| lista["wellknownListName"].as_str() == Some("defaultList"))
        .or_else(|| listas.first())
        .and_then(|lista| lista["id"].as_str())
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    predeterminada.ok_or_else(|| {
        ApiError::conflicto(
            "No se encontró una lista en Microsoft To Do; capture el ID de una lista en Configuración",
        )
    })
}

pub async fn configuracion_activa(app: &AppState) -> Result<Option<ConfigTodo>, ApiError> {
    let config = cargar_config(app).await?;
    if !config.activo || config.client_id.is_empty() || config.refresh_token.is_empty() {
        return Ok(None);
    }
    Ok(Some(config))
}

pub async fn cliente_graph(app: &AppState) -> Result<MicrosoftTodo, ApiError> {
    let config = cargar_config(app).await?;
    if !config.activo {
        return Err(ApiError::conflicto(
            "La integración con Microsoft To Do está inactiva",
        ));
    }
    if config.client_id.is_empty() {
        return Err(ApiError::conflicto(
            "Falta configurar el Client ID de Microsoft To Do",
        ));
    }
    if config.refresh_token.is_empty() {
        return Err(ApiError::conflicto(
            "Microsoft To Do no está conectado; conéctelo desde Configuración",
        ));
    }
    let cliente = cliente_http()?;
    let access_token = refrescar_token(app, &cliente, &config).await?;
    let list_id = resolver_lista(&cliente, &config, &access_token).await?;
    Ok(MicrosoftTodo {
        cliente,
        config,
        access_token,
        list_id,
    })
}

impl MicrosoftTodo {
    fn url_graph(&self, ruta: &str) -> String {
        format!("{}{}", self.config.graph_url.trim_end_matches('/'), ruta)
    }

    async fn error_contexto(respuesta: reqwest::Response, contexto: &str) -> String {
        format!("{contexto}: {}", leer_error(respuesta).await)
    }

    pub async fn crear_tarea(
        &self,
        list_id: &str,
        titulo: &str,
        descripcion: &str,
    ) -> Result<String, String> {
        let respuesta = self
            .cliente
            .post(self.url_graph(&format!("/me/todo/lists/{list_id}/tasks")))
            .bearer_auth(&self.access_token)
            .json(&json!({
                "title": titulo,
                "body": {
                    "content": descripcion,
                    "contentType": "text"
                }
            }))
            .send()
            .await
            .map_err(|error| format!("No se pudo conectar con Microsoft Graph: {error}"))?;
        if !respuesta.status().is_success() {
            return Err(Self::error_contexto(
                respuesta,
                "No se pudo crear la tarea en Microsoft To Do",
            )
            .await);
        }
        let datos: Value = respuesta
            .json()
            .await
            .map_err(|error| format!("Respuesta inválida de Microsoft Graph: {error}"))?;
        datos["id"]
            .as_str()
            .filter(|valor| !valor.is_empty())
            .map(str::to_string)
            .ok_or_else(|| "Microsoft To Do no devolvió el identificador de la tarea".to_string())
    }

    pub async fn actualizar_tarea(
        &self,
        list_id: &str,
        task_id: &str,
        titulo: &str,
        descripcion: &str,
    ) -> Result<bool, String> {
        let respuesta = self
            .cliente
            .patch(self.url_graph(&format!("/me/todo/lists/{list_id}/tasks/{task_id}")))
            .bearer_auth(&self.access_token)
            .json(&json!({
                "title": titulo,
                "body": {
                    "content": descripcion,
                    "contentType": "text"
                }
            }))
            .send()
            .await
            .map_err(|error| format!("No se pudo conectar con Microsoft Graph: {error}"))?;
        if respuesta.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(false);
        }
        if !respuesta.status().is_success() {
            return Err(Self::error_contexto(
                respuesta,
                "No se pudo actualizar la tarea en Microsoft To Do",
            )
            .await);
        }
        Ok(true)
    }

    pub async fn eliminar_tarea(&self, list_id: &str, task_id: &str) -> Result<(), String> {
        let respuesta = self
            .cliente
            .delete(self.url_graph(&format!("/me/todo/lists/{list_id}/tasks/{task_id}")))
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(|error| format!("No se pudo conectar con Microsoft Graph: {error}"))?;
        if respuesta.status().is_success() || respuesta.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        Err(
            Self::error_contexto(respuesta, "No se pudo eliminar la tarea en Microsoft To Do")
                .await,
        )
    }

    pub async fn adjuntar_archivo(
        &self,
        list_id: &str,
        task_id: &str,
        nombre: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<String, String> {
        if bytes.len() <= LIMITE_ADJUNTO_SIMPLE {
            let respuesta = self
                .cliente
                .post(self.url_graph(&format!(
                    "/me/todo/lists/{list_id}/tasks/{task_id}/attachments"
                )))
                .bearer_auth(&self.access_token)
                .json(&json!({
                    "@odata.type": "#microsoft.graph.taskFileAttachment",
                    "name": nombre,
                    "contentBytes": STANDARD.encode(bytes),
                    "contentType": mime,
                }))
                .send()
                .await
                .map_err(|error| format!("No se pudo conectar con Microsoft Graph: {error}"))?;
            if !respuesta.status().is_success() {
                return Err(Self::error_contexto(
                    respuesta,
                    "No se pudo adjuntar el archivo en Microsoft To Do",
                )
                .await);
            }
            let datos: Value = respuesta
                .json()
                .await
                .map_err(|error| format!("Respuesta inválida de Microsoft Graph: {error}"))?;
            return datos["id"]
                .as_str()
                .filter(|valor| !valor.is_empty())
                .map(str::to_string)
                .ok_or_else(|| {
                    "Microsoft To Do no devolvió el identificador del adjunto".to_string()
                });
        }

        let respuesta = self
            .cliente
            .post(self.url_graph(&format!(
                "/me/todo/lists/{list_id}/tasks/{task_id}/attachments/createUploadSession"
            )))
            .bearer_auth(&self.access_token)
            .json(&json!({
                "attachmentInfo": {
                    "attachmentType": "file",
                    "name": nombre,
                    "size": bytes.len(),
                }
            }))
            .send()
            .await
            .map_err(|error| format!("No se pudo conectar con Microsoft Graph: {error}"))?;
        if !respuesta.status().is_success() {
            return Err(Self::error_contexto(
                respuesta,
                "No se pudo iniciar la carga del archivo a Microsoft To Do",
            )
            .await);
        }
        let sesion: Value = respuesta
            .json()
            .await
            .map_err(|error| format!("Respuesta inválida de Microsoft Graph: {error}"))?;
        let upload_url = sesion["uploadUrl"]
            .as_str()
            .filter(|valor| !valor.is_empty())
            .ok_or_else(|| "Microsoft Graph no devolvió la URL de carga del archivo".to_string())?;

        let mut inicio = 0;
        let mut ultimo: Option<Value> = None;
        while inicio < bytes.len() {
            let fin = (inicio + TAMANO_BLOQUE).min(bytes.len());
            let bloque = bytes[inicio..fin].to_vec();
            let respuesta = self
                .cliente
                .put(upload_url)
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {}-{}/{}", inicio, fin - 1, bytes.len()),
                )
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(bloque)
                .send()
                .await
                .map_err(|error| {
                    format!("No se pudo subir el archivo a Microsoft Graph: {error}")
                })?;
            if !respuesta.status().is_success() {
                return Err(Self::error_contexto(
                    respuesta,
                    "No se pudo subir el archivo adjunto a Microsoft To Do",
                )
                .await);
            }
            if let Ok(valor) = respuesta.json::<Value>().await {
                ultimo = Some(valor);
            }
            inicio = fin;
        }
        ultimo
            .as_ref()
            .and_then(|valor| valor["id"].as_str())
            .filter(|valor| !valor.is_empty())
            .map(str::to_string)
            .ok_or_else(|| "Microsoft To Do no devolvió el identificador del adjunto".to_string())
    }

    pub async fn eliminar_adjunto(
        &self,
        list_id: &str,
        task_id: &str,
        attachment_id: &str,
    ) -> Result<(), String> {
        let respuesta = self
            .cliente
            .delete(self.url_graph(&format!(
                "/me/todo/lists/{list_id}/tasks/{task_id}/attachments/{attachment_id}"
            )))
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(|error| format!("No se pudo conectar con Microsoft Graph: {error}"))?;
        if respuesta.status().is_success() || respuesta.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        Err(Self::error_contexto(
            respuesta,
            "No se pudo eliminar el adjunto en Microsoft To Do",
        )
        .await)
    }
}

pub async fn probar(State(app): State<AppState>, user: AuthUser) -> Result<Json<Value>, ApiError> {
    exigir_admin(&user)?;
    let config = cargar_config(&app).await?;
    if config.refresh_token.is_empty() {
        return Err(ApiError::conflicto(
            "Microsoft To Do no está conectado; conecte la cuenta primero",
        ));
    }
    let cliente = cliente_http()?;
    let access_token = refrescar_token(&app, &cliente, &config).await?;
    let respuesta = cliente
        .get(format!(
            "{}/me/todo/lists?$top=100&$select=id,displayName,wellknownListName",
            config.graph_url.trim_end_matches('/')
        ))
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|error| {
            ApiError::interno(format!("No se pudo conectar con Microsoft Graph: {error}"))
        })?;
    if !respuesta.status().is_success() {
        return Err(ApiError::interno(format!(
            "No se pudieron consultar las listas de Microsoft To Do: {}",
            leer_error(respuesta).await
        )));
    }
    let datos: Value = respuesta.json().await.map_err(|error| {
        ApiError::interno(format!("Respuesta inválida de Microsoft Graph: {error}"))
    })?;
    let listas: Vec<Value> = datos["value"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|lista| {
            let id = lista["id"].as_str()?;
            Some(json!({
                "id": id,
                "nombre": lista["displayName"].as_str().unwrap_or("Lista"),
                "predeterminada": lista["wellknownListName"].as_str() == Some("defaultList"),
            }))
        })
        .collect();
    Ok(Json(json!({
        "ok": true,
        "cuenta": if config.cuenta.is_empty() { None } else { Some(config.cuenta) },
        "listas": listas,
    })))
}
