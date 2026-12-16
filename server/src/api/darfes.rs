use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderValue, StatusCode},
    response::Response,
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{Datelike, Duration, Months, NaiveDate, Utc};
use pdf_extract::extract_text_from_mem;
use regex::Regex;
use rust_xlsxwriter::{Format, Workbook};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use uuid::Uuid;

use crate::{
    api::entrada::{ApiJson, ApiQuery},
    api::expedientes::normalizar_numero,
    audit,
    auth::AuthUser,
    error::ApiError,
    AppState,
};

pub(crate) const CAMPOS_DOCUMENTO: [&str; 7] = [
    "CURP",
    "RFC",
    "REGISTRO",
    "IDENTIFICACION",
    "ESTADO_CUENTA",
    "DEPOSITO",
    "ESCRITO_LIBRE",
];
pub(crate) const LIMITE_DOCUMENTO: usize = 8 * 1024 * 1024;
const DESCRIPCIONES_CANASTA: [&str; 3] = ["1ra canasta 3", "2da canasta de 3", "3ra canasta de 3"];
const TIPOS_DARFE: [&str; 9] = [
    "CANASTA",
    "REEMBOLSO",
    "APOYO PARA VIÁTICOS",
    "MEDICAMENTO",
    "OTRAS AYUDAS",
    "VIATICOS",
    "AYUDAS EN MATERIA DE SALUD",
    "GASTOS DE TRASLADO, HOSPEDAJE (VIATICOS)",
    "GASTOS FUNERARIOS",
];

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CampoExtra {
    pub nombre: String,
    pub valor: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DarfeInput {
    pub numero_darfe: String,
    pub fecha: NaiveDate,
    pub nombre: String,
    #[serde(default)]
    pub expediente: String,
    #[serde(default)]
    pub registro: String,
    #[serde(default)]
    pub banco: String,
    #[serde(default)]
    pub curp: String,
    #[serde(default)]
    pub rfc: String,
    #[serde(default)]
    pub telefono: String,
    #[serde(default)]
    pub correo: String,
    #[serde(default)]
    pub descripcion: String,
    pub monto: f64,
    #[serde(default)]
    pub numero_cuenta: String,
    pub tipo: String,
    pub estatus: String,
    #[serde(default)]
    pub campos_extra: Vec<CampoExtra>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentoInput {
    pub campo: String,
    pub nombre: String,
    #[serde(default = "mime_predeterminado")]
    pub mime: String,
    pub contenido_base64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LecturaDepositoInput {
    pub contenido_base64: String,
}

fn mime_predeterminado() -> String {
    "application/octet-stream".to_string()
}

fn decodificar_archivo(contenido_base64: &str, etiqueta: &str) -> Result<Vec<u8>, ApiError> {
    let contenido = STANDARD.decode(contenido_base64.as_bytes()).map_err(|_| {
        ApiError::solicitud_invalida(format!("El contenido del {etiqueta} no es base64 válido"))
    })?;
    if contenido.is_empty() || contenido.len() > LIMITE_DOCUMENTO {
        return Err(ApiError::inprocesable(format!(
            "El {etiqueta} debe pesar entre 1 byte y 8 MiB"
        )));
    }
    Ok(contenido)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolioInput {
    pub folio: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DarfeFiltro {
    pub buscar: Option<String>,
    pub fecha_desde: Option<NaiveDate>,
    pub fecha_hasta: Option<NaiveDate>,
    pub estatus: Option<String>,
    pub banco: Option<String>,
    pub tipo: Option<String>,
    pub pagina: Option<i64>,
    pub tamano: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct FilaDarfe {
    id: Uuid,
    numero_darfe: String,
    fecha: NaiveDate,
    nombre: String,
    descripcion: String,
    monto: f64,
    numero_cuenta: String,
    expediente: String,
    registro: String,
    banco: String,
    curp: String,
    rfc: String,
    telefono: String,
    correo: String,
    tipo: String,
    estatus: String,
    campos_extra: Value,
    documentos: Vec<String>,
    deposito_coincide: Option<bool>,
    folio_formato: Option<i32>,
    folio_anio: Option<i32>,
    actualizado_en: chrono::DateTime<Utc>,
}

struct DatosDarfe {
    numero_darfe: String,
    fecha: NaiveDate,
    nombre: String,
    expediente: String,
    registro: String,
    banco: String,
    curp: String,
    rfc: String,
    telefono: String,
    correo: String,
    descripcion: String,
    monto: f64,
    numero_cuenta: String,
    tipo: String,
    estatus: String,
    campos_extra: Vec<CampoExtra>,
}

#[derive(sqlx::FromRow)]
struct DarfeAnterior {
    numero_darfe: String,
    fecha: NaiveDate,
    nombre: String,
    descripcion: String,
    monto: f64,
    numero_cuenta: String,
    expediente: String,
    registro: String,
    banco: String,
    curp: String,
    rfc: String,
    telefono: String,
    correo: String,
    tipo: String,
    estatus: String,
    campos_extra: Value,
    grupo_canasta: Option<Uuid>,
    item_canasta: Option<i16>,
}

#[derive(sqlx::FromRow)]
struct FilaAuditoria {
    id: i64,
    ocurrido_en: chrono::DateTime<Utc>,
    accion: String,
    resultado: String,
    detalle: Value,
    actor_id: Option<Uuid>,
    actor_nombre: Option<String>,
    actor_correo: Option<String>,
    ip: Option<String>,
}

pub async fn listar(
    State(app): State<AppState>,
    user: AuthUser,
    ApiQuery(filtro): ApiQuery<DarfeFiltro>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:leer")?;
    let (total, registros) = consultar_lista(&app, &filtro, true).await?;
    let pagina = filtro.pagina.unwrap_or(1).max(1);
    let tamano = filtro.tamano.unwrap_or(25).clamp(1, 100);
    Ok(Json(json!({
        "darfes": registros,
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
    user.exigir("darfes:leer")?;
    Ok(Json(consultar(&app, id).await?))
}

pub async fn crear(
    State(app): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<DarfeInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:crear")?;
    let datos = validar(input)?;
    if datos.tipo == "CANASTA" {
        return crear_canasta(&app, &user, datos).await;
    }

    let mut tx = app.db.begin().await?;
    let id = insertar(
        &mut tx,
        &datos,
        &datos.descripcion,
        &datos.tipo,
        None,
        None,
        user.id,
    )
    .await?;
    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.crear",
        "darfes",
        id,
        "EXITO",
        json!({ "numero_darfe": datos.numero_darfe, "tipo": datos.tipo, "estatus": datos.estatus }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(consultar(&app, id).await?))
}

async fn crear_canasta(
    app: &AppState,
    user: &AuthUser,
    datos: DatosDarfe,
) -> Result<Json<Value>, ApiError> {
    let grupo = Uuid::new_v4();
    let mut tx = app.db.begin().await?;
    let mut ids = Vec::with_capacity(3);

    for (indice, descripcion) in DESCRIPCIONES_CANASTA.iter().enumerate() {
        let fecha = datos
            .fecha
            .checked_add_months(Months::new(indice as u32))
            .ok_or_else(|| ApiError::inprocesable("La fecha de la canasta no es válida"))?;
        let item = DatosDarfe {
            numero_darfe: datos.numero_darfe.clone(),
            fecha,
            nombre: datos.nombre.clone(),
            expediente: datos.expediente.clone(),
            registro: datos.registro.clone(),
            banco: datos.banco.clone(),
            curp: datos.curp.clone(),
            rfc: datos.rfc.clone(),
            telefono: datos.telefono.clone(),
            correo: datos.correo.clone(),
            descripcion: (*descripcion).to_string(),
            monto: datos.monto,
            numero_cuenta: datos.numero_cuenta.clone(),
            tipo: datos.tipo.clone(),
            estatus: datos.estatus.clone(),
            campos_extra: datos.campos_extra.clone(),
        };
        ids.push(
            insertar(
                &mut tx,
                &item,
                descripcion,
                "CANASTA",
                Some(grupo),
                Some((indice + 1) as i16),
                user.id,
            )
            .await?,
        );
    }

    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.crear_canasta",
        "darfes",
        ids[0],
        "EXITO",
        json!({ "numero_darfe": datos.numero_darfe, "grupo": grupo, "ids": ids }),
    )
    .await?;
    tx.commit().await?;

    let mut registros = Vec::with_capacity(ids.len());
    for id in &ids {
        registros.push(consultar(app, *id).await?);
    }
    Ok(Json(json!({
        "darfes": registros,
        "grupo_canasta": grupo,
        "total": ids.len(),
    })))
}

#[allow(clippy::too_many_arguments)]
async fn insertar(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    datos: &DatosDarfe,
    descripcion: &str,
    tipo: &str,
    grupo_canasta: Option<Uuid>,
    item_canasta: Option<i16>,
    usuario: Uuid,
) -> Result<Uuid, ApiError> {
    let extra = serde_json::to_value(&datos.campos_extra)
        .map_err(|error| ApiError::interno(error.to_string()))?;
    sqlx::query_scalar(
        "INSERT INTO darfes
            (numero_darfe, fecha, nombre, descripcion, monto, numero_cuenta, tipo,
             grupo_canasta, item_canasta, expediente, registro, banco,
             curp, rfc, telefono, correo, estatus, campos_extra,
             creado_por, actualizado_por)
         VALUES ($1,$2,$3,$4,$5::numeric,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$19)
         RETURNING id",
    )
    .bind(&datos.numero_darfe)
    .bind(datos.fecha)
    .bind(&datos.nombre)
    .bind(descripcion)
    .bind(datos.monto.to_string())
    .bind(&datos.numero_cuenta)
    .bind(tipo)
    .bind(grupo_canasta)
    .bind(item_canasta)
    .bind(&datos.expediente)
    .bind(&datos.registro)
    .bind(&datos.banco)
    .bind(&datos.curp)
    .bind(&datos.rfc)
    .bind(&datos.telefono)
    .bind(&datos.correo)
    .bind(&datos.estatus)
    .bind(&extra)
    .bind(usuario)
    .fetch_one(&mut **tx)
    .await
    .map_err(duplicado)
}

pub async fn actualizar(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<DarfeInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:editar")?;
    let datos = validar(input)?;
    let extra = serde_json::to_value(&datos.campos_extra)
        .map_err(|error| ApiError::interno(error.to_string()))?;

    let mut tx = app.db.begin().await?;
    let anterior: Option<DarfeAnterior> = sqlx::query_as(
        "SELECT numero_darfe, fecha, nombre, descripcion, monto::float8,
                numero_cuenta, expediente, registro, banco, curp, rfc, telefono,
                correo, tipo, estatus, campos_extra, grupo_canasta, item_canasta
         FROM darfes
         WHERE id=$1 AND eliminado_en IS NULL
         FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(anterior) = anterior else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };
    if anterior.tipo != datos.tipo {
        return Err(ApiError::conflicto(
            "No se puede cambiar el tipo de un DARFE existente",
        ));
    }
    let descripcion = if anterior.tipo == "CANASTA" {
        anterior
            .item_canasta
            .and_then(|valor| DESCRIPCIONES_CANASTA.get((valor - 1) as usize).copied())
            .unwrap_or(datos.descripcion.as_str())
    } else {
        datos.descripcion.as_str()
    };
    let cambios = cambios_darfe(&anterior, &datos, descripcion, &extra);

    sqlx::query(
        "UPDATE darfes
         SET numero_darfe=$2, fecha=$3, nombre=$4, descripcion=$5, monto=$6::numeric,
             numero_cuenta=$7, tipo=$8, grupo_canasta=$9, item_canasta=$10,
             expediente=$11, registro=$12, banco=$13, curp=$14, rfc=$15,
             telefono=$16, correo=$17, estatus=$18, campos_extra=$19,
             actualizado_por=$20, actualizado_en=now()
         WHERE id=$1",
    )
    .bind(id)
    .bind(&datos.numero_darfe)
    .bind(datos.fecha)
    .bind(&datos.nombre)
    .bind(descripcion)
    .bind(datos.monto.to_string())
    .bind(&datos.numero_cuenta)
    .bind(&datos.tipo)
    .bind(anterior.grupo_canasta)
    .bind(anterior.item_canasta)
    .bind(&datos.expediente)
    .bind(&datos.registro)
    .bind(&datos.banco)
    .bind(&datos.curp)
    .bind(&datos.rfc)
    .bind(&datos.telefono)
    .bind(&datos.correo)
    .bind(&datos.estatus)
    .bind(&extra)
    .bind(user.id)
    .execute(&mut *tx)
    .await
    .map_err(duplicado)?;

    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.editar",
        "darfes",
        id,
        "EXITO",
        json!({
            "numero_darfe": datos.numero_darfe,
            "estatus": datos.estatus,
            "campos": cambios,
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(consultar(&app, id).await?))
}

pub async fn auditoria(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:auditoria")?;
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede consultar la auditoría de DARFES",
        ));
    }

    let numero: Option<String> =
        sqlx::query_scalar("SELECT numero_darfe FROM darfes WHERE id=$1")
            .bind(id)
            .fetch_optional(&app.db)
            .await?;
    let Some(numero) = numero else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };

    let filas: Vec<FilaAuditoria> = sqlx::query_as(
        "SELECT a.id, a.ocurrido_en, a.accion, a.resultado, a.detalle,
                a.actor_id, u.nombre AS actor_nombre, u.correo AS actor_correo,
                a.ip::text AS ip
         FROM auditoria a
         LEFT JOIN usuarios u ON u.id=a.actor_id
         WHERE a.entidad='darfes' AND a.entidad_id=$1
         ORDER BY a.ocurrido_en ASC, a.id ASC",
    )
    .bind(id)
    .fetch_all(&app.db)
    .await?;

    let eventos = filas
        .into_iter()
        .map(|fila| {
            let actor = fila.actor_id.map(|actor_id| {
                json!({
                    "id": actor_id,
                    "nombre": fila.actor_nombre,
                    "correo": fila.actor_correo,
                })
            });
            json!({
                "id": fila.id,
                "ocurrido_en": fila.ocurrido_en,
                "accion": fila.accion,
                "resultado": fila.resultado,
                "detalle": fila.detalle,
                "actor": actor,
                "ip": fila.ip,
            })
        })
        .collect::<Vec<_>>();

    Ok(Json(json!({
        "darfe": { "id": id, "numero_darfe": numero },
        "eventos": eventos,
    })))
}

pub async fn eliminar(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:eliminar")?;
    let mut tx = app.db.begin().await?;
    let numero: Option<String> = sqlx::query_scalar(
        "UPDATE darfes SET eliminado_en=now(), actualizado_por=$2, actualizado_en=now()
         WHERE id=$1 AND eliminado_en IS NULL RETURNING numero_darfe",
    )
    .bind(id)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(numero) = numero else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };
    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.eliminar",
        "darfes",
        id,
        "EXITO",
        json!({ "numero_darfe": numero }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn subir_documento(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<DocumentoInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:documentos")?;
    let campo = input.campo.trim().to_uppercase();
    if !CAMPOS_DOCUMENTO.contains(&campo.as_str()) {
        return Err(ApiError::inprocesable("Campo de documento no permitido"));
    }
    if input.nombre.trim().is_empty() || input.nombre.len() > 200 {
        return Err(ApiError::inprocesable(
            "El nombre del documento es obligatorio",
        ));
    }
    let contenido = decodificar_archivo(&input.contenido_base64, "documento")?;

    let datos: Option<(String, f64, String)> = sqlx::query_as(
        "SELECT numero_cuenta, monto::float8, nombre FROM darfes
         WHERE id=$1 AND eliminado_en IS NULL",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let Some((numero_cuenta, monto, nombre)) = datos else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };

    let (datos_extraidos, coincide) = if campo == "DEPOSITO" {
        validar_deposito(&contenido, &numero_cuenta, monto, &nombre)
    } else {
        (Value::Null, None)
    };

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
    .bind(input.nombre.trim())
    .bind(input.mime.trim())
    .bind(contenido.len() as i32)
    .bind(&contenido)
    .bind(&datos_extraidos)
    .bind(coincide)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.documento.subir",
        "darfes",
        id,
        "EXITO",
        json!({ "campo": campo, "tamano": contenido.len(), "coincide": coincide }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(json!({
        "campo": campo,
        "tamano": contenido.len(),
        "coincide": coincide,
        "datos_extraidos": datos_extraidos,
    })))
}

/// Lee un PDF de depósito recién seleccionado y devuelve sus datos para
/// autollenar el formulario. El archivo se guarda cuando el formulario se
/// envía al endpoint de documentos; aquí no se persiste nada.
pub async fn leer_deposito(
    user: AuthUser,
    ApiJson(input): ApiJson<LecturaDepositoInput>,
) -> Result<Json<Value>, ApiError> {
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede leer el PDF del depósito",
        ));
    }
    let contenido = decodificar_archivo(&input.contenido_base64, "PDF del depósito")?;
    Ok(Json(leer_deposito_pdf(&contenido)?))
}

/// Relee el depósito previamente guardado de un DARFE para autollenar el
/// formulario sin tener que volver a seleccionar el archivo.
pub async fn leer_deposito_guardado(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede leer el PDF del depósito",
        ));
    }
    let contenido: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT d.contenido
         FROM darfe_documentos d JOIN darfes r ON r.id=d.darfe_id
         WHERE d.darfe_id=$1 AND d.campo='DEPOSITO' AND r.eliminado_en IS NULL",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let Some(contenido) = contenido else {
        return Err(ApiError::no_encontrado(
            "El DARFE no tiene un documento de depósito guardado",
        ));
    };
    Ok(Json(leer_deposito_pdf(&contenido)?))
}

pub async fn documento(
    State(app): State<AppState>,
    user: AuthUser,
    Path((id, campo)): Path<(Uuid, String)>,
) -> Result<Response, ApiError> {
    user.exigir("darfes:leer")?;
    let campo = campo.trim().to_uppercase();
    let fila: Option<(Vec<u8>, String, String)> = sqlx::query_as(
        "SELECT d.contenido, d.nombre, d.mime
         FROM darfe_documentos d JOIN darfes r ON r.id=d.darfe_id
         WHERE d.darfe_id=$1 AND d.campo=$2 AND r.eliminado_en IS NULL",
    )
    .bind(id)
    .bind(&campo)
    .fetch_optional(&app.db)
    .await?;
    let Some((contenido, nombre, mime)) = fila else {
        return Err(ApiError::no_encontrado("Documento no encontrado"));
    };
    let disposicion = format!("inline; filename=\"{}\"", nombre.replace('"', ""));
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_str(&mime)
                .unwrap_or(HeaderValue::from_static("application/octet-stream")),
        )
        .header(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposicion)
                .map_err(|error| ApiError::interno(error.to_string()))?,
        )
        .body(Body::from(contenido))
        .map_err(|error| ApiError::interno(error.to_string()))
}

