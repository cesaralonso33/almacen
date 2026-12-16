use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, StatusCode},
    response::Response,
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    api::entrada::{ApiJson, ApiQuery},
    api::microsoft_todo::{self, MicrosoftTodo},
    audit,
    auth::AuthUser,
    error::ApiError,
    AppState,
};

const LIMITE_ARCHIVO: usize = 8 * 1024 * 1024;
const CAMPOS_DOCUMENTO: &str = "id, titulo, descripcion, archivo_nombre, archivo_mime, \
    archivo_tamano, archivo_version, microsoft_task_id, microsoft_list_id, \
    sync_estado, sync_error, sincronizado_en, creado_en, actualizado_en";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentoFiltro {
    pub buscar: Option<String>,
    pub sync_estado: Option<String>,
    pub pagina: Option<i64>,
    pub tamano: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchivoInput {
    pub nombre: String,
    #[serde(default = "mime_predeterminado")]
    pub mime: String,
    pub contenido_base64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentoInput {
    pub titulo: String,
    #[serde(default)]
    pub descripcion: String,
    pub archivo: Option<ArchivoInput>,
}

fn mime_predeterminado() -> String {
    "application/octet-stream".to_string()
}

struct ArchivoValidado {
    nombre: String,
    mime: String,
    contenido: Vec<u8>,
}

struct DatosDocumento {
    titulo: String,
    descripcion: String,
    archivo: Option<ArchivoValidado>,
}

#[derive(sqlx::FromRow)]
struct FilaDocumento {
    id: Uuid,
    titulo: String,
    descripcion: String,
    archivo_nombre: Option<String>,
    archivo_mime: Option<String>,
    archivo_tamano: Option<i32>,
    archivo_version: i32,
    microsoft_task_id: Option<String>,
    microsoft_list_id: Option<String>,
    sync_estado: String,
    sync_error: Option<String>,
    sincronizado_en: Option<DateTime<Utc>>,
    creado_en: DateTime<Utc>,
    actualizado_en: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct FilaSync {
    titulo: String,
    descripcion: String,
    archivo_nombre: Option<String>,
    archivo_mime: Option<String>,
    archivo_contenido: Option<Vec<u8>>,
    archivo_version: i32,
    microsoft_task_id: Option<String>,
    microsoft_list_id: Option<String>,
    microsoft_attachment_id: Option<String>,
    microsoft_attachment_version: Option<i32>,
}

fn limpiar_nombre_archivo(valor: &str) -> String {
    let base = valor.rsplit(['/', '\\']).next().unwrap_or(valor);
    let limpio: String = base
        .chars()
        .filter(|caracter| !caracter.is_control() && *caracter != '"')
        .collect();
    let limpio: String = limpio.trim().chars().take(200).collect();
    if limpio.is_empty() {
        "documento".to_string()
    } else {
        limpio
    }
}

fn mime_seguro(valor: &str) -> String {
    let mime = valor.trim().to_ascii_lowercase();
    let permitido = [
        "application/pdf",
        "image/jpeg",
        "image/png",
        "image/gif",
        "image/webp",
        "text/plain",
        "text/csv",
        "application/msword",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "application/vnd.ms-excel",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "application/vnd.ms-powerpoint",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "application/zip",
        "application/octet-stream",
    ];
    if permitido.contains(&mime.as_str()) {
        mime
    } else {
        "application/octet-stream".to_string()
    }
}

fn validar_archivo(archivo: ArchivoInput) -> Result<ArchivoValidado, ApiError> {
    let contenido = STANDARD
        .decode(archivo.contenido_base64.as_bytes())
        .map_err(|_| {
            ApiError::solicitud_invalida("El contenido del archivo no es base64 válido")
        })?;
    if contenido.is_empty() || contenido.len() > LIMITE_ARCHIVO {
        return Err(ApiError::inprocesable(
            "El archivo debe pesar entre 1 byte y 8 MiB",
        ));
    }
    let nombre = limpiar_nombre_archivo(&archivo.nombre);
    let mime = mime_seguro(&archivo.mime);
    Ok(ArchivoValidado {
        nombre,
        mime,
        contenido,
    })
}

fn validar_documento(input: DocumentoInput) -> Result<DatosDocumento, ApiError> {
    let titulo = input.titulo.trim().to_string();
    if titulo.is_empty() || titulo.chars().count() > 200 {
        return Err(ApiError::inprocesable(
            "El título es obligatorio y debe tener máximo 200 caracteres",
        ));
    }
    let descripcion = input.descripcion.trim().to_string();
    if descripcion.chars().count() > 4000 {
        return Err(ApiError::inprocesable(
            "La descripción debe tener máximo 4000 caracteres",
        ));
    }
    let archivo = match input.archivo {
        Some(archivo) => Some(validar_archivo(archivo)?),
        None => None,
    };
    Ok(DatosDocumento {
        titulo,
        descripcion,
        archivo,
    })
}

fn documento_json(fila: &FilaDocumento) -> Value {
    json!({
        "id": fila.id,
        "titulo": fila.titulo,
        "descripcion": fila.descripcion,
        "archivo_nombre": fila.archivo_nombre,
        "archivo_mime": fila.archivo_mime,
        "archivo_tamano": fila.archivo_tamano,
        "archivo_version": fila.archivo_version,
        "tiene_archivo": fila.archivo_nombre.is_some(),
        "microsoft_task_id": fila.microsoft_task_id,
        "microsoft_list_id": fila.microsoft_list_id,
        "sync_estado": fila.sync_estado,
        "sync_error": fila.sync_error,
        "sincronizado_en": fila.sincronizado_en,
        "creado_en": fila.creado_en,
        "actualizado_en": fila.actualizado_en,
    })
}

fn patron(valor: &Option<String>) -> Option<String> {
    valor
        .as_deref()
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(|valor| format!("%{valor}%"))
}

async fn obtener_fila(app: &AppState, id: Uuid) -> Result<FilaDocumento, ApiError> {
    let sql =
        format!("SELECT {CAMPOS_DOCUMENTO} FROM documentos WHERE id=$1 AND eliminado_en IS NULL");
    sqlx::query_as::<_, FilaDocumento>(&sql)
        .bind(id)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(|| ApiError::no_encontrado("El documento no existe"))
}

pub async fn listar(
    State(app): State<AppState>,
    user: AuthUser,
    ApiQuery(filtro): ApiQuery<DocumentoFiltro>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("documentos:leer")?;

    let buscar = patron(&filtro.buscar);
    let sync_estado = filtro
        .sync_estado
        .as_deref()
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_uppercase);
    let pagina = filtro.pagina.unwrap_or(1).max(1);
    let tamano = filtro.tamano.unwrap_or(25).clamp(1, 100);
    let offset = (pagina - 1) * tamano;

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM documentos
         WHERE eliminado_en IS NULL
           AND ($1::text IS NULL OR (titulo ILIKE $1 OR descripcion ILIKE $1 OR COALESCE(archivo_nombre, '') ILIKE $1))
           AND ($2::text IS NULL OR sync_estado = $2)",
    )
    .bind(&buscar)
    .bind(&sync_estado)
    .fetch_one(&app.db)
    .await?;

    let sql = format!(
        "SELECT {CAMPOS_DOCUMENTO} FROM documentos
         WHERE eliminado_en IS NULL
           AND ($1::text IS NULL OR (titulo ILIKE $1 OR descripcion ILIKE $1 OR COALESCE(archivo_nombre, '') ILIKE $1))
           AND ($2::text IS NULL OR sync_estado = $2)
         ORDER BY creado_en DESC, id DESC
         LIMIT $3 OFFSET $4"
    );
    let filas = sqlx::query_as::<_, FilaDocumento>(&sql)
        .bind(&buscar)
        .bind(&sync_estado)
        .bind(tamano)
        .bind(offset)
        .fetch_all(&app.db)
        .await?;

    let registros: Vec<Value> = filas.iter().map(documento_json).collect();
    Ok(Json(json!({
        "registros": registros,
        "total": total,
        "pagina": pagina,
        "tamano": tamano,
    })))
}

pub async fn detalle(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("documentos:leer")?;
    let fila = obtener_fila(&app, id).await?;
    Ok(Json(documento_json(&fila)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentoOfflineInput {
    pub id: Uuid,
    pub titulo: String,
    #[serde(default)]
    pub descripcion: String,
    #[serde(default)]
    pub archivo: Option<ArchivoInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentoOfflineId {
    pub id: Uuid,
}

async fn registrar_evento_documento(
    conexion: &mut sqlx::PgConnection,
    fila: &FilaDocumento,
    operacion: &str,
) -> Result<(), sqlx::Error> {
    let version = i64::from(fila.archivo_version.max(1));
    crate::sync::global(
        conexion,
        "documento",
        fila.id,
        operacion,
        version,
        documento_json(fila),
    )
    .await
}

async fn emitir_evento_actual(app: &AppState, id: Uuid, operacion: &str) {
    let Ok(fila) = obtener_fila(app, id).await else {
        return;
    };
    let Ok(mut conexion) = app.db.acquire().await else {
        return;
    };
    if let Err(error) = registrar_evento_documento(&mut conexion, &fila, operacion).await {
        tracing::warn!(?error, %id, "no se pudo emitir el evento de sincronización del documento");
    }
}

async fn sincronizar_sin_fallar(app: &AppState, id: Uuid, actor: Uuid, estado_inicial: &str) {
    if let Err(error) = sincronizar_documento(app, id, actor).await {
        tracing::error!(?error, %id, "no se pudo actualizar el estado de sincronización del documento");
    }
    let Ok(fila) = obtener_fila(app, id).await else {
        return;
    };
    if fila.sync_estado != estado_inicial {
        emitir_evento_actual(app, id, "ACTUALIZAR").await;
    }
}

async fn crear_documento_guardado(
    app: &AppState,
    actor: Uuid,
    id: Option<Uuid>,
    datos: DatosDocumento,
    accion: &str,
    clave: &str,
) -> Result<Value, ApiError> {
    let id_proporcionado = id.is_some();
    let id = id.unwrap_or_else(Uuid::new_v4);
    let mut tx = app.db.begin().await?;
    if id_proporcionado || accion.starts_with("sync.") {
        let existe: Option<Uuid> = sqlx::query_scalar("SELECT id FROM documentos WHERE id=$1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        if existe.is_some() {
            return Err(ApiError::conflicto("Ya existe un documento con ese identificador"));
        }
    }

    let (nombre, mime, tamano, contenido, version) = match &datos.archivo {
        Some(archivo) => (
            Some(archivo.nombre.as_str()),
            Some(archivo.mime.as_str()),
            Some(archivo.contenido.len() as i32),
            Some(archivo.contenido.clone()),
            if archivo.contenido.is_empty() { 0 } else { 1 },
        ),
        None => (None, None, None, None, 0),
    };
    sqlx::query(
        "INSERT INTO documentos
            (id, titulo, descripcion, archivo_nombre, archivo_mime, archivo_tamano,
             archivo_contenido, archivo_version, creado_por, actualizado_por)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)",
    )
    .bind(id)
    .bind(&datos.titulo)
    .bind(&datos.descripcion)
    .bind(nombre)
    .bind(mime)
    .bind(tamano)
    .bind(contenido)
    .bind(version)
    .bind(actor)
    .execute(&mut *tx)
    .await?;

    let fila: FilaDocumento = sqlx::query_as(&format!(
        "SELECT {CAMPOS_DOCUMENTO} FROM documentos WHERE id=$1"
    ))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    registrar_evento_documento(&mut tx, &fila, "CREAR").await?;
    audit::registrar(
        &mut tx,
        Some(actor),
        accion,
        "documentos",
        id,
        "EXITO",
        json!({
            "titulo": datos.titulo,
            "con_archivo": datos.archivo.is_some(),
            "clave": clave
        }),
    )
    .await?;
    let estado_inicial = fila.sync_estado.clone();
    tx.commit().await?;

    sincronizar_sin_fallar(app, id, actor, &estado_inicial).await;
    let fila = obtener_fila(app, id).await?;
    Ok(documento_json(&fila))
}

async fn actualizar_documento_guardado(
    app: &AppState,
    actor: Uuid,
    id: Uuid,
    datos: DatosDocumento,
    accion: &str,
    clave: &str,
) -> Result<Value, ApiError> {
    let mut tx = app.db.begin().await?;
    let existe: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM documentos WHERE id=$1 AND eliminado_en IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if existe.is_none() {
        return Err(ApiError::no_encontrado("El documento no existe"));
    }

    if let Some(archivo) = &datos.archivo {
        sqlx::query(
            "UPDATE documentos
             SET titulo=$2, descripcion=$3, archivo_nombre=$4, archivo_mime=$5,
                 archivo_tamano=$6, archivo_contenido=$7,
                 archivo_version=archivo_version + 1, actualizado_por=$8,
                 actualizado_en=now()
             WHERE id=$1",
        )
        .bind(id)
        .bind(&datos.titulo)
        .bind(&datos.descripcion)
        .bind(&archivo.nombre)
        .bind(&archivo.mime)
        .bind(archivo.contenido.len() as i32)
        .bind(&archivo.contenido)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE documentos
             SET titulo=$2, descripcion=$3, actualizado_por=$4, actualizado_en=now()
             WHERE id=$1",
        )
        .bind(id)
        .bind(&datos.titulo)
        .bind(&datos.descripcion)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
    }

    let fila: FilaDocumento = sqlx::query_as(&format!(
        "SELECT {CAMPOS_DOCUMENTO} FROM documentos WHERE id=$1"
    ))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    registrar_evento_documento(&mut tx, &fila, "ACTUALIZAR").await?;
    audit::registrar(
        &mut tx,
        Some(actor),
        accion,
        "documentos",
        id,
        "EXITO",
        json!({
            "titulo": datos.titulo,
            "archivo_actualizado": datos.archivo.is_some(),
            "clave": clave
        }),
    )
    .await?;
    let estado_inicial = fila.sync_estado.clone();
    tx.commit().await?;

    sincronizar_sin_fallar(app, id, actor, &estado_inicial).await;
    let fila = obtener_fila(app, id).await?;
    Ok(documento_json(&fila))
}

async fn eliminar_documento_guardado(
    app: &AppState,
    actor: Uuid,
    id: Uuid,
    accion: &str,
    clave: &str,
) -> Result<Value, ApiError> {
    let mut tx = app.db.begin().await?;
    let remoto: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT microsoft_task_id, microsoft_list_id
         FROM documentos WHERE id=$1 AND eliminado_en IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((task_id, list_id)) = remoto else {
        if accion.starts_with("sync.") {
            return Ok(json!({ "id": id, "eliminado": true }));
        }
        return Err(ApiError::no_encontrado("El documento no existe"));
    };

    sqlx::query(
        "UPDATE documentos
         SET eliminado_en=now(), actualizado_por=$2, actualizado_en=now()
         WHERE id=$1",
    )
    .bind(id)
    .bind(actor)
    .execute(&mut *tx)
    .await?;
    crate::sync::global(
        &mut tx,
        "documento",
        id,
        "ELIMINAR",
        1,
        json!({ "id": id }),
    )
    .await?;
    audit::registrar(
        &mut tx,
        Some(actor),
        accion,
        "documentos",
        id,
        "EXITO",
        json!({ "microsoft_task_id": task_id, "clave": clave }),
    )
    .await?;
    tx.commit().await?;

    if let (Some(task), Some(lista)) = (task_id, list_id) {
        let configurada = matches!(
            microsoft_todo::configuracion_activa(app).await,
            Ok(Some(_))
        );
        if configurada {
            match microsoft_todo::cliente_graph(app).await {
                Ok(cliente) => {
                    if let Err(error) = cliente.eliminar_tarea(&lista, &task).await {
                        tracing::warn!(%error, %id, "no se pudo eliminar la tarea remota de Microsoft To Do");
                    }
                }
                Err(error) => {
                    tracing::warn!(?error, %id, "no se pudo conectar con Microsoft To Do para eliminar la tarea");
                }
            }
        }
    }

    Ok(json!({ "id": id, "eliminado": true }))
}

pub async fn crear(
    State(app): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<DocumentoInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("documentos:crear")?;
    let datos = validar_documento(input)?;
    Ok(Json(
        crear_documento_guardado(&app, user.id, None, datos, "documentos.crear", "").await?,
    ))
}

pub async fn actualizar(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<DocumentoInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("documentos:editar")?;
    let datos = validar_documento(input)?;
    Ok(Json(
        actualizar_documento_guardado(&app, user.id, id, datos, "documentos.editar", "").await?,
    ))
}

pub async fn eliminar(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("documentos:eliminar")?;
    Ok(Json(
        eliminar_documento_guardado(&app, user.id, id, "documentos.eliminar", "").await?,
    ))
}

pub(crate) async fn crear_offline(
    app: &AppState,
    user: &AuthUser,
    input: DocumentoOfflineInput,
    clave: &str,
) -> Result<Value, ApiError> {
    user.exigir("documentos:crear")?;
    let datos = validar_documento(DocumentoInput {
        titulo: input.titulo,
        descripcion: input.descripcion,
        archivo: input.archivo,
    })?;
    crear_documento_guardado(
        app,
        user.id,
        Some(input.id),
        datos,
        "sync.documentos.crear",
        clave,
    )
    .await
}

pub(crate) async fn actualizar_offline(
    app: &AppState,
    user: &AuthUser,
    input: DocumentoOfflineInput,
    clave: &str,
) -> Result<Value, ApiError> {
    user.exigir("documentos:editar")?;
    let datos = validar_documento(DocumentoInput {
        titulo: input.titulo,
        descripcion: input.descripcion,
        archivo: input.archivo,
    })?;
    actualizar_documento_guardado(
        app,
        user.id,
        input.id,
        datos,
        "sync.documentos.actualizar",
        clave,
    )
    .await
}

pub(crate) async fn eliminar_offline(
    app: &AppState,
    user: &AuthUser,
    input: DocumentoOfflineId,
    clave: &str,
) -> Result<Value, ApiError> {
    user.exigir("documentos:eliminar")?;
    eliminar_documento_guardado(
        app,
        user.id,
        input.id,
        "sync.documentos.eliminar",
        clave,
    )
    .await
}

pub async fn archivo(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    user.exigir("documentos:leer")?;

    let fila: Option<(Option<String>, Option<String>, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT archivo_nombre, archivo_mime, archivo_contenido
         FROM documentos WHERE id=$1 AND eliminado_en IS NULL",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let Some((nombre, mime, contenido)) = fila else {
        return Err(ApiError::no_encontrado("El documento no existe"));
    };
    let Some(contenido) = contenido else {
        return Err(ApiError::no_encontrado(
            "El documento no tiene un archivo adjunto",
        ));
    };
    let nombre = limpiar_nombre_archivo(nombre.as_deref().unwrap_or("documento"));
    let mime = mime_seguro(mime.as_deref().unwrap_or("application/octet-stream"));

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime.as_str())
        .header(header::CONTENT_LENGTH, contenido.len().to_string())
        .header(
            header::CONTENT_DISPOSITION,
            format!("inline; filename=\"{}\"", nombre.replace('"', "")),
        )
        .body(Body::from(contenido))
        .map_err(|error| ApiError::interno(format!("No se pudo preparar el archivo: {error}")))
}

/// Sincroniza todos los documentos pendientes o con error. Devuelve un resumen
/// para que la interfaz pueda informar el resultado sin fallar en bloque.
pub async fn sincronizar_pendientes(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    user.exigir("documentos:editar")?;

    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM documentos
         WHERE eliminado_en IS NULL AND sync_estado <> 'SINCRONIZADO'
         ORDER BY creado_en",
    )
    .fetch_all(&app.db)
    .await?;

    let configurada = microsoft_todo::configuracion_activa(&app).await?.is_some();
    if !configurada {
        return Ok(Json(json!({
            "configurada": false,
            "procesados": 0,
            "sincronizados": 0,
            "errores": 0,
            "pendientes": ids.len(),
        })));
    }

    let mut sincronizados = 0_i64;
    let mut errores = 0_i64;
    for id in &ids {
        sincronizar_documento(&app, *id, user.id).await?;
        let estado: Option<String> =
            sqlx::query_scalar("SELECT sync_estado FROM documentos WHERE id=$1")
                .bind(*id)
                .fetch_optional(&app.db)
                .await?;
        match estado.as_deref() {
            Some("SINCRONIZADO") => sincronizados += 1,
            Some("ERROR") => errores += 1,
            _ => {}
        }
    }

    Ok(Json(json!({
        "configurada": true,
        "procesados": ids.len(),
        "sincronizados": sincronizados,
        "errores": errores,
        "pendientes": 0,
    })))
}

async fn sincronizar_documento(app: &AppState, id: Uuid, usuario: Uuid) -> Result<(), ApiError> {
    // Si la integración no está activa o conectada, el documento permanece
    // PENDIENTE sin marcar error.
    if microsoft_todo::configuracion_activa(app).await?.is_none() {
        return Ok(());
    }

    let cliente = match microsoft_todo::cliente_graph(app).await {
        Ok(cliente) => cliente,
        Err(error) => {
            marcar_error_sync(app, id, &error.mensaje, usuario).await?;
            return Ok(());
        }
    };

    let fila: Option<FilaSync> = sqlx::query_as(
        "SELECT titulo, descripcion, archivo_nombre, archivo_mime,
                archivo_contenido, archivo_version, microsoft_task_id,
                microsoft_list_id, microsoft_attachment_id,
                microsoft_attachment_version
         FROM documentos WHERE id=$1 AND eliminado_en IS NULL",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let Some(fila) = fila else {
        return Ok(());
    };

    if let Err(mensaje) = sincronizar_con_cliente(app, id, usuario, &cliente, &fila).await {
        marcar_error_sync(app, id, &mensaje, usuario).await?;
    }
    Ok(())
}

async fn sincronizar_con_cliente(
    app: &AppState,
    id: Uuid,
    usuario: Uuid,
    cliente: &MicrosoftTodo,
    fila: &FilaSync,
) -> Result<(), String> {
    let list_id = fila
        .microsoft_list_id
        .clone()
        .filter(|valor| !valor.is_empty())
        .unwrap_or_else(|| cliente.list_id.clone());
    let mut task_id = fila.microsoft_task_id.clone();
    let mut attachment_id = fila.microsoft_attachment_id.clone();
    let mut attachment_version = fila.microsoft_attachment_version;

    if task_id.is_none() {
        let nuevo = cliente
            .crear_tarea(&list_id, &fila.titulo, &fila.descripcion)
            .await?;
        guardar_identificadores_tarea(app, id, &nuevo, &list_id).await?;
        task_id = Some(nuevo);
        attachment_id = None;
        attachment_version = None;
    } else if let Some(tarea) = task_id.as_deref() {
        if !cliente
            .actualizar_tarea(&list_id, tarea, &fila.titulo, &fila.descripcion)
            .await?
        {
            // La tarea fue eliminada en Microsoft To Do: se recrea para
            // recuperar la sincronización sin duplicar el documento local.
            let nuevo = cliente
                .crear_tarea(&list_id, &fila.titulo, &fila.descripcion)
                .await?;
            sqlx::query(
                "UPDATE documentos
                 SET microsoft_task_id=$2, microsoft_list_id=$3,
                     microsoft_attachment_id=NULL, microsoft_attachment_version=NULL,
                     actualizado_en=now()
                 WHERE id=$1",
            )
            .bind(id)
            .bind(&nuevo)
            .bind(&list_id)
            .execute(&app.db)
            .await
            .map_err(|error| format!("No se pudo guardar la tarea recreada: {error}"))?;
            task_id = Some(nuevo);
            attachment_id = None;
            attachment_version = None;
        }
    }

    let tarea = task_id
        .clone()
        .ok_or_else(|| "Microsoft To Do no devolvió la tarea sincronizada".to_string())?;

    if let Some(contenido) = &fila.archivo_contenido {
        let adjunto_actualizado =
            attachment_id.is_some() && attachment_version == Some(fila.archivo_version);
        if !adjunto_actualizado {
            if let Some(viejo) = attachment_id.clone() {
                cliente.eliminar_adjunto(&list_id, &tarea, &viejo).await?;
            }
            let nombre = fila
                .archivo_nombre
                .clone()
                .unwrap_or_else(|| "documento".to_string());
            let mime = fila
                .archivo_mime
                .clone()
                .unwrap_or_else(|| "application/octet-stream".to_string());
            let nuevo = cliente
                .adjuntar_archivo(&list_id, &tarea, &nombre, &mime, contenido)
                .await?;
            sqlx::query(
                "UPDATE documentos
                 SET microsoft_attachment_id=$2,
                     microsoft_attachment_version=$3,
                     actualizado_en=now()
                 WHERE id=$1",
            )
            .bind(id)
            .bind(&nuevo)
            .bind(fila.archivo_version)
            .execute(&app.db)
            .await
            .map_err(|error| format!("No se pudo guardar el adjunto sincronizado: {error}"))?;
            attachment_id = Some(nuevo);
            attachment_version = Some(fila.archivo_version);
        }
    } else if let Some(viejo) = attachment_id.clone() {
        cliente.eliminar_adjunto(&list_id, &tarea, &viejo).await?;
        sqlx::query(
            "UPDATE documentos
             SET microsoft_attachment_id=NULL,
                 microsoft_attachment_version=NULL,
                 actualizado_en=now()
             WHERE id=$1",
        )
        .bind(id)
        .execute(&app.db)
        .await
        .map_err(|error| format!("No se pudo limpiar el adjunto sincronizado: {error}"))?;
        attachment_id = None;
        attachment_version = None;
    }

    let mut tx =
        app.db.begin().await.map_err(|error| {
            format!("No se pudo iniciar la transacción de sincronización: {error}")
        })?;
    sqlx::query(
        "UPDATE documentos
         SET microsoft_task_id=$2, microsoft_list_id=$3,
             microsoft_attachment_id=$4, microsoft_attachment_version=$5,
             sync_estado='SINCRONIZADO', sync_error=NULL,
             sincronizado_en=now(), actualizado_por=$6, actualizado_en=now()
         WHERE id=$1",
    )
    .bind(id)
    .bind(&tarea)
    .bind(&list_id)
    .bind(&attachment_id)
    .bind(attachment_version)
    .bind(usuario)
    .execute(&mut *tx)
    .await
    .map_err(|error| format!("No se pudo guardar el estado sincronizado: {error}"))?;
    audit::registrar(
        &mut tx,
        Some(usuario),
        "documentos.sincronizar",
        "documentos",
        id,
        "EXITO",
        json!({
            "microsoft_task_id": tarea,
            "microsoft_list_id": list_id,
            "adjunto": attachment_id.is_some(),
        }),
    )
    .await
    .map_err(|error| format!("No se pudo registrar la auditoría de sincronización: {error}"))?;
    tx.commit()
        .await
        .map_err(|error| format!("No se pudo confirmar la sincronización: {error}"))?;
    Ok(())
}

async fn guardar_identificadores_tarea(
    app: &AppState,
    id: Uuid,
    task_id: &str,
    list_id: &str,
) -> Result<(), String> {
    sqlx::query(
        "UPDATE documentos
         SET microsoft_task_id=$2, microsoft_list_id=$3, actualizado_en=now()
         WHERE id=$1",
    )
    .bind(id)
    .bind(task_id)
    .bind(list_id)
    .execute(&app.db)
    .await
    .map_err(|error| format!("No se pudo guardar la tarea sincronizada: {error}"))?;
    Ok(())
}

async fn marcar_error_sync(
    app: &AppState,
    id: Uuid,
    mensaje: &str,
    usuario: Uuid,
) -> Result<(), ApiError> {
    let recorte: String = mensaje.chars().take(1000).collect();
    let mut tx = app.db.begin().await?;
    sqlx::query(
        "UPDATE documentos
         SET sync_estado='ERROR', sync_error=$2, actualizado_por=$3, actualizado_en=now()
         WHERE id=$1 AND eliminado_en IS NULL",
    )
    .bind(id)
    .bind(&recorte)
    .bind(usuario)
    .execute(&mut *tx)
    .await?;
    audit::registrar(
        &mut tx,
        Some(usuario),
        "documentos.sincronizar",
        "documentos",
        id,
        "ERROR",
        json!({ "error": recorte }),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
