use axum::{
    body::{to_bytes, Body},
    extract::{Path, State},
    http::{header, HeaderValue, StatusCode},
    response::Response,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path as RutaFs, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::process::Command;
use url::Url;
use uuid::Uuid;

use crate::{api::entrada::ApiJson, audit, auth::AuthUser, error::ApiError, AppState};

/// Tamaño máximo admitido para respaldos y restauraciones (512 MiB).
const LIMITE_RESPALDO: usize = 512 * 1024 * 1024;
/// Longitud máxima de mensajes de error de herramientas externas en bitácora/respuesta.
const MAX_LONGITUD_ERROR: usize = 500;

/// Impide que dos restauraciones se ejecuten al mismo tiempo.
static RESTAURACION_EN_CURSO: AtomicBool = AtomicBool::new(false);

struct GuardiaRestauracion;

impl Drop for GuardiaRestauracion {
    fn drop(&mut self) {
        RESTAURACION_EN_CURSO.store(false, Ordering::SeqCst);
    }
}

/// Archivo temporal que se elimina siempre al salir de alcance.
struct ArchivoTemporal {
    ruta: PathBuf,
}

impl ArchivoTemporal {
    fn nuevo(prefijo: &str) -> Self {
        let ruta = std::env::temp_dir().join(format!("{prefijo}-{}.dump", Uuid::new_v4()));
        Self { ruta }
    }

    fn con_nombre(nombre: &str) -> Self {
        Self { ruta: std::env::temp_dir().join(nombre) }
    }

    fn ruta(&self) -> &RutaFs {
        &self.ruta
    }
}

impl Drop for ArchivoTemporal {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.ruta) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(
                ?error,
                archivo = %self.ruta.display(),
                "no se pudo eliminar el archivo temporal"
            ),
        }
    }
}

/// Componentes de conexión a PostgreSQL derivados de `DATABASE_URL`.
struct ConexionPg {
    host: String,
    puerto: String,
    usuario: String,
    clave: String,
    base: String,
}

impl ConexionPg {
    fn desde_url(database_url: &str) -> Result<Self, ApiError> {
        let conexion = Url::parse(database_url)
            .map_err(|error| ApiError::interno(format!("DATABASE_URL no es válida: {error}")))?;
        let host = conexion.host_str().unwrap_or("127.0.0.1").to_string();
        let puerto = conexion.port().unwrap_or(5432).to_string();
        let usuario = conexion.username().to_string();
        let clave = conexion.password().unwrap_or_default().to_string();
        let base = conexion.path().trim_start_matches('/').to_string();
        if base.is_empty() {
            return Err(ApiError::interno(
                "La URL de la base de datos no incluye el nombre de la base",
            ));
        }
        Ok(Self { host, puerto, usuario, clave, base })
    }

    /// Base de mantenimiento para `dropdb`/`createdb` sin cerrar sobre la base objetivo.
    fn base_mantenimiento(&self) -> &str {
        if self.base == "postgres" {
            "template1"
        } else {
            "postgres"
        }
    }
}

fn truncar(bytes: &[u8], max: usize) -> String {
    let texto = String::from_utf8_lossy(bytes);
    let limpio = texto.trim();
    if limpio.chars().count() <= max {
        limpio.to_string()
    } else {
        let recorte: String = limpio.chars().take(max).collect();
        format!("{recorte}… (truncado)")
    }
}

/// Ejecuta una herramienta externa con `kill_on_drop` y timeout acotado.
async fn ejecutar_herramienta(
    mut comando: Command,
    duracion: Duration,
    nombre: &str,
) -> Result<std::process::Output, String> {
    comando.kill_on_drop(true);
    match tokio::time::timeout(duracion, comando.output()).await {
        Ok(Ok(salida)) => Ok(salida),
        Ok(Err(error)) => Err(format!("no se pudo ejecutar {nombre}: {error}")),
        Err(_) => Err(format!(
            "{nombre} excedió el tiempo máximo de {} segundos",
            duracion.as_secs()
        )),
    }
}