pub async fn eliminar_documento(
    State(app): State<AppState>,
    user: AuthUser,
    Path((id, campo)): Path<(Uuid, String)>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:documentos")?;
    let campo = campo.trim().to_uppercase();
    let mut tx = app.db.begin().await?;
    let eliminado: Option<String> = sqlx::query_scalar(
        "DELETE FROM darfe_documentos WHERE darfe_id=$1 AND campo=$2 RETURNING campo",
    )
    .bind(id)
    .bind(&campo)
    .fetch_optional(&mut *tx)
    .await?;
    if eliminado.is_none() {
        return Err(ApiError::no_encontrado("Documento no encontrado"));
    }
    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.documento.eliminar",
        "darfes",
        id,
        "EXITO",
        json!({ "campo": campo }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn exportar(
    State(app): State<AppState>,
    user: AuthUser,
    ApiQuery(filtro): ApiQuery<DarfeFiltro>,
) -> Result<Response, ApiError> {
    user.exigir("darfes:exportar")?;
    let (_, registros) = consultar_lista(&app, &filtro, false).await?;

    let mut libro = Workbook::new();
    let hoja = libro.add_worksheet();
    hoja.set_name("DARFES").map_err(error_excel)?;
    let encabezado = Format::new().set_bold();
    let columnas = [
        "NO. DARFE",
        "NO. RECIBO",
        "FECHA",
        "NOMBRE",
        "DESCRIPCIÓN",
        "MONTO",
        "NO. CUENTA",
        "EXPEDIENTE",
        "REGISTRO",
        "BANCO",
        "TELÉFONO",
        "CORREO",
        "CURP",
        "RFC",
        "TIPO",
        "ESTATUS",
        "CAMPOS ADICIONALES",
        "DEPÓSITO COINCIDE",
    ];
    for (indice, titulo) in columnas.iter().enumerate() {
        hoja.write_string_with_format(0, indice as u16, *titulo, &encabezado)
            .map_err(error_excel)?;
        hoja.set_column_width(indice as u16, 18)
            .map_err(error_excel)?;
    }

    let posicion = |titulo: &str| -> u16 {
        columnas
            .iter()
            .position(|columna| *columna == titulo)
            .unwrap_or(0) as u16
    };
    for (fila, registro) in registros.iter().enumerate() {
        let renglon = fila as u32 + 1;
        let textos = [
            ("NO. DARFE", "numero_darfe"),
            ("FECHA", "fecha"),
            ("NOMBRE", "nombre"),
            ("DESCRIPCIÓN", "descripcion"),
            ("NO. CUENTA", "numero_cuenta"),
            ("EXPEDIENTE", "expediente"),
            ("REGISTRO", "registro"),
            ("BANCO", "banco"),
            ("TELÉFONO", "telefono"),
            ("CORREO", "correo"),
            ("CURP", "curp"),
            ("RFC", "rfc"),
            ("TIPO", "tipo"),
            ("ESTATUS", "estatus"),
        ];
        for (titulo, clave) in textos {
            hoja.write_string(
                renglon,
                posicion(titulo),
                registro[clave].as_str().unwrap_or(""),
            )
            .map_err(error_excel)?;
        }
        hoja.write_number(
            renglon,
            posicion("MONTO"),
            registro["monto"].as_f64().unwrap_or(0.0),
        )
        .map_err(error_excel)?;
        let recibo = registro["folio_formato"]
            .as_i64()
            .map(|folio| folio.to_string())
            .unwrap_or_default();
        hoja.write_string(renglon, posicion("NO. RECIBO"), recibo)
            .map_err(error_excel)?;
        hoja.write_string(
            renglon,
            posicion("CAMPOS ADICIONALES"),
            &registro["campos_extra"].to_string(),
        )
        .map_err(error_excel)?;
        let deposito = match registro["deposito_coincide"].as_bool() {
            Some(true) => "SÍ",
            Some(false) => "NO",
            None => "",
        };
        hoja.write_string(renglon, posicion("DEPÓSITO COINCIDE"), deposito)
            .map_err(error_excel)?;
    }

    let bytes = libro.save_to_buffer().map_err(error_excel)?;
    let nombre = format!("DARFES-{}.xlsx", Utc::now().format("%Y%m%d-%H%M%S"));
    let disposicion = format!("attachment; filename=\"{nombre}\"");
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static(
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ),
        )
        .header(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposicion)
                .map_err(|error| ApiError::interno(error.to_string()))?,
        )
        .body(Body::from(bytes))
        .map_err(|error| ApiError::interno(error.to_string()))
}

