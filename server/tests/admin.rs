//! Edición de usuarios desde la administración.

mod common;

use axum::http::StatusCode;
use serde_json::json;
use uuid::Uuid;

use common::*;

/// Serializa las pruebas de restauración: el servidor impide restauraciones
/// simultáneas con un candado estático compartido por todo el proceso.
static TURNO_RESTAURACION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn administrador(t: &TestApp, correo: &str) -> String {
    crear_usuario(&t.db, correo, "ADMINISTRADOR").await;
    iniciar_sesion(&t.app, correo).await.0
}

#[tokio::test]
async fn admin_edita_nombre_correo_y_contrasena() {
    let t = setup().await;
    let tok_admin = administrador(&t, "admin@test.mx").await;
    let usuario = crear_usuario(&t.db, "usuario@test.mx", "USUARIO").await;
    let (tok_usuario_previo, _) = iniciar_sesion(&t.app, "usuario@test.mx").await;

    let (estado, cuerpo) = pedir(
        &t.app,
        "POST",
        &format!("/api/v1/admin/usuarios/{usuario}"),
        Some(&tok_admin),
        Some(json!({ "nombre": "Ana Pérez", "correo": "ana@test.mx" })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{cuerpo}");

    let (estado, _) = pedir(
        &t.app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(json!({ "correo": "ana@test.mx", "password": PASSWORD })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "el correo cambió y la contraseña sigue igual");

    let nueva = "Nueva#Clave-2026";
    let (estado, cuerpo) = pedir(
        &t.app,
        "POST",
        &format!("/api/v1/admin/usuarios/{usuario}"),
        Some(&tok_admin),
        Some(json!({ "password": nueva })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{cuerpo}");

    let (estado, _) = pedir(&t.app, "GET", "/api/v1/auth/me", Some(&tok_usuario_previo), None).await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED, "la sesión previa se revoca");

    let (estado, _) = pedir(
        &t.app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(json!({ "correo": "ana@test.mx", "password": PASSWORD })),
    )
    .await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED, "la contraseña anterior deja de servir");

    let (estado, _) = pedir(
        &t.app,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(json!({ "correo": "ana@test.mx", "password": nueva })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK);

    t.cerrar().await;
}

#[tokio::test]
async fn edicion_valida_correo_unico_permisos_y_longitud() {
    let t = setup().await;
    let tok_admin = administrador(&t, "admin@test.mx").await;
    let usuario = crear_usuario(&t.db, "usuario@test.mx", "USUARIO").await;
    crear_usuario(&t.db, "ocupado@test.mx", "USUARIO").await;

    let (estado, _) = pedir(
        &t.app,
        "POST",
        &format!("/api/v1/admin/usuarios/{usuario}"),
        Some(&tok_admin),
        Some(json!({ "correo": "ocupado@test.mx" })),
    )
    .await;
    assert_eq!(estado, StatusCode::CONFLICT);

    let (estado, _) = pedir(
        &t.app,
        "POST",
        &format!("/api/v1/admin/usuarios/{usuario}"),
        Some(&tok_admin),
        Some(json!({ "password": "corta" })),
    )
    .await;
    assert_eq!(estado, StatusCode::UNPROCESSABLE_ENTITY);

    let (estado, _) = pedir(
        &t.app,
        "POST",
        &format!("/api/v1/admin/usuarios/{usuario}"),
        Some(&tok_admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(estado, StatusCode::UNPROCESSABLE_ENTITY);

    let (tok_usuario, _) = iniciar_sesion(&t.app, "usuario@test.mx").await;
    let (estado, _) = pedir(
        &t.app,
        "POST",
        &format!("/api/v1/admin/usuarios/{usuario}"),
        Some(&tok_usuario),
        Some(json!({ "nombre": "Intento" })),
    )
    .await;
    assert_eq!(estado, StatusCode::FORBIDDEN);

    let (estado, _) = pedir(
        &t.app,
        "POST",
        &format!("/api/v1/admin/usuarios/{}", Uuid::new_v4()),
        Some(&tok_admin),
        Some(json!({ "nombre": "Nadie" })),
    )
    .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);

    t.cerrar().await;
}

#[tokio::test]
async fn solo_administrador_genera_respaldo() {
    use axum::{
        body::Body,
        http::{header, Request},
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let t = setup().await;
    let tok_admin = administrador(&t, "admin@test.mx").await;
    crear_usuario(&t.db, "usuario@test.mx", "USUARIO").await;
    let (tok_usuario, _) = iniciar_sesion(&t.app, "usuario@test.mx").await;

    let (estado, _) = pedir(
        &t.app,
        "POST",
        "/api/v1/admin/backup",
        Some(&tok_usuario),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::FORBIDDEN);

    let respuesta = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/backup")
                .header(header::AUTHORIZATION, format!("Bearer {tok_admin}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::OK);
    let disposicion = respuesta
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .and_then(|valor| valor.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(disposicion.contains(".dump"), "{disposicion}");
    let bytes = respuesta
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    assert!(bytes.starts_with(b"PGDMP"), "no es un respaldo de pg_dump");

    t.cerrar().await;
}

async fn pedir_binario(
    app: &axum::Router,
    ruta: &str,
    token: Option<&str>,
    cuerpo: Vec<u8>,
) -> (StatusCode, serde_json::Value) {
    use axum::{
        body::Body,
        http::{header, Request},
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let mut builder = Request::builder()
        .method("POST")
        .uri(ruta)
        .header(header::CONTENT_TYPE, "application/octet-stream");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let respuesta = app
        .clone()
        .oneshot(builder.body(Body::from(cuerpo)).unwrap())
        .await
        .expect("respuesta");
    let estado = respuesta.status();
    let bytes = respuesta.into_body().collect().await.unwrap().to_bytes();
    let valor = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            json!({ "crudo": String::from_utf8_lossy(&bytes).to_string() })
        })
    };
    (estado, valor)
}

#[tokio::test]
async fn restauracion_requiere_sesion_y_administrador() {
    let _turno = TURNO_RESTAURACION.lock().await;
    let t = setup().await;
    let tok_admin = administrador(&t, "admin@test.mx").await;

    // Sin sesión: 401 antes de leer el cuerpo.
    let (estado, _) = pedir_binario(&t.app, "/api/v1/admin/restaurar", None, Vec::new()).await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);

    // Un rol no administrador con el permiso admin:backup sigue sin poder restaurar.
    sqlx::query(
        "INSERT INTO rol_permisos (rol_id, permiso_id)
         SELECT r.id, p.id FROM roles r, permisos p
         WHERE r.clave = 'ALMACEN' AND p.clave = 'admin:backup'
         ON CONFLICT DO NOTHING",
    )
    .execute(&t.db)
    .await
    .expect("otorgar admin:backup a ALMACEN");
    crear_usuario(&t.db, "almacen-backup@test.mx", "ALMACEN").await;
    let (tok_almacen, _) = iniciar_sesion(&t.app, "almacen-backup@test.mx").await;

    let (estado, cuerpo) = pedir_binario(
        &t.app,
        "/api/v1/admin/restaurar",
        Some(&tok_almacen),
        b"PGDMP".to_vec(),
    )
    .await;
    assert_eq!(estado, StatusCode::FORBIDDEN, "{cuerpo}");
    assert_eq!(cuerpo["error"]["code"], "SIN_PERMISO");

    // El administrador autenticado sí pasa la autorización (el cuerpo vacío da 422).
    let (estado, _) = pedir_binario(
        &t.app,
        "/api/v1/admin/restaurar",
        Some(&tok_admin),
        Vec::new(),
    )
    .await;
    assert_eq!(estado, StatusCode::UNPROCESSABLE_ENTITY);

    t.cerrar().await;
}

#[tokio::test]
async fn restauracion_rechaza_archivo_vacio_o_invalido() {
    let _turno = TURNO_RESTAURACION.lock().await;
    let t = setup().await;
    let tok_admin = administrador(&t, "admin@test.mx").await;

    let (estado, cuerpo) = pedir_binario(
        &t.app,
        "/api/v1/admin/restaurar",
        Some(&tok_admin),
        Vec::new(),
    )
    .await;
    assert_eq!(estado, StatusCode::UNPROCESSABLE_ENTITY, "{cuerpo}");
    assert_eq!(cuerpo["error"]["code"], "DATOS_INVALIDOS");
    assert!(
        cuerpo["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("vacío"),
        "{cuerpo}"
    );

    let (estado, cuerpo) = pedir_binario(
        &t.app,
        "/api/v1/admin/restaurar",
        Some(&tok_admin),
        b"esto no es un respaldo de PostgreSQL".to_vec(),
    )
    .await;
    assert_eq!(estado, StatusCode::UNPROCESSABLE_ENTITY, "{cuerpo}");
    assert!(
        cuerpo["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("no es un respaldo válido"),
        "{cuerpo}"
    );

    // Encabezado PGDMP pero contenido corrupto: lo rechaza la validación con pg_restore.
    let (estado, cuerpo) = pedir_binario(
        &t.app,
        "/api/v1/admin/restaurar",
        Some(&tok_admin),
        b"PGDMP-contenido-invalido".to_vec(),
    )
    .await;
    assert_eq!(estado, StatusCode::UNPROCESSABLE_ENTITY, "{cuerpo}");
    assert!(
        cuerpo["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("no es un respaldo válido"),
        "{cuerpo}"
    );

    t.cerrar().await;
}

#[tokio::test]
async fn restauracion_admite_cuerpo_mayor_al_limite_global() {
    let _turno = TURNO_RESTAURACION.lock().await;
    let t = setup().await;
    let tok_admin = administrador(&t, "admin@test.mx").await;

    // 13 MiB: supera el límite global de 12 MiB del resto de la API.
    let mut cuerpo = Vec::with_capacity(13 * 1024 * 1024);
    cuerpo.extend_from_slice(b"PGDMP");
    cuerpo.resize(13 * 1024 * 1024, b'x');

    let (estado, respuesta) = pedir_binario(
        &t.app,
        "/api/v1/admin/restaurar",
        Some(&tok_admin),
        cuerpo,
    )
    .await;
    assert_ne!(
        estado,
        StatusCode::PAYLOAD_TOO_LARGE,
        "el límite global de 12 MiB no debe aplicarse a la restauración: {respuesta}"
    );
    assert_eq!(estado, StatusCode::UNPROCESSABLE_ENTITY, "{respuesta}");

    t.cerrar().await;
}

#[tokio::test]
async fn restauracion_ida_y_vuelta_conserva_respaldo() {
    use axum::{
        body::Body,
        http::{header, Request},
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let _turno = TURNO_RESTAURACION.lock().await;
    let t = setup().await;
    let tok_admin = administrador(&t, "admin@test.mx").await;
    let expediente = crear_expediente(&t.db, "EXP-RESPALDO-001").await;

    let respuesta = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/admin/backup")
                .header(header::AUTHORIZATION, format!("Bearer {tok_admin}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::OK);
    let respaldo = respuesta
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    assert!(respaldo.starts_with(b"PGDMP"));

    // Modificamos la base después del respaldo.
    sqlx::query("UPDATE expedientes SET numero = 'EXP-MODIFICADO' WHERE id = $1")
        .bind(expediente)
        .execute(&t.db)
        .await
        .expect("modificar expediente");

    let (estado, cuerpo) = pedir_binario(
        &t.app,
        "/api/v1/admin/restaurar",
        Some(&tok_admin),
        respaldo,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{cuerpo}");
    assert_eq!(cuerpo["ok"], true);
    assert_eq!(
        cuerpo["mensaje"],
        "Base de datos restaurada correctamente. Si la sesión se cierra, inicie sesión nuevamente."
    );

    let numero: Option<String> =
        sqlx::query_scalar("SELECT numero FROM expedientes WHERE id = $1")
            .bind(expediente)
            .fetch_optional(&t.db)
            .await
            .expect("consultar expediente restaurado");
    assert_eq!(numero.as_deref(), Some("EXP-RESPALDO-001"));

    let auditorias: i64 =
        sqlx::query_scalar("SELECT count(*) FROM auditoria WHERE accion = 'admin.restaurar'")
            .fetch_one(&t.db)
            .await
            .expect("contar auditorías de restauración");
    assert_eq!(auditorias, 1);

    t.cerrar().await;
}