/// Genera un respaldo custom de la base en `ruta` y devuelve su tamaño.
async fn generar_respaldo(conexion: &ConexionPg, ruta: &RutaFs) -> Result<u64, String> {
    let mut comando = Command::new("pg_dump");
    comando
        .arg("--format=custom")
        .arg("--no-owner")
        .arg("--no-privileges")
        .arg("--host")
        .arg(&conexion.host)
        .arg("--port")
        .arg(&conexion.puerto)
        .arg("--username")
        .arg(&conexion.usuario)
        .arg("--dbname")
        .arg(&conexion.base)
        .arg("--file")
        .arg(ruta)
        .env("PGPASSWORD", &conexion.clave);

    let salida = match ejecutar_herramienta(comando, Duration::from_secs(300), "pg_dump").await {
        Ok(salida) => salida,
        Err(error) => {
            let _ = tokio::fs::remove_file(ruta).await;
            return Err(error);
        }
    };

    if !salida.status.success() {
        let _ = tokio::fs::remove_file(ruta).await;
        tracing::error!(
            error = %truncar(&salida.stderr, MAX_LONGITUD_ERROR),
            "falló la generación del respaldo"
        );
        return Err("No se pudo generar el respaldo de la base de datos".to_string());
    }

    let metadatos = match tokio::fs::metadata(ruta).await {
        Ok(metadatos) => metadatos,
        Err(error) => {
            let _ = tokio::fs::remove_file(ruta).await;
            return Err(format!("No se pudo leer el respaldo generado: {error}"));
        }
    };
    if metadatos.len() == 0 || metadatos.len() > LIMITE_RESPALDO as u64 {
        let _ = tokio::fs::remove_file(ruta).await;
        return Err("El respaldo generado está vacío o excede el tamaño permitido".to_string());
    }
    Ok(metadatos.len())
}

fn comando_herramienta(programa: &str, conexion: &ConexionPg) -> Command {
    let mut comando = Command::new(programa);
    comando
        .arg("--host")
        .arg(&conexion.host)
        .arg("--port")
        .arg(&conexion.puerto)
        .arg("--username")
        .arg(&conexion.usuario)
        .env("PGPASSWORD", &conexion.clave);
    comando
}

async fn borrar_base(conexion: &ConexionPg) -> Result<(), String> {
    let mut comando = comando_herramienta("dropdb", conexion);
    comando
        .arg("--force")
        .arg("--if-exists")
        .arg("--maintenance-db")
        .arg(conexion.base_mantenimiento())
        .arg(&conexion.base);
    let salida = ejecutar_herramienta(comando, Duration::from_secs(60), "dropdb").await?;
    if !salida.status.success() {
        return Err(format!(
            "dropdb terminó con error: {}",
            truncar(&salida.stderr, MAX_LONGITUD_ERROR)
        ));
    }
    Ok(())
}

async fn crear_base(conexion: &ConexionPg) -> Result<(), String> {
    let mut comando = comando_herramienta("createdb", conexion);
    comando
        .arg("--maintenance-db")
        .arg(conexion.base_mantenimiento())
        .arg(&conexion.base);
    let salida = ejecutar_herramienta(comando, Duration::from_secs(60), "createdb").await?;
    if !salida.status.success() {
        return Err(format!(
            "createdb terminó con error: {}",
            truncar(&salida.stderr, MAX_LONGITUD_ERROR)
        ));
    }
    Ok(())
}

async fn restaurar_desde_archivo(conexion: &ConexionPg, ruta: &RutaFs) -> Result<(), String> {
    let mut comando = comando_herramienta("pg_restore", conexion);
    comando
        .arg("--dbname")
        .arg(&conexion.base)
        .arg("--no-owner")
        .arg("--no-privileges")
        .arg("--exit-on-error")
        .arg(ruta);
    let salida = ejecutar_herramienta(comando, Duration::from_secs(600), "pg_restore").await?;
    if !salida.status.success() {
        return Err(format!(
            "pg_restore terminó con error: {}",
            truncar(&salida.stderr, MAX_LONGITUD_ERROR)
        ));
    }
    Ok(())
}