pub async fn reportes(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:reportes")?;

    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM darfes WHERE eliminado_en IS NULL")
        .fetch_one(&app.db)
        .await?;
    let por_estatus: Vec<(String, i64)> = sqlx::query_as(
        "SELECT estatus, count(*) FROM darfes WHERE eliminado_en IS NULL GROUP BY estatus",
    )
    .fetch_all(&app.db)
    .await?;
    let por_tipo: Vec<(String, i64)> = sqlx::query_as(
        "SELECT tipo, count(*) FROM darfes WHERE eliminado_en IS NULL GROUP BY tipo",
    )
    .fetch_all(&app.db)
    .await?;
    let por_banco: Vec<(String, i64)> = sqlx::query_as(
        "SELECT COALESCE(NULLIF(trim(banco), ''), 'Sin banco'), count(*)
         FROM darfes WHERE eliminado_en IS NULL
         GROUP BY 1 ORDER BY count(*) DESC LIMIT 10",
    )
    .fetch_all(&app.db)
    .await?;
    let por_mes: Vec<(String, i64)> = sqlx::query_as(
        "SELECT to_char(date_trunc('month', fecha), 'YYYY-MM') AS periodo, count(*)
         FROM darfes WHERE eliminado_en IS NULL
         GROUP BY 1 ORDER BY 1 DESC LIMIT 12",
    )
    .fetch_all(&app.db)
    .await?;
    let documentos: Vec<(String, i64)> = sqlx::query_as(
        "SELECT d.campo, count(*) FROM darfe_documentos d
         JOIN darfes r ON r.id=d.darfe_id
         WHERE r.eliminado_en IS NULL
         GROUP BY d.campo ORDER BY d.campo",
    )
    .fetch_all(&app.db)
    .await?;
    let recientes: Vec<(Uuid, String, NaiveDate, String, String)> = sqlx::query_as(
        "SELECT id, numero_darfe, fecha, nombre, estatus
         FROM darfes WHERE eliminado_en IS NULL ORDER BY creado_en DESC LIMIT 5",
    )
    .fetch_all(&app.db)
    .await?;

    let mapa = |filas: Vec<(String, i64)>| {
        let mut mapa = serde_json::Map::new();
        for (clave, valor) in filas {
            mapa.insert(clave, json!(valor));
        }
        Value::Object(mapa)
    };
    let lista = |filas: Vec<(String, i64)>| {
        filas
            .into_iter()
            .map(|(clave, total)| json!({ "clave": clave, "total": total }))
            .collect::<Vec<_>>()
    };

    Ok(Json(json!({
        "total": total,
        "por_estatus": mapa(por_estatus),
        "por_tipo": mapa(por_tipo),
        "por_banco": lista(por_banco),
        "por_mes": lista(por_mes),
        "documentos": mapa(documentos),
        "recientes": recientes.into_iter().map(|(id, numero, fecha, nombre, estatus)| json!({
            "id": id, "numero_darfe": numero, "fecha": fecha, "nombre": nombre, "estatus": estatus
        })).collect::<Vec<_>>(),
    })))
}

async fn consultar_lista(
    app: &AppState,
    filtro: &DarfeFiltro,
    paginar: bool,
) -> Result<(i64, Vec<Value>), ApiError> {
    let buscar = patron(&filtro.buscar);
    let banco = patron(&filtro.banco);
    let estatus = filtro
        .estatus
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let tipo = filtro
        .tipo
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let pagina = filtro.pagina.unwrap_or(1).max(1);
    let tamano = filtro.tamano.unwrap_or(25).clamp(1, 100);
    let (limite, offset) = if paginar {
        (tamano, (pagina - 1) * tamano)
    } else {
        (100_000_i64, 0_i64)
    };

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM darfes
         WHERE eliminado_en IS NULL
           AND ($1::text IS NULL OR (numero_darfe ILIKE $1 OR nombre ILIKE $1 OR descripcion ILIKE $1
                OR expediente ILIKE $1 OR registro ILIKE $1
                OR banco ILIKE $1 OR curp ILIKE $1 OR rfc ILIKE $1
                OR telefono ILIKE $1 OR correo ILIKE $1
                OR numero_cuenta ILIKE $1 OR tipo ILIKE $1))
           AND ($2::date IS NULL OR fecha >= $2)
           AND ($3::date IS NULL OR fecha <= $3)
           AND ($4::text IS NULL OR estatus = $4)
           AND ($5::text IS NULL OR banco ILIKE $5)
           AND ($6::text IS NULL OR tipo = $6)",
    )
    .bind(&buscar)
    .bind(filtro.fecha_desde)
    .bind(filtro.fecha_hasta)
    .bind(estatus)
    .bind(&banco)
    .bind(tipo)
    .fetch_one(&app.db)
    .await?;

    let filas: Vec<FilaDarfe> = sqlx::query_as(
        "SELECT d.id, d.numero_darfe, d.fecha, d.nombre, d.descripcion,
                d.monto::float8, d.numero_cuenta, d.expediente, d.registro,
                d.banco, d.curp, d.rfc,
                d.telefono, d.correo, d.tipo, d.estatus, d.campos_extra,
                ARRAY(SELECT campo FROM darfe_documentos WHERE darfe_id=d.id ORDER BY campo) AS documentos,
                (SELECT coincide FROM darfe_documentos WHERE darfe_id=d.id AND campo='DEPOSITO') AS deposito_coincide,
                d.folio_formato, d.folio_anio,
                d.actualizado_en
         FROM darfes d
         WHERE d.eliminado_en IS NULL
           AND ($1::text IS NULL OR (d.numero_darfe ILIKE $1 OR d.nombre ILIKE $1 OR d.descripcion ILIKE $1
                OR d.expediente ILIKE $1 OR d.registro ILIKE $1
                OR d.banco ILIKE $1 OR d.curp ILIKE $1 OR d.rfc ILIKE $1
                OR d.telefono ILIKE $1 OR d.correo ILIKE $1
                OR d.numero_cuenta ILIKE $1 OR d.tipo ILIKE $1))
           AND ($2::date IS NULL OR d.fecha >= $2)
           AND ($3::date IS NULL OR d.fecha <= $3)
           AND ($4::text IS NULL OR d.estatus = $4)
           AND ($5::text IS NULL OR d.banco ILIKE $5)
           AND ($6::text IS NULL OR d.tipo = $6)
         ORDER BY d.creado_en DESC, d.id DESC
         LIMIT $7 OFFSET $8",
    )
    .bind(&buscar)
    .bind(filtro.fecha_desde)
    .bind(filtro.fecha_hasta)
    .bind(estatus)
    .bind(&banco)
    .bind(tipo)
    .bind(limite)
    .bind(offset)
    .fetch_all(&app.db)
    .await?;

    let registros = filas
        .into_iter()
        .map(|fila| {
            json!({
                "id": fila.id,
                "numero_darfe": fila.numero_darfe,
                "fecha": fila.fecha,
                "nombre": fila.nombre,
                "descripcion": fila.descripcion,
                "monto": fila.monto,
                "numero_cuenta": fila.numero_cuenta,
                "expediente": fila.expediente,
                "registro": fila.registro,
                "banco": fila.banco,
                "curp": fila.curp,
                "rfc": fila.rfc,
                "telefono": fila.telefono,
                "correo": fila.correo,
                "tipo": fila.tipo,
                "estatus": fila.estatus,
                "campos_extra": fila.campos_extra,
                "documentos": fila.documentos,
                "deposito_coincide": fila.deposito_coincide,
                "folio_formato": fila.folio_formato,
                "folio_anio": fila.folio_anio,
            })
        })
        .collect();
    Ok((total, registros))
}

fn agregar_cambio(cambios: &mut Vec<Value>, campo: &str, anterior: Value, nuevo: Value) {
    if anterior != nuevo {
        cambios.push(json!({ "campo": campo, "anterior": anterior, "nuevo": nuevo }));
    }
}

fn cambios_darfe(
    anterior: &DarfeAnterior,
    datos: &DatosDarfe,
    descripcion: &str,
    extra: &Value,
) -> Vec<Value> {
    let mut cambios = Vec::new();
    agregar_cambio(
        &mut cambios,
        "numero_darfe",
        json!(&anterior.numero_darfe),
        json!(datos.numero_darfe),
    );
    agregar_cambio(
        &mut cambios,
        "fecha",
        json!(anterior.fecha.to_string()),
        json!(datos.fecha.to_string()),
    );
    agregar_cambio(
        &mut cambios,
        "nombre",
        json!(&anterior.nombre),
        json!(datos.nombre),
    );
    agregar_cambio(
        &mut cambios,
        "expediente",
        json!(&anterior.expediente),
        json!(datos.expediente),
    );
    agregar_cambio(
        &mut cambios,
        "registro",
        json!(&anterior.registro),
        json!(datos.registro),
    );
    agregar_cambio(
        &mut cambios,
        "banco",
        json!(&anterior.banco),
        json!(datos.banco),
    );
    agregar_cambio(
        &mut cambios,
        "curp",
        json!(&anterior.curp),
        json!(datos.curp),
    );
    agregar_cambio(&mut cambios, "rfc", json!(&anterior.rfc), json!(datos.rfc));
    agregar_cambio(
        &mut cambios,
        "telefono",
        json!(&anterior.telefono),
        json!(datos.telefono),
    );
    agregar_cambio(
        &mut cambios,
        "correo",
        json!(&anterior.correo),
        json!(datos.correo),
    );
    agregar_cambio(
        &mut cambios,
        "descripcion",
        json!(&anterior.descripcion),
        json!(descripcion),
    );
    if format!("{:.2}", anterior.monto) != format!("{:.2}", datos.monto) {
        agregar_cambio(
            &mut cambios,
            "monto",
            json!(anterior.monto),
            json!(datos.monto),
        );
    }
    agregar_cambio(
        &mut cambios,
        "numero_cuenta",
        json!(&anterior.numero_cuenta),
        json!(datos.numero_cuenta),
    );
    agregar_cambio(
        &mut cambios,
        "estatus",
        json!(&anterior.estatus),
        json!(datos.estatus),
    );
    agregar_cambio(
        &mut cambios,
        "campos_extra",
        anterior.campos_extra.clone(),
        extra.clone(),
    );
    cambios
}