/// Recrea la base y restaura el respaldo de seguridad previo (rollback).
async fn restaurar_respaldo_seguridad(conexion: &ConexionPg, ruta: &RutaFs) -> Result<(), String> {
    borrar_base(conexion)
        .await
        .map_err(|error| format!("no se pudo reiniciar la base: {error}"))?;
    crear_base(conexion)
        .await
        .map_err(|error| format!("no se pudo recrear la base: {error}"))?;
    restaurar_desde_archivo(conexion, ruta)
        .await
        .map_err(|error| format!("no se pudo restaurar el respaldo de seguridad: {error}"))
}

async fn verificar_conexion(db: &sqlx::PgPool) -> Result<(), String> {
    let mut ultimo_error = String::new();
    for intento in 0..10u64 {
        match sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(db).await {
            Ok(_) => return Ok(()),
            Err(error) => {
                ultimo_error = error.to_string();
                if intento < 9 {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
            }
        }
    }
    Err(truncar(ultimo_error.as_bytes(), 250))
}

async fn manejar_fallo_restauracion(
    conexion: &ConexionPg,
    ruta_seguridad: &RutaFs,
    motivo: String,
) -> ApiError {
    tracing::error!(motivo = %motivo, "falló la restauración; iniciando rollback automático");
    match restaurar_respaldo_seguridad(conexion, ruta_seguridad).await {
        Ok(()) => {
            tracing::warn!("rollback automático de la base de datos completado");
            ApiError::interno(format!(
                "No fue posible restaurar la base de datos ({motivo}). Se restauró automáticamente el respaldo de seguridad previo."
            ))
        }
        Err(error_rollback) => {
            tracing::error!(error = %error_rollback, "falló el rollback automático de la base de datos");
            ApiError::interno(format!(
                "No fue posible restaurar la base de datos ({motivo}) y falló el rollback automático ({error_rollback}). Se requiere restauración manual del respaldo."
            ))
        }
    }
}

/// Registra la auditoría de la restauración en la base restaurada sin convertir
/// una restauración exitosa en error si la bitácora no está disponible.
async fn auditar_restauracion(app: &AppState, actor_id: Uuid, tamano: usize) {
    let mut tx = match app.db.begin().await {
        Ok(tx) => tx,
        Err(error) => {
            tracing::warn!(?error, "no se pudo iniciar la auditoría de la restauración");
            return;
        }
    };

    let actor = match sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM usuarios WHERE id = $1)",
    )
    .bind(actor_id)
    .fetch_one(&mut *tx)
    .await
    {
        Ok(true) => Some(actor_id),
        Ok(false) => None,
        Err(error) => {
            tracing::warn!(
                ?error,
                "no se pudo comprobar el actor en la base restaurada; se registrará sin actor"
            );
            None
        }
    };

    if let Err(error) = audit::registrar(
        &mut tx,
        actor,
        "admin.restaurar",
        "base_datos",
        Uuid::nil(),
        "EXITO",
        json!({ "tamano": tamano, "resultado": "EXITO" }),
    )
    .await
    {
        tracing::warn!(?error, "no se pudo registrar la auditoría de la restauración");
        let _ = tx.rollback().await;
        return;
    }

    if let Err(error) = tx.commit().await {
        tracing::warn!(?error, "no se pudo confirmar la auditoría de la restauración");
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NuevoUsuario {
    pub nombre: String,
    pub correo: String,
    pub password: String,
    pub roles: Vec<String>,
}

pub async fn listar_usuarios(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:usuarios")?;

    let filas = sqlx::query_as::<_, (Uuid, String, Option<String>, bool, bool, Vec<String>)>(
        "SELECT u.id, u.nombre, u.correo, u.activo, u.debe_cambiar_password,
                COALESCE(array_agg(r.clave ORDER BY r.clave)
                         FILTER (WHERE r.clave IS NOT NULL), ARRAY[]::text[]) AS roles
         FROM usuarios u
         LEFT JOIN usuario_roles ur ON ur.usuario_id = u.id AND ur.revocado_en IS NULL
         LEFT JOIN roles r ON r.id = ur.rol_id
         GROUP BY u.id
         ORDER BY u.nombre",
    )
    .fetch_all(&app.db)
    .await?;

    let usuarios: Vec<Value> = filas
        .into_iter()
        .map(|(id, nombre, correo, activo, debe_cambiar, roles)| {
            json!({
                "id": id,
                "nombre": nombre,
                "correo": correo,
                "activo": activo,
                "debe_cambiar_password": debe_cambiar,
                "roles": roles,
            })
        })
        .collect();

    Ok(Json(json!({ "usuarios": usuarios })))
}

pub async fn crear_usuario(
    State(app): State<AppState>,
    user: AuthUser,
    ApiJson(input): ApiJson<NuevoUsuario>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:usuarios")?;

    let nombre = input.nombre.trim();
    let correo = input.correo.trim().to_lowercase();

    if nombre.is_empty() {
        return Err(ApiError::inprocesable("El nombre es obligatorio"));
    }
    if !correo.contains('@') || correo.len() < 5 {
        return Err(ApiError::inprocesable("El correo no es válido"));
    }
    if input.password.chars().count() < 12 {
        return Err(ApiError::inprocesable(
            "La contraseña debe tener al menos 12 caracteres",
        ));
    }
    if input.roles.is_empty() {
        return Err(ApiError::inprocesable("Debe asignar al menos un rol"));
    }

    let existe: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM usuarios WHERE lower(correo) = $1)")
            .bind(&correo)
            .fetch_one(&app.db)
            .await?;
    if existe {
        return Err(ApiError::conflicto("Ya existe un usuario con ese correo"));
    }

    let hash = crate::auth::hash_password(&input.password).map_err(|error| {
        tracing::error!(?error, "no fue posible calcular el hash de la contraseña");
        ApiError::interno("No fue posible crear la contraseña")
    })?;

    let mut tx = app.db.begin().await?;

    let usuario_id: Uuid = sqlx::query_scalar(
        "INSERT INTO usuarios(nombre, correo, password_hash, debe_cambiar_password)
         VALUES ($1,$2,$3,true) RETURNING id",
    )
    .bind(nombre)
    .bind(&correo)
    .bind(hash)
    .fetch_one(&mut *tx)
    .await?;

    for clave in &input.roles {
        let asignados = sqlx::query(
            "INSERT INTO usuario_roles(usuario_id, rol_id)
             SELECT $1, id FROM roles WHERE clave = $2",
        )
        .bind(usuario_id)
        .bind(clave)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if asignados == 0 {
            tx.rollback().await?;
            return Err(ApiError::inprocesable(format!("El rol {clave} no existe")));
        }
    }

    audit::registrar(
        &mut tx,
        Some(user.id),
        "admin.usuarios.crear",
        "usuarios",
        usuario_id,
        "EXITO",
        json!({ "correo": correo, "roles": input.roles }),
    )
    .await?;

    tx.commit().await?;
    Ok(Json(json!({ "usuario_id": usuario_id, "debe_cambiar_password": true })))
}