async fn consultar(app: &AppState, id: Uuid) -> Result<Value, ApiError> {
    let fila: Option<FilaDarfe> = sqlx::query_as(
        "SELECT d.id, d.numero_darfe, d.fecha, d.nombre, d.descripcion,
                d.monto::float8, d.numero_cuenta, d.expediente, d.registro,
                d.banco, d.curp, d.rfc,
                d.telefono, d.correo, d.tipo, d.estatus, d.campos_extra,
                ARRAY(SELECT campo FROM darfe_documentos WHERE darfe_id=d.id ORDER BY campo) AS documentos,
                (SELECT coincide FROM darfe_documentos WHERE darfe_id=d.id AND campo='DEPOSITO') AS deposito_coincide,
                d.folio_formato, d.folio_anio,
                d.actualizado_en
         FROM darfes d WHERE d.id=$1 AND d.eliminado_en IS NULL",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let Some(fila) = fila else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };
    Ok(json!({
        "id": fila.id,
        "numero_darfe": fila.numero_darfe,
        "fecha": fila.fecha,
        "nombre": fila.nombre,
        "descripcion": fila.descripcion,
        "monto": fila.monto,
        "numero_cuenta": fila.numero_cuenta,
        "expediente": fila.expediente,
        "registro": fila.registro,
        "banco": fila.banco,
        "curp": fila.curp,
        "rfc": fila.rfc,
        "telefono": fila.telefono,
        "correo": fila.correo,
        "tipo": fila.tipo,
        "estatus": fila.estatus,
        "campos_extra": fila.campos_extra,
        "documentos": fila.documentos,
        "deposito_coincide": fila.deposito_coincide,
        "folio_formato": fila.folio_formato,
        "folio_anio": fila.folio_anio,
        "actualizado_en": fila.actualizado_en,
    }))
}

fn validar(input: DarfeInput) -> Result<DatosDarfe, ApiError> {
    let numero_darfe = input.numero_darfe.trim().to_string();
    if numero_darfe.is_empty() || numero_darfe.chars().count() > 100 {
        return Err(ApiError::inprocesable(
            "El número de DARFE es obligatorio y admite hasta 100 caracteres",
        ));
    }
    let nombre = input.nombre.trim().to_string();
    if nombre.is_empty() || nombre.chars().count() > 200 {
        return Err(ApiError::inprocesable(
            "El nombre es obligatorio y admite hasta 200 caracteres",
        ));
    }
    let tipo = input.tipo.trim().to_uppercase();
    if !TIPOS_DARFE.contains(&tipo.as_str()) {
        return Err(ApiError::inprocesable(
            "El tipo de apoyo no está permitido",
        ));
    }
    let estatus = input.estatus.trim().to_uppercase();
    if !["PENDIENTE", "INCOMPLETO", "COMPLETO"].contains(&estatus.as_str()) {
        return Err(ApiError::inprocesable(
            "El estatus debe ser PENDIENTE, INCOMPLETO o COMPLETO",
        ));
    }
    if !input.monto.is_finite() || input.monto < 0.0 || input.monto > 1_000_000_000_000.0 {
        return Err(ApiError::inprocesable("El monto no es válido"));
    }
    let monto = (input.monto * 100.0).round() / 100.0;
    let campo = |valor: String, max: usize, nombre_campo: &str| -> Result<String, ApiError> {
        let valor = valor.trim().to_string();
        if valor.chars().count() > max {
            return Err(ApiError::inprocesable(format!(
                "{nombre_campo} admite hasta {max} caracteres"
            )));
        }
        Ok(valor)
    };
    if input.campos_extra.len() > 30 {
        return Err(ApiError::inprocesable(
            "El registro admite hasta 30 campos adicionales",
        ));
    }
    let mut campos_extra = Vec::with_capacity(input.campos_extra.len());
    for extra in input.campos_extra {
        let nombre_extra = extra.nombre.trim().to_string();
        if nombre_extra.is_empty() || nombre_extra.chars().count() > 80 {
            return Err(ApiError::inprocesable(
                "Cada campo adicional requiere un nombre de hasta 80 caracteres",
            ));
        }
        if extra.valor.chars().count() > 500 {
            return Err(ApiError::inprocesable(
                "Cada valor adicional admite hasta 500 caracteres",
            ));
        }
        campos_extra.push(CampoExtra {
            nombre: nombre_extra,
            valor: extra.valor.trim().to_string(),
        });
    }

    let correo = campo(input.correo, 200, "El correo")?;
    if !correo.is_empty()
        && (correo.contains(char::is_whitespace)
            || !correo.contains('@')
            || correo.starts_with('@')
            || correo.ends_with('@'))
    {
        return Err(ApiError::inprocesable(
            "El correo no tiene un formato válido",
        ));
    }

    Ok(DatosDarfe {
        numero_darfe,
        fecha: input.fecha,
        nombre,
        expediente: campo(
            normalizar_numero(input.expediente.trim()),
            200,
            "El expediente",
        )?,
        registro: campo(input.registro, 100, "El registro")?,
        banco: campo(input.banco, 120, "El banco")?,
        curp: campo(input.curp.to_uppercase(), 18, "La CURP")?,
        rfc: campo(input.rfc.to_uppercase(), 13, "El RFC")?,
        telefono: campo(input.telefono, 30, "El teléfono")?,
        correo: correo,
        descripcion: campo(input.descripcion, 500, "La descripción")?,
        monto,
        numero_cuenta: campo(input.numero_cuenta, 50, "El número de cuenta")?,
        tipo,
        estatus,
        campos_extra,
    })
}

fn patron(valor: &Option<String>) -> Option<String> {
    valor
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| format!("%{v}%"))
}

fn duplicado(error: sqlx::Error) -> ApiError {
    if error
        .as_database_error()
        .map(|base| base.is_unique_violation())
        .unwrap_or(false)
    {
        return ApiError::conflicto("Ya existe un DARFE con ese número");
    }
    ApiError::from(error)
}

fn error_excel(error: rust_xlsxwriter::XlsxError) -> ApiError {
    ApiError::interno(format!("No se pudo generar el Excel: {error}"))
}

pub async fn generar_formato(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    user.exigir("darfes:editar")?;

    // El folio reinicia cada año calendario en la zona de México central.
    let fecha_recibo = (Utc::now() - Duration::hours(6)).date_naive();
    let anio = fecha_recibo.year();

    let mut tx = app.db.begin().await?;
    let fila: Option<(
        String,
        String,
        String,
        f64,
        String,
        String,
        Option<i16>,
        Option<NaiveDate>,
        Option<i32>,
        Option<i32>,
    )> = sqlx::query_as(
        "SELECT numero_darfe, expediente, nombre, monto::float8, descripcion, tipo, item_canasta,
                formato_fecha, folio_formato, folio_anio
         FROM darfes WHERE id=$1 AND eliminado_en IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((
        numero_darfe,
        expediente,
        nombre,
        monto,
        descripcion,
        tipo,
        item_canasta,
        formato_fecha,
        folio_actual,
        anio_actual,
    )) = fila
    else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };

    let (folio, folio_anio) = match (folio_actual, anio_actual) {
        (Some(folio), Some(anio_folio)) => (folio, anio_folio),
        _ => {
            // El contador puede quedar por debajo de los folios ya asignados
            // (por ejemplo, tras editar o quitar un folio manualmente). Se
            // reconcilia con el máximo del año dentro de la misma sentencia
            // para no chocar con el índice único darfes_folio_formato.
            let folio: i32 = sqlx::query_scalar(
                "INSERT INTO darfe_folios (anio, ultimo)
                 VALUES (
                     $1,
                     GREATEST(
                         556,
                         COALESCE(
                             (SELECT MAX(folio_formato) FROM darfes WHERE folio_anio = $1),
                             556
                         )
                     ) + 1
                 )
                 ON CONFLICT (anio) DO UPDATE
                 SET ultimo = GREATEST(
                     darfe_folios.ultimo,
                     COALESCE(
                         (SELECT MAX(folio_formato) FROM darfes WHERE folio_anio = $1),
                         556
                     )
                 ) + 1
                 RETURNING ultimo",
            )
            .bind(anio)
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE darfes
                 SET folio_formato=$2, folio_anio=$3, formato_fecha=$4,
                     actualizado_por=$5, actualizado_en=now()
                 WHERE id=$1",
            )
            .bind(id)
            .bind(folio)
            .bind(anio)
            .bind(fecha_recibo)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
            (folio, anio)
        }
    };
    let fecha_formato = formato_fecha.unwrap_or(fecha_recibo);

    let docx = generar_recibo_docx(
        folio,
        &numero_darfe,
        &expediente,
        &nombre,
        monto,
        &descripcion,
        &tipo,
        item_canasta,
        fecha_formato,
    )?;

    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.formato",
        "darfes",
        id,
        "EXITO",
        json!({ "folio": folio, "anio": folio_anio }),
    )
    .await?;
    tx.commit().await?;

    let disposicion = format!("attachment; filename=\"Recibo-{folio}.docx\"");
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static(
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            ),
        )
        .header(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposicion)
                .map_err(|error| ApiError::interno(error.to_string()))?,
        )
        .body(Body::from(docx))
        .map_err(|error| ApiError::interno(error.to_string()))
}

pub async fn actualizar_folio(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<FolioInput>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:folio")?;
    if input.folio <= 0 {
        return Err(ApiError::inprocesable(
            "El folio debe ser un número positivo",
        ));
    }
    let fecha_hoy = (Utc::now() - Duration::hours(6)).date_naive();
    let anio_actual = fecha_hoy.year();
    let mut tx = app.db.begin().await?;
    let fila: Option<(Option<i32>,)> = sqlx::query_as(
        "SELECT folio_anio FROM darfes WHERE id=$1 AND eliminado_en IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((folio_anio,)) = fila else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };
    let anio = folio_anio.unwrap_or(anio_actual);

    sqlx::query(
        "UPDATE darfes
         SET folio_formato=$2, folio_anio=$3, formato_fecha=COALESCE(formato_fecha,$4),
             actualizado_por=$5, actualizado_en=now()
         WHERE id=$1",
    )
    .bind(id)
    .bind(input.folio)
    .bind(anio)
    .bind(fecha_hoy)
    .bind(user.id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .map(|base| base.is_unique_violation())
            .unwrap_or(false)
        {
            ApiError::conflicto("Ese folio ya está asignado en el año")
        } else {
            ApiError::from(error)
        }
    })?;

    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.folio.editar",
        "darfes",
        id,
        "EXITO",
        json!({ "folio": input.folio, "anio": anio }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(consultar(&app, id).await?))
}

pub async fn quitar_folio(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("darfes:folio")?;
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo el administrador puede quitar el folio de un DARFE",
        ));
    }

    let mut tx = app.db.begin().await?;
    let fila: Option<(Option<i32>, Option<i32>, Option<NaiveDate>)> = sqlx::query_as(
        "SELECT folio_formato, folio_anio, formato_fecha
         FROM darfes WHERE id=$1 AND eliminado_en IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((folio, anio, formato_fecha)) = fila else {
        return Err(ApiError::no_encontrado("DARFE no encontrado"));
    };

    // Si ya no tiene folio, la operación es idempotente y no genera un evento vacío.
    if folio.is_none() && anio.is_none() && formato_fecha.is_none() {
        tx.commit().await?;
        return Ok(Json(consultar(&app, id).await?));
    }

    sqlx::query(
        "UPDATE darfes
         SET folio_formato=NULL, folio_anio=NULL, formato_fecha=NULL,
             actualizado_por=$2, actualizado_en=now()
         WHERE id=$1",
    )
    .bind(id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    audit::registrar(
        &mut tx,
        Some(user.id),
        "darfes.folio.quitar",
        "darfes",
        id,
        "EXITO",
        json!({
            "folio": folio,
            "anio": anio,
            "formato_fecha": formato_fecha,
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(consultar(&app, id).await?))
}

#[allow(clippy::too_many_arguments)]
fn generar_recibo_docx(
    folio: i32,
    numero_darfe: &str,
    expediente: &str,
    nombre: &str,
    monto: f64,
    descripcion: &str,
    tipo: &str,
    item_canasta: Option<i16>,
    fecha: NaiveDate,
) -> Result<Vec<u8>, ApiError> {
    let anio = fecha.year().to_string();
    let mes = nombre_mes(fecha.month());
    let (medida, detalle) = if tipo == "CANASTA" {
        (
            "CANASTA BASICA",
            item_canasta
                .map(|item| format!("{item} DE 3"))
                .unwrap_or_else(|| descripcion.trim().to_string()),
        )
    } else {
        (
            "OTRAS AYUDAS",
            if tipo == "REEMBOLSO" && !descripcion.trim().is_empty() {
                descripcion.trim().to_string()
            } else {
                tipo.to_string()
            },
        )
    };
    let detalle = if detalle.trim().is_empty() {
        "APOYO".to_string()
    } else {
        detalle
    };

    let plantilla: &[u8] = include_bytes!("../../assets/plantillas/recibo_ayuda.docx");
    let mut archivo = zip::ZipArchive::new(std::io::Cursor::new(plantilla)).map_err(|error| {
        ApiError::interno(format!("No se pudo abrir la plantilla del recibo: {error}"))
    })?;
    let mut salida = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opciones = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    for indice in 0..archivo.len() {
        let mut entrada = archivo.by_index(indice).map_err(|error| {
            ApiError::interno(format!("No se pudo leer la plantilla del recibo: {error}"))
        })?;
        let nombre_archivo = entrada
            .name()
            .map_err(|error| {
                ApiError::interno(format!("Nombre inválido en la plantilla del recibo: {error}"))
            })?
            .to_string();
        if nombre_archivo.ends_with('/') {
            continue;
        }
        let mut contenido = Vec::new();
        entrada.read_to_end(&mut contenido).map_err(|error| {
            ApiError::interno(format!("No se pudo leer la plantilla del recibo: {error}"))
        })?;
        if nombre_archivo == "word/document.xml" {
            let xml = String::from_utf8(contenido).map_err(|error| {
                ApiError::interno(format!("La plantilla del recibo no es UTF-8: {error}"))
            })?;
            contenido = reemplazar_plantilla(
                &xml,
                folio,
                numero_darfe,
                expediente,
                nombre,
                monto,
                &anio,
                mes,
                medida,
                &detalle,
            )
            .into_bytes();
        }
        salida.start_file(nombre_archivo, opciones).map_err(|error| {
            ApiError::interno(format!("No se pudo escribir el recibo: {error}"))
        })?;
        salida.write_all(&contenido).map_err(|error| {
            ApiError::interno(format!("No se pudo escribir el recibo: {error}"))
        })?;
    }

    let cursor = salida.finish().map_err(|error| {
        ApiError::interno(format!("No se pudo cerrar el recibo generado: {error}"))
    })?;
    Ok(cursor.into_inner())
}

#[allow(clippy::too_many_arguments)]
fn reemplazar_plantilla(
    xml: &str,
    folio: i32,
    numero_darfe: &str,
    expediente: &str,
    nombre: &str,
    monto: f64,
    anio: &str,
    mes: &str,
    medida: &str,
    detalle: &str,
) -> String {
    let mut xml = normalizar_marcadores(xml);
    if medida == "CANASTA BASICA" {
        xml = xml.replace("OTRAS AYUDAS", "CANASTA BASICA");
    }
    xml = xml.replace("{{YEAR_ACTUAL}}(FAARI)", &format!("{anio} (FAARI)"));
    xml = xml.replace("DE{{MES_ACTUAL}}DEL", &format!("DE {mes} DEL"));
    // El recibo muestra el número de expediente; si el DARFE no lo tiene,
    // se conserva el número de DARFE para no dejar el campo vacío.
    let numero_expediente = if expediente.trim().is_empty() {
        numero_darfe
    } else {
        expediente.trim()
    };
    let reemplazos = [
        ("{{FOLIO}}", folio.to_string()),
        ("{{BENEFICIARIO}}", escapar_xml(nombre)),
        ("{{MONTO}}", monto_con_comas(monto)),
        ("{{No_DARFE}}", escapar_xml(numero_expediente)),
        ("{{TIPO}}", escapar_xml(detalle)),
        ("{{MES_ACTUAL}}", mes.to_string()),
        ("{{YEAR_ACTUAL}}", anio.to_string()),
    ];
    for (marcador, valor) in reemplazos {
        xml = xml.replace(marcador, &valor);
    }
    xml
}

/// Une los marcadores que Word haya dividido entre varias ejecuciones de texto.
fn normalizar_marcadores(xml: &str) -> String {
    let marcador = Regex::new(r"\{\{[\s\S]*?\}\}").expect("regex de marcadores");
    let etiquetas = Regex::new(r"<[^>]*>").expect("regex de etiquetas");
    marcador
        .replace_all(xml, |capturas: &regex::Captures| {
            let span = capturas.get(0).map(|m| m.as_str()).unwrap_or_default();
            let texto = etiquetas.replace_all(span, "");
            let limpio = texto
                .trim()
                .trim_start_matches("{{")
                .trim_end_matches("}}")
                .trim();
            let mut resultado = String::from("{{");
            resultado.push_str(limpio);
            resultado.push_str("}}");
            resultado
        })
        .to_string()
}

fn escapar_xml(texto: &str) -> String {
    texto
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn monto_con_comas(monto: f64) -> String {
    let texto = format!("{monto:.2}");
    let (entero, decimales) = texto.split_once('.').unwrap_or((texto.as_str(), "00"));
    let signo = if entero.starts_with('-') { "-" } else { "" };
    let digitos = entero.trim_start_matches('-');
    let mut agrupado = String::new();
    for (indice, caracter) in digitos.chars().enumerate() {
        if indice > 0 && (digitos.len() - indice) % 3 == 0 {
            agrupado.push(',');
        }
        agrupado.push(caracter);
    }
    format!("{signo}{agrupado}.{decimales}")
}

fn nombre_mes(mes: u32) -> &'static str {
    match mes {
        1 => "ENERO",
        2 => "FEBRERO",
        3 => "MARZO",
        4 => "ABRIL",
        5 => "MAYO",
        6 => "JUNIO",
        7 => "JULIO",
        8 => "AGOSTO",
        9 => "SEPTIEMBRE",
        10 => "OCTUBRE",
        11 => "NOVIEMBRE",
        12 => "DICIEMBRE",
        _ => "",
    }
}

pub(crate) fn validar_deposito(
    contenido: &[u8],
    cuenta_capturada: &str,
    monto_capturado: f64,
    nombre_capturado: &str,
) -> (Value, Option<bool>) {
    let texto = match extract_text_from_mem(contenido) {
        Ok(texto) => texto,
        Err(error) => {
            return (
                json!({ "error": format!("No se pudo leer el PDF: {error}") }),
                Some(false),
            )
        }
    };
    comparar_deposito(&texto, cuenta_capturada, monto_capturado, nombre_capturado)
}

fn comparar_deposito(
    texto: &str,
    cuenta_capturada: &str,
    monto_capturado: f64,
    nombre_capturado: &str,
) -> (Value, Option<bool>) {
    let extraido = extraer_deposito(texto);

    let cuenta_normalizada = solo_digitos(cuenta_capturada);
    let cuenta_ok = !cuenta_normalizada.is_empty()
        && extraido
            .numero_cuenta
            .as_deref()
            .map(|cuenta| solo_digitos(cuenta) == cuenta_normalizada)
            .unwrap_or(false);
    let monto_ok = extraido
        .monto
        .map(|valor| (valor - monto_capturado).abs() < 0.01)
        .unwrap_or(false);
    let nombre_ok = extraido
        .nombre
        .as_deref()
        .map(|valor| {
            let capturado = normalizar_nombre(nombre_capturado);
            let encontrado = normalizar_nombre(valor);
            !capturado.is_empty()
                && (encontrado.contains(&capturado) || capturado.contains(&encontrado))
        })
        .unwrap_or(false);

    let mut diferencias = Vec::new();
    if !cuenta_ok {
        diferencias.push("El número de cuenta no coincide");
    }
    if !monto_ok {
        diferencias.push("El monto no coincide");
    }
    if !nombre_ok {
        diferencias.push("El nombre no coincide");
    }
    let coincide = diferencias.is_empty();
    (
        json!({
            "numero_cuenta": extraido.numero_cuenta,
            "monto": extraido.monto,
            "nombre": extraido.nombre,
            "rfc": extraido.rfc,
            "banco": extraido.banco,
            "fecha": extraido.fecha,
            "concepto": extraido.concepto,
            "diferencias": diferencias,
        }),
        Some(coincide),
    )
}

/// Extrae del PDF los datos que el formulario de DARFES puede autollenar.
pub(crate) fn leer_deposito_pdf(contenido: &[u8]) -> Result<Value, ApiError> {
    let texto = extract_text_from_mem(contenido).map_err(|error| {
        ApiError::inprocesable(format!("No se pudo leer el PDF del depósito: {error}"))
    })?;
    let extraido = extraer_deposito(&texto);
    if extraido.numero_cuenta.is_none()
        && extraido.monto.is_none()
        && extraido.nombre.is_none()
        && extraido.rfc.is_none()
        && extraido.banco.is_none()
        && extraido.fecha.is_none()
        && extraido.concepto.is_none()
    {
        return Err(ApiError::inprocesable(
            "No se encontraron datos de depósito reconocibles en el PDF",
        ));
    }
    Ok(json!({
        "nombre": extraido.nombre,
        "numero_cuenta": extraido.numero_cuenta,
        "rfc": extraido.rfc,
        "banco": extraido.banco,
        "monto": extraido.monto,
        "fecha": extraido.fecha,
        "concepto": extraido.concepto,
    }))
}

struct DepositoExtraido {
    numero_cuenta: Option<String>,
    monto: Option<f64>,
    nombre: Option<String>,
    rfc: Option<String>,
    banco: Option<String>,
    fecha: Option<NaiveDate>,
    concepto: Option<String>,
}

fn extraer_deposito(texto: &str) -> DepositoExtraido {
    // En los reportes SPEI la CLABE del beneficiario aparece como
    // `Cuenta/CLABE/Celular`. La cuenta del ordenante (la institución) no debe
    // compararse contra el DARFE.
    let cuenta = valor_etiqueta(
        texto,
        &[
            "cuenta/clabe/celular",
            "cuenta / clabe / celular",
            "clabe interbancaria",
            "clabe",
            "numero de cuenta",
            "no. de cuenta",
            "cuenta",
        ],
    )
    .map(|valor| solo_digitos(&valor))
    .filter(|valor| valor.len() >= 8);

    // `Importe a Transferir` es el monto en los reportes SPEI; se aceptan
    // además las etiquetas habituales de los comprobantes de depósito.
    let monto = valor_etiqueta(
        texto,
        &[
            "importe a transferir",
            "monto",
            "importe",
            "total",
            "deposito",
        ],
    )
    .and_then(|valor| primer_numero(&valor))
    .or_else(|| {
        capturar(
            texto,
            r"(?i)(?:monto|importe|total)[^\d]{0,40}([0-9][0-9,]*(?:\.[0-9]{1,2})?)",
        )
        .and_then(|valor| monto_numero(&valor))
    });

    // El nombre relevante es el del beneficiario, no el del ordenante.
    let nombre = valor_etiqueta(
        texto,
        &[
            "nombre del beneficiario",
            "beneficiario",
            "nombre del titular",
            "titular",
            "nombre",
        ],
    )
    .filter(|valor| valor.chars().count() >= 3);

    let rfc = valor_etiqueta(
        texto,
        &[
            "rfc beneficiario",
            "rfc del beneficiario",
            "rfc titular",
            "rfc del titular",
        ],
    )
    .and_then(|valor| limpiar_rfc(&valor));

    let banco = valor_etiqueta(
        texto,
        &[
            "banco destino",
            "banco del beneficiario",
            "banco receptor",
            "banco",
        ],
    )
    .map(|valor| valor.trim().to_string())
    .filter(|valor| !valor.is_empty());

    let fecha = valor_etiqueta(
        texto,
        &[
            "fecha aplicacion",
            "fecha de aplicacion",
            "fecha del deposito",
            "fecha de deposito",
        ],
    )
    .and_then(|valor| parsear_fecha_deposito(&valor));

    let concepto = valor_etiqueta(
        texto,
        &[
            "concepto de la transferencia",
            "concepto de transferencia",
            "concepto",
        ],
    )
    .map(|valor| valor.chars().take(500).collect::<String>())
    .filter(|valor| !valor.trim().is_empty());

    DepositoExtraido {
        numero_cuenta: cuenta,
        monto,
        nombre,
        rfc,
        banco,
        fecha,
        concepto,
    }
}

fn limpiar_rfc(valor: &str) -> Option<String> {
    let token = valor.split_whitespace().next()?;
    let rfc: String = token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '&' | 'Ñ' | 'ñ'))
        .collect::<String>()
        .to_uppercase();
    let longitud = rfc.chars().count();
    (10..=13).contains(&longitud).then_some(rfc)
}

fn parsear_fecha_deposito(valor: &str) -> Option<NaiveDate> {
    let token = valor
        .split_whitespace()
        .next()?
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != '-');
    ["%d/%m/%Y", "%d-%m-%Y", "%Y-%m-%d", "%d/%m/%y"]
        .into_iter()
        .find_map(|formato| NaiveDate::parse_from_str(token, formato).ok())
}