pub async fn activar(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:usuarios")?;
    cambiar_estado(&app, &user, id, true).await
}

pub async fn desactivar(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:usuarios")?;
    if id == user.id {
        return Err(ApiError::conflicto("No puede desactivar su propia cuenta"));
    }
    cambiar_estado(&app, &user, id, false).await
}

async fn cambiar_estado(
    app: &AppState,
    user: &AuthUser,
    id: Uuid,
    activo: bool,
) -> Result<Json<Value>, ApiError> {
    let mut tx = app.db.begin().await?;

    let actualizado: Option<Uuid> = sqlx::query_scalar(
        "UPDATE usuarios SET activo = $2, actualizado_en = now() WHERE id = $1 RETURNING id",
    )
    .bind(id)
    .bind(activo)
    .fetch_optional(&mut *tx)
    .await?;

    if actualizado.is_none() {
        return Err(ApiError::no_encontrado("Usuario no encontrado"));
    }

    if !activo {
        // Un usuario desactivado no puede conservar sesiones abiertas.
        sqlx::query(
            "UPDATE sesiones SET revocada_en = now() WHERE usuario_id = $1 AND revocada_en IS NULL",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }

    audit::registrar(
        &mut tx,
        Some(user.id),
        if activo { "admin.usuarios.activar" } else { "admin.usuarios.desactivar" },
        "usuarios",
        id,
        "EXITO",
        json!({ "activo": activo }),
    )
    .await?;

    tx.commit().await?;
    Ok(Json(json!({ "usuario_id": id, "activo": activo })))
}

pub async fn listar_roles(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:roles")?;

    let filas = sqlx::query_as::<_, (String, String, Vec<String>)>(
        "SELECT r.clave, r.nombre,
                COALESCE(array_agg(p.clave ORDER BY p.clave)
                         FILTER (WHERE p.clave IS NOT NULL), ARRAY[]::text[]) AS permisos
         FROM roles r
         LEFT JOIN rol_permisos rp ON rp.rol_id = r.id
         LEFT JOIN permisos p ON p.id = rp.permiso_id
         GROUP BY r.id
         ORDER BY r.clave",
    )
    .fetch_all(&app.db)
    .await?;

    let roles: Vec<Value> = filas
        .into_iter()
        .map(|(clave, nombre, permisos)| json!({ "clave": clave, "nombre": nombre, "permisos": permisos }))
        .collect();

    Ok(Json(json!({ "roles": roles })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditarUsuario {
    pub nombre: Option<String>,
    pub correo: Option<String>,
    pub password: Option<String>,
    pub roles: Option<Vec<String>>,
}

pub async fn editar_usuario(
    State(app): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<EditarUsuario>,
) -> Result<Json<Value>, ApiError> {
    user.exigir("admin:usuarios")?;

    let nombre = match input.nombre.as_deref() {
        Some(valor) => {
            let limpio = valor.trim();
            if limpio.is_empty() {
                return Err(ApiError::inprocesable("El nombre no puede estar vacío"));
            }
            Some(limpio.to_string())
        }
        None => None,
    };

    let correo = match input.correo.as_deref() {
        Some(valor) => {
            let limpio = valor.trim().to_lowercase();
            if !limpio.contains('@') || limpio.len() < 5 {
                return Err(ApiError::inprocesable("El correo no es válido"));
            }
            Some(limpio)
        }
        None => None,
    };

    let password = match input.password.as_deref() {
        Some(valor) => {
            if valor.chars().count() < 12 {
                return Err(ApiError::inprocesable(
                    "La contraseña debe tener al menos 12 caracteres",
                ));
            }
            Some(valor.to_string())
        }
        None => None,
    };

    let roles = match input.roles {
        Some(lista) => {
            let mut limpios = Vec::new();
            for clave in lista {
                let limpia = clave.trim().to_string();
                if !limpia.is_empty() && !limpios.contains(&limpia) {
                    limpios.push(limpia);
                }
            }
            if limpios.is_empty() {
                return Err(ApiError::inprocesable("Debe asignar al menos un rol"));
            }
            Some(limpios)
        }
        None => None,
    };

    if nombre.is_none() && correo.is_none() && password.is_none() && roles.is_none() {
        return Err(ApiError::inprocesable("No hay cambios que aplicar"));
    }

    let hash = match password.as_deref() {
        Some(valor) => Some(crate::auth::hash_password(valor).map_err(|error| {
            tracing::error!(?error, "no fue posible calcular el hash de la contraseña");
            ApiError::interno("No fue posible actualizar la contraseña")
        })?),
        None => None,
    };

    let mut tx = app.db.begin().await?;

    if let Some(nuevo_correo) = &correo {
        let ocupado: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM usuarios WHERE lower(correo) = $1 AND id <> $2)",
        )
        .bind(nuevo_correo)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if ocupado {
            return Err(ApiError::conflicto("Ya existe un usuario con ese correo"));
        }
    }

    let actualizacion: Result<Option<Uuid>, sqlx::Error> = sqlx::query_scalar(
        "UPDATE usuarios
         SET nombre = COALESCE($2, nombre),
             correo = COALESCE($3, correo),
             password_hash = COALESCE($4::text, password_hash),
             debe_cambiar_password = CASE WHEN $4::text IS NULL THEN debe_cambiar_password ELSE true END,
             actualizado_en = now()
         WHERE id = $1
         RETURNING id",
    )
    .bind(id)
    .bind(nombre.as_deref())
    .bind(correo.as_deref())
    .bind(hash.as_deref())
    .fetch_optional(&mut *tx)
    .await;

    let actualizado = match actualizacion {
        Ok(valor) => valor,
        Err(error)
            if error
                .as_database_error()
                .map(|base| base.is_unique_violation())
                .unwrap_or(false) =>
        {
            return Err(ApiError::conflicto("Ya existe un usuario con ese correo"));
        }
        Err(error) => return Err(error.into()),
    };

    if actualizado.is_none() {
        return Err(ApiError::no_encontrado("Usuario no encontrado"));
    }

    if let Some(nuevas_claves) = &roles {
        if id == user.id
            && user.roles.iter().any(|rol| rol == "ADMINISTRADOR")
            && !nuevas_claves.iter().any(|rol| rol == "ADMINISTRADOR")
        {
            return Err(ApiError::inprocesable(
                "No puede quitarse el rol ADMINISTRADOR a sí mismo",
            ));
        }
        for clave in nuevas_claves {
            let existe: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM roles WHERE clave = $1)")
                    .bind(clave)
                    .fetch_one(&mut *tx)
                    .await?;
            if !existe {
                return Err(ApiError::inprocesable(format!(
                    "El rol {clave} no existe"
                )));
            }
        }
        sqlx::query(
            "UPDATE usuario_roles SET revocado_en = now()
             WHERE usuario_id = $1 AND revocado_en IS NULL",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        for clave in nuevas_claves {
            sqlx::query(
                "INSERT INTO usuario_roles(usuario_id, rol_id)
                 SELECT $1, id FROM roles WHERE clave = $2",
            )
            .bind(id)
            .bind(clave)
            .execute(&mut *tx)
            .await?;
        }
    }

    if hash.is_some() {
        // Cambiar la contraseña cierra todas las sesiones del usuario.
        sqlx::query(
            "UPDATE sesiones SET revocada_en = now() WHERE usuario_id = $1 AND revocada_en IS NULL",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }

    audit::registrar(
        &mut tx,
        Some(user.id),
        "admin.usuarios.editar",
        "usuarios",
        id,
        "EXITO",
        json!({
            "nombre": nombre,
            "correo": correo,
            "password_actualizada": hash.is_some(),
            "roles": roles,
        }),
    )
    .await?;

    tx.commit().await?;

    Ok(Json(json!({ "usuario_id": id })))
}

pub async fn respaldar_base(
    State(app): State<AppState>,
    user: AuthUser,
) -> Result<Response, ApiError> {
    user.exigir("admin:backup")?;

    let conexion = ConexionPg::desde_url(&app.config.database_url)?;

    let nombre = format!("respaldo-{}.dump", Utc::now().format("%Y%m%d-%H%M%S"));
    let archivo = ArchivoTemporal::con_nombre(&nombre);

    generar_respaldo(&conexion, archivo.ruta())
        .await
        .map_err(ApiError::interno)?;

    let bytes = tokio::fs::read(archivo.ruta()).await.map_err(|error| {
        ApiError::interno(format!("No se pudo leer el respaldo generado: {error}"))
    })?;
    drop(archivo);

    let mut tx = app.db.begin().await?;
    audit::registrar(
        &mut tx,
        Some(user.id),
        "admin.backup",
        "base_datos",
        Uuid::nil(),
        "EXITO",
        json!({ "archivo": nombre, "tamano": bytes.len() }),
    )
    .await?;
    tx.commit().await?;

    let disposicion = format!("attachment; filename=\"{nombre}\"");
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        )
        .header(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposicion)
                .map_err(|error| ApiError::interno(error.to_string()))?,
        )
        .body(Body::from(bytes))
        .map_err(|error| ApiError::interno(error.to_string()))
}

pub async fn restaurar_base(
    State(app): State<AppState>,
    user: AuthUser,
    cuerpo: Body,
) -> Result<Json<Value>, ApiError> {
    if !user.es_administrador() {
        return Err(ApiError::prohibido(
            "Solo un administrador puede restaurar la base de datos",
        ));
    }
    user.exigir("admin:backup")?;

    if RESTAURACION_EN_CURSO
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(ApiError::conflicto("Ya hay una restauración en curso"));
    }
    let _guardia = GuardiaRestauracion;

    let bytes = match to_bytes(cuerpo, LIMITE_RESPALDO).await {
        Ok(bytes) => bytes,
        Err(error) => {
            let mensaje = error.to_string();
            if mensaje.contains("length limit exceeded") {
                return Err(ApiError::nuevo(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "ARCHIVO_DEMASIADO_GRANDE",
                    "El archivo de respaldo excede el tamaño máximo permitido de 512 MiB",
                ));
            }
            return Err(ApiError::solicitud_invalida(format!(
                "No se pudo leer el archivo de respaldo: {}",
                truncar(mensaje.as_bytes(), MAX_LONGITUD_ERROR)
            )));
        }
    };

    if bytes.is_empty() {
        return Err(ApiError::inprocesable("El archivo de respaldo está vacío"));
    }
    if !bytes.starts_with(b"PGDMP") {
        return Err(ApiError::inprocesable(
            "El archivo no es un respaldo válido de PostgreSQL",
        ));
    }

    let tamano = bytes.len();
    let archivo = ArchivoTemporal::nuevo("restaurar");
    tokio::fs::write(archivo.ruta(), &bytes).await.map_err(|error| {
        ApiError::interno(format!(
            "No se pudo guardar el archivo de respaldo temporal: {error}"
        ))
    })?;
    drop(bytes);

    // Valida el formato del respaldo antes de tocar la base de datos.
    let mut validacion = Command::new("pg_restore");
    validacion.arg("--list").arg(archivo.ruta());
    match ejecutar_herramienta(validacion, Duration::from_secs(60), "pg_restore").await {
        Ok(salida) if salida.status.success() => {}
        Ok(salida) => {
            tracing::warn!(
                error = %truncar(&salida.stderr, MAX_LONGITUD_ERROR),
                "el archivo recibido no pasó la validación de pg_restore"
            );
            return Err(ApiError::inprocesable(
                "El archivo no es un respaldo válido de PostgreSQL",
            ));
        }
        Err(error) => {
            tracing::warn!(error = %error, "no se pudo validar el archivo con pg_restore");
            return Err(ApiError::inprocesable(
                "El archivo no es un respaldo válido de PostgreSQL",
            ));
        }
    }

    let conexion = ConexionPg::desde_url(&app.config.database_url)?;

    // Respaldo de seguridad previo: si falla, no se toca la base.
    let respaldo_seguridad = ArchivoTemporal::nuevo("respaldo-seguridad");
    if let Err(error) = generar_respaldo(&conexion, respaldo_seguridad.ruta()).await {
        tracing::error!(
            error = %error,
            "no se pudo generar el respaldo de seguridad previo a la restauración"
        );
        return Err(ApiError::interno(format!(
            "No se pudo generar el respaldo de seguridad previo; la base de datos no fue modificada: {error}"
        )));
    }

    if let Err(error) = borrar_base(&conexion).await {
        tracing::error!(error = %error, "no se pudo eliminar la base de datos antes de restaurar");
        return Err(ApiError::interno(format!(
            "No se pudo preparar la base de datos para la restauración; no se realizaron cambios: {error}"
        )));
    }

    if let Err(error) = crear_base(&conexion).await {
        tracing::error!(error = %error, "no se pudo crear la base de datos para la restauración");
        return Err(manejar_fallo_restauracion(
            &conexion,
            respaldo_seguridad.ruta(),
            format!("no se pudo crear la base de datos: {error}"),
        )
        .await);
    }

    if let Err(error) = restaurar_desde_archivo(&conexion, archivo.ruta()).await {
        tracing::error!(error = %error, "falló pg_restore al restaurar la base de datos");
        return Err(manejar_fallo_restauracion(
            &conexion,
            respaldo_seguridad.ruta(),
            format!("pg_restore falló: {error}"),
        )
        .await);
    }

    if let Err(error) = verificar_conexion(&app.db).await {
        tracing::error!(error = %error, "la base se restauró pero el pool no se recuperó");
        return Err(manejar_fallo_restauracion(
            &conexion,
            respaldo_seguridad.ruta(),
            format!("no fue posible reconectar a la base restaurada: {error}"),
        )
        .await);
    }

    if let Err(error) = sqlx::migrate!("./migrations").run(&app.db).await {
        let detalle = truncar(error.to_string().as_bytes(), 300);
        tracing::error!(
            error = %detalle,
            "falló la aplicación de migraciones pendientes tras la restauración"
        );
        return Err(manejar_fallo_restauracion(
            &conexion,
            respaldo_seguridad.ruta(),
            format!("no fue posible aplicar las migraciones pendientes: {detalle}"),
        )
        .await);
    }

    // La bitácora es mejor esfuerzo: una restauración exitosa no se convierte en error por ella.
    auditar_restauracion(&app, user.id, tamano).await;

    Ok(Json(json!({
        "ok": true,
        "mensaje": "Base de datos restaurada correctamente. Si la sesión se cierra, inicie sesión nuevamente."
    })))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn interpreta_conexion_y_elige_base_de_mantenimiento() {
        let conexion = ConexionPg::desde_url("postgres://almacen:clave@db.interno:5433/expedientes")
            .expect("URL válida");
        assert_eq!(conexion.host, "db.interno");
        assert_eq!(conexion.puerto, "5433");
        assert_eq!(conexion.usuario, "almacen");
        assert_eq!(conexion.clave, "clave");
        assert_eq!(conexion.base, "expedientes");
        assert_eq!(conexion.base_mantenimiento(), "postgres");

        let conexion_postgres =
            ConexionPg::desde_url("postgres://postgres@localhost/postgres").expect("URL válida");
        assert_eq!(conexion_postgres.puerto, "5432");
        assert_eq!(conexion_postgres.base_mantenimiento(), "template1");
    }

    #[test]
    fn rechaza_url_sin_base() {
        let error = ConexionPg::desde_url("postgres://postgres@localhost:5432/")
            .err()
            .expect("debe rechazar URL sin base");
        assert!(error.mensaje.contains("nombre de la base"), "{}", error.mensaje);
    }

    #[test]
    fn trunca_stderr_largo() {
        let largo = "x".repeat(MAX_LONGITUD_ERROR + 10);
        let recortado = truncar(largo.as_bytes(), MAX_LONGITUD_ERROR);
        assert!(recortado.ends_with("(truncado)"));
        let cuerpo = recortado.trim_end_matches("… (truncado)");
        assert_eq!(cuerpo.chars().count(), MAX_LONGITUD_ERROR);
        assert_eq!(truncar(b"  error breve  ", 50), "error breve");
    }
}