/// Devuelve el texto que sigue a la primera etiqueta encontrada, comparando
/// sin distinguir mayúsculas ni acentos. Las etiquetas se evalúan en orden de
/// prioridad, de modo que una etiqueta específica gana sobre una genérica.
fn valor_etiqueta(texto: &str, etiquetas: &[&str]) -> Option<String> {
    for etiqueta in etiquetas {
        let buscada = plegar(etiqueta);
        for linea in texto.lines() {
            let limpia = linea.trim();
            let plegada = plegar(limpia);
            if !plegada.starts_with(&buscada) {
                continue;
            }
            let generica = matches!(*etiqueta, "cuenta" | "nombre");
            if generica && plegada.contains("ordenante") {
                continue;
            }
            let caracteres = buscada.chars().count();
            let resto: String = limpia
                .chars()
                .skip(caracteres)
                .collect::<String>()
                .trim_start_matches([':', ' ', '\t'])
                .trim()
                .to_string();
            if !resto.is_empty() {
                return Some(resto);
            }
        }
    }
    None
}

fn primer_numero(texto: &str) -> Option<f64> {
    let capturado = capturar(texto, r"([0-9][0-9,]*(?:\.[0-9]{1,2})?)")?;
    monto_numero(&capturado)
}

fn capturar(texto: &str, patron: &str) -> Option<String> {
    Regex::new(patron)
        .ok()?
        .captures(texto)?
        .get(1)
        .map(|coincidencia| coincidencia.as_str().trim().to_string())
}

fn solo_digitos(texto: &str) -> String {
    texto.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn monto_numero(texto: &str) -> Option<f64> {
    texto.replace(',', "").trim().parse::<f64>().ok()
}

/// Minúsculas y sin acentos. Conserva un carácter por cada carácter de
/// entrada para poder recortar la línea original por posición.
fn plegar(texto: &str) -> String {
    texto
        .chars()
        .map(|c| match c {
            'Á' | 'À' | 'Ä' | 'Â' | 'á' | 'à' | 'ä' | 'â' => 'a',
            'É' | 'È' | 'Ë' | 'Ê' | 'é' | 'è' | 'ë' | 'ê' => 'e',
            'Í' | 'Ì' | 'Ï' | 'Î' | 'í' | 'ì' | 'ï' | 'î' => 'i',
            'Ó' | 'Ò' | 'Ö' | 'Ô' | 'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'Ú' | 'Ù' | 'Ü' | 'Û' | 'ú' | 'ù' | 'ü' | 'û' => 'u',
            'Ñ' | 'ñ' => 'n',
            otro => otro.to_ascii_lowercase(),
        })
        .collect()
}

fn normalizar_nombre(texto: &str) -> String {
    plegar(texto)
        .to_uppercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use genpdf::{
        elements::Paragraph,
        fonts::{FontData, FontFamily},
        Document,
    };

    fn pdf_con(lineas: &[&str]) -> Vec<u8> {
        let fuente = FontData::new(
            include_bytes!("../../assets/NotoSans-Regular.ttf").to_vec(),
            None,
        )
        .expect("fuente del PDF");
        let familia = FontFamily {
            regular: fuente.clone(),
            bold: fuente.clone(),
            italic: fuente.clone(),
            bold_italic: fuente,
        };
        let mut documento = Document::new(familia);
        documento.set_font_size(11);
        for linea in lineas {
            documento.push(Paragraph::new(*linea));
        }
        let mut pdf = Vec::new();
        documento.render(&mut pdf).expect("PDF en memoria");
        pdf
    }

    #[test]
    fn el_deposito_coincide_con_cuenta_monto_y_nombre() {
        let pdf = pdf_con(&[
            "Comprobante de deposito",
            "Numero de cuenta: 1234567890",
            "Monto: $1,500.50",
            "Nombre: JUAN PEREZ LOPEZ",
        ]);
        let (extraidos, coincide) =
            validar_deposito(&pdf, "1234567890", 1500.50, "Juan Pérez López");
        assert_eq!(coincide, Some(true), "{extraidos}");
        assert_eq!(extraidos["numero_cuenta"], "1234567890");
        assert_eq!(extraidos["monto"], 1500.50);
    }

    #[test]
    fn el_deposito_reporta_las_diferencias() {
        let pdf = pdf_con(&[
            "Numero de cuenta: 9999999999",
            "Monto: $1,500.50",
            "Nombre: JUAN PEREZ LOPEZ",
        ]);
        let (extraidos, coincide) =
            validar_deposito(&pdf, "1234567890", 1500.50, "Juan Pérez López");
        assert_eq!(coincide, Some(false), "{extraidos}");
        let diferencias = extraidos["diferencias"].as_array().expect("diferencias");
        assert!(
            diferencias
                .iter()
                .any(|valor| valor.as_str().unwrap_or("").contains("cuenta")),
            "{extraidos}"
        );
    }

    #[test]
    fn interpreta_el_reporte_spei_del_banco() {
        // Estructura real de un "Reporte de Transferencia a Nacionales SPEI",
        // con datos ficticios.
        let texto = "\
Reporte de Transferencia a Nacionales SPEI BANCO MERCANTIL DEL NORTE S.A.
RFC: BMN-930209-927
18/11/2026 10:42
Cuenta/ CLABE Ordenante 1257199978
Nombre del Ordenante DEPENDENCIA ORDENANTE
RFC o CURP del Ordenante CEE200101A29
Moneda MXP
Nombre del Beneficiario MARIA LOPEZ HERNANDEZ
Cuenta/CLABE/Celular 012345678901234567
RFC Beneficiario LOPM900101ABC
Banco Destino AZTECA
Importe a Transferir $1,234.56
IVA $0.00
Fecha Aplicación 18/11/2026
Concepto de la Transferencia APOYO CANASTA ALIMENTOS 1RA MARIA LOPEZ
Clave de Rastreo 8846APR1202611186031515573";
        let (extraidos, coincide) = comparar_deposito(
            texto,
            "012345678901234567",
            1234.56,
            "María López Hernández",
        );
        assert_eq!(coincide, Some(true), "{extraidos}");
        // La cuenta del ordenante no debe tomarse como la del beneficiario.
        assert_eq!(extraidos["numero_cuenta"], "012345678901234567");
        assert_eq!(extraidos["monto"], 1234.56);
        assert_eq!(extraidos["nombre"], "MARIA LOPEZ HERNANDEZ");
        assert_eq!(extraidos["rfc"], "LOPM900101ABC");
        assert_eq!(extraidos["banco"], "AZTECA");
        assert_eq!(extraidos["fecha"], "2026-11-18");
        assert_eq!(
            extraidos["concepto"],
            "APOYO CANASTA ALIMENTOS 1RA MARIA LOPEZ"
        );
    }

    #[test]
    fn leer_deposito_pdf_devuelve_los_campos_del_formulario() {
        let pdf = pdf_con(&[
            "Reporte de Transferencia a Nacionales SPEI BANCO MERCANTIL DEL NORTE S.A.",
            "RFC: BMN-930209-927",
            "Cuenta/ CLABE Ordenante 1257199978",
            "Nombre del Ordenante DEPENDENCIA ORDENANTE",
            "RFC o CURP del Ordenante CEE200101A29",
            "Nombre del Beneficiario MARIA LOPEZ HERNANDEZ",
            "Cuenta/CLABE/Celular 012345678901234567",
            "RFC Beneficiario LOPM900101ABC",
            "Banco Destino BANCO DE PRUEBA",
            "Importe a Transferir $1,234.56",
            "Fecha Aplicación 18/11/2026",
            "Concepto de la Transferencia APOYO DE PRUEBA MARIA LOPEZ",
            "Fecha Captura 18/11/2026 11:29:13 a. m.",
        ]);
        let datos = leer_deposito_pdf(&pdf).expect("datos del depósito");
        assert_eq!(datos["nombre"], "MARIA LOPEZ HERNANDEZ");
        assert_eq!(datos["numero_cuenta"], "012345678901234567");
        assert_eq!(datos["rfc"], "LOPM900101ABC");
        assert_eq!(datos["banco"], "BANCO DE PRUEBA");
        assert_eq!(datos["monto"], 1234.56);
        assert_eq!(datos["fecha"], "2026-11-18");
        assert_eq!(datos["concepto"], "APOYO DE PRUEBA MARIA LOPEZ");
    }

    #[test]
    fn leer_deposito_pdf_rechaza_un_documento_sin_datos() {
        let pdf = pdf_con(&["Documento sin información de depósito"]);
        let error = leer_deposito_pdf(&pdf).expect_err("debe rechazar el PDF");
        assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn el_reporte_spei_detecta_un_importe_distinto() {
        let texto = "\
Cuenta/CLABE/Celular 012345678901234567
Nombre del Beneficiario MARIA LOPEZ HERNANDEZ
Importe a Transferir $1,234.56";
        let (extraidos, coincide) = comparar_deposito(
            texto,
            "012345678901234567",
            1200.00,
            "María López Hernández",
        );
        assert_eq!(coincide, Some(false), "{extraidos}");
        assert_eq!(extraidos["diferencias"][0], "El monto no coincide");
    }

    #[test]
    fn genera_recibo_docx_valido() {
        let docx = generar_recibo_docx(
            557,
            "DARFE-PRUEBA-1",
            "EXP-DARFE-1",
            "María López & Hernández",
            1234.56,
            "Apoyo de prueba <2026>",
            "REEMBOLSO",
            None,
            NaiveDate::from_ymd_opt(2026, 11, 18).expect("fecha"),
        )
        .expect("recibo DOCX");
        assert!(docx.starts_with(b"PK"), "debe ser un ZIP/DOCX");
        let mut archivo =
            zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("DOCX válido");
        let mut xml = String::new();
        archivo
            .by_name("word/document.xml")
            .expect("document.xml")
            .read_to_string(&mut xml)
            .expect("leer document.xml");
        assert!(xml.contains("557"), "folio en el recibo");
        assert!(xml.contains("MARIA") || xml.contains("María"), "beneficiario");
    }
}
