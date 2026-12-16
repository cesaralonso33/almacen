mod common;

use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{header, Request, StatusCode},
    routing::{delete, get, patch, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use common::{crear_usuario, iniciar_sesion, pedir, setup};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

#[derive(Default)]
struct MockTodo {
    tareas: HashMap<String, Value>,
    adjuntos: HashMap<String, Value>,
    siguiente_tarea: usize,
    siguiente_adjunto: usize,
}

type EstadoMock = Arc<Mutex<MockTodo>>;

async fn mock_devicecode() -> Json<Value> {
    Json(json!({
        "device_code": "dispositivo-prueba",
        "user_code": "ABCD-EFGH",
        "verification_uri": "https://microsoft.com/devicelogin",
        "message": "Ingrese el código para conectar Microsoft To Do",
        "expires_in": 900,
        "interval": 5
    }))
}

async fn mock_token(body: Bytes) -> Json<Value> {
    let pares: HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    let grant = pares.get("grant_type").map(String::as_str).unwrap_or("");
    if grant == "refresh_token" {
        Json(json!({
            "access_token": "token-acceso-renovado",
            "token_type": "Bearer",
            "expires_in": 3600
        }))
    } else {
        Json(json!({
            "access_token": "token-acceso",
            "refresh_token": "token-refresco",
            "token_type": "Bearer",
            "expires_in": 3600
        }))
    }
}

async fn mock_me() -> Json<Value> {
    Json(json!({
        "displayName": "Administrador Prueba",
        "userPrincipalName": "admin@ejemplo.mx"
    }))
}

async fn mock_listas() -> Json<Value> {
    Json(json!({
        "value": [{
            "id": "lista-prueba",
            "displayName": "Documentos institucionales",
            "wellknownListName": "defaultList"
        }]
    }))
}

async fn mock_crear_tarea(
    State(estado): State<EstadoMock>,
    Path(_list_id): Path<String>,
    Json(cuerpo): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut datos = estado.lock().unwrap();
    datos.siguiente_tarea += 1;
    let id = format!("tarea-{}", datos.siguiente_tarea);
    datos.tareas.insert(id.clone(), cuerpo);
    (StatusCode::CREATED, Json(json!({ "id": id })))
}

async fn mock_actualizar_tarea(
    State(estado): State<EstadoMock>,
    Path((_list_id, task_id)): Path<(String, String)>,
    Json(cuerpo): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut datos = estado.lock().unwrap();
    let Some(tarea) = datos.tareas.get_mut(&task_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": { "message": "Tarea no encontrada" } })),
        );
    };
    tarea["title"] = cuerpo["title"].clone();
    tarea["body"] = cuerpo["body"].clone();
    (StatusCode::OK, Json(json!({ "id": task_id })))
}

async fn mock_eliminar_tarea(
    State(estado): State<EstadoMock>,
    Path((_list_id, task_id)): Path<(String, String)>,
) -> StatusCode {
    estado.lock().unwrap().tareas.remove(&task_id);
    StatusCode::NO_CONTENT
}

async fn mock_adjuntar(
    State(estado): State<EstadoMock>,
    Path((_list_id, task_id)): Path<(String, String)>,
    Json(cuerpo): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut datos = estado.lock().unwrap();
    datos.siguiente_adjunto += 1;
    let id = format!("adjunto-{}", datos.siguiente_adjunto);
    datos.adjuntos.insert(
        id.clone(),
        json!({
            "task_id": task_id,
            "name": cuerpo["name"],
            "contentType": cuerpo["contentType"],
            "contentBytes": cuerpo["contentBytes"]
        }),
    );
    (StatusCode::CREATED, Json(json!({ "id": id })))
}

async fn mock_eliminar_adjunto(
    State(estado): State<EstadoMock>,
    Path((_list_id, _task_id, adjunto_id)): Path<(String, String, String)>,
) -> StatusCode {
    estado.lock().unwrap().adjuntos.remove(&adjunto_id);
    StatusCode::NO_CONTENT
}

async fn iniciar_mock_todo() -> (String, EstadoMock) {
    let estado: EstadoMock = Arc::new(Mutex::new(MockTodo::default()));
    let app = Router::new()
        .route("/common/oauth2/v2.0/devicecode", post(mock_devicecode))
        .route("/common/oauth2/v2.0/token", post(mock_token))
        .route("/me", get(mock_me))
        .route("/me/todo/lists", get(mock_listas))
        .route("/me/todo/lists/{list_id}/tasks", post(mock_crear_tarea))
        .route(
            "/me/todo/lists/{list_id}/tasks/{task_id}",
            patch(mock_actualizar_tarea).delete(mock_eliminar_tarea),
        )
        .route(
            "/me/todo/lists/{list_id}/tasks/{task_id}/attachments",
            post(mock_adjuntar),
        )
        .route(
            "/me/todo/lists/{list_id}/tasks/{task_id}/attachments/{adjunto_id}",
            delete(mock_eliminar_adjunto),
        )
        .with_state(estado.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let direccion = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{direccion}"), estado)
}

async fn descargar(t: &common::TestApp, token: &str, ruta: &str) -> (StatusCode, Value, Vec<u8>) {
    let respuesta = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(ruta)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let estado = respuesta.status();
    let encabezados = respuesta.headers().clone();
    let bytes = respuesta.into_body().collect().await.unwrap().to_bytes();
    let mut cabeceras = serde_json::Map::new();
    for (nombre, valor) in &encabezados {
        if let Ok(texto) = valor.to_str() {
            cabeceras.insert(nombre.to_string(), json!(texto));
        }
    }
    (estado, Value::Object(cabeceras), bytes.to_vec())
}

#[tokio::test]
async fn documentos_crud_archivo_listado_y_permisos() {
    let t = setup().await;
    crear_usuario(&t.db, "almacen@test.mx", "ALMACEN").await;
    crear_usuario(&t.db, "consulta@test.mx", "CONSULTA").await;
    let (tok, _) = iniciar_sesion(&t.app, "almacen@test.mx").await;
    let (tok_consulta, _) = iniciar_sesion(&t.app, "consulta@test.mx").await;

    let contenido = b"contenido de prueba";
    let (estado, creado) = pedir(
        &t.app,
        "POST",
        "/api/v1/documentos",
        Some(&tok),
        Some(json!({
            "titulo": "Acta de prueba",
            "descripcion": "Descripción de prueba",
            "archivo": {
                "nombre": "acta.txt",
                "mime": "text/plain",
                "contenido_base64": STANDARD.encode(contenido)
            }
        })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{creado}");
    assert_eq!(creado["titulo"], "Acta de prueba");
    assert_eq!(creado["descripcion"], "Descripción de prueba");
    assert_eq!(creado["archivo_nombre"], "acta.txt");
    assert_eq!(creado["archivo_version"], 1);
    assert_eq!(creado["tiene_archivo"], true);
    assert_eq!(creado["sync_estado"], "PENDIENTE");
    let id = creado["id"].as_str().unwrap().to_string();

    // CONSULTA puede listar, pero no crear.
    let (estado, listado) = pedir(
        &t.app,
        "GET",
        "/api/v1/documentos?buscar=acta&sync_estado=PENDIENTE",
        Some(&tok_consulta),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{listado}");
    assert_eq!(listado["total"], 1);
    let (estado, error) = pedir(
        &t.app,
        "POST",
        "/api/v1/documentos",
        Some(&tok_consulta),
        Some(json!({ "titulo": "No permitido" })),
    )
    .await;
    assert_eq!(estado, StatusCode::FORBIDDEN, "{error}");

    let (estado, cabeceras, bytes) =
        descargar(&t, &tok, &format!("/api/v1/documentos/{id}/archivo")).await;
    assert_eq!(estado, StatusCode::OK, "{cabeceras}");
    assert!(cabeceras["content-type"]
        .as_str()
        .unwrap_or("")
        .starts_with("text/plain"));
    assert!(cabeceras["content-disposition"]
        .as_str()
        .unwrap_or("")
        .contains("acta.txt"));
    assert_eq!(bytes, contenido);

    let (estado, editado) = pedir(
        &t.app,
        "PUT",
        &format!("/api/v1/documentos/{id}"),
        Some(&tok),
        Some(json!({
            "titulo": "Acta actualizada",
            "descripcion": "Nueva descripción"
        })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{editado}");
    assert_eq!(editado["titulo"], "Acta actualizada");
    assert_eq!(editado["archivo_version"], 1);
    assert_eq!(editado["tiene_archivo"], true);

    let (estado, reemplazado) = pedir(
        &t.app,
        "PUT",
        &format!("/api/v1/documentos/{id}"),
        Some(&tok),
        Some(json!({
            "titulo": "Acta actualizada",
            "descripcion": "Nueva descripción",
            "archivo": {
                "nombre": "acta-v2.pdf",
                "mime": "application/pdf",
                "contenido_base64": STANDARD.encode(b"%PDF-1.4 prueba")
            }
        })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{reemplazado}");
    assert_eq!(reemplazado["archivo_nombre"], "acta-v2.pdf");
    assert_eq!(reemplazado["archivo_version"], 2);

    let (estado, eliminado) = pedir(
        &t.app,
        "DELETE",
        &format!("/api/v1/documentos/{id}"),
        Some(&tok),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{eliminado}");
    assert_eq!(eliminado["eliminado"], true);
    let (estado, _) = pedir(
        &t.app,
        "GET",
        &format!("/api/v1/documentos/{id}"),
        Some(&tok),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);

    t.cerrar().await;
}

#[tokio::test]
async fn sincroniza_documentos_con_microsoft_todo() {
    let t = setup().await;
    let (mock_url, mock) = iniciar_mock_todo().await;
    crear_usuario(&t.db, "admin@test.mx", "ADMINISTRADOR").await;
    crear_usuario(&t.db, "almacen@test.mx", "ALMACEN").await;
    let (tok_admin, _) = iniciar_sesion(&t.app, "admin@test.mx").await;
    let (tok, _) = iniciar_sesion(&t.app, "almacen@test.mx").await;

    let configuracion = json!({
        "tenant": "common",
        "client_id": "cliente-prueba",
        "client_secret": "secreto-prueba",
        "list_id": "lista-prueba",
        "activo": true,
        "graph_url": mock_url,
        "oauth_url": mock_url
    });
    let (estado, error) = pedir(
        &t.app,
        "PUT",
        "/api/v1/microsoft-todo",
        Some(&tok),
        Some(configuracion.clone()),
    )
    .await;
    assert_eq!(estado, StatusCode::FORBIDDEN, "{error}");

    let (estado, config) = pedir(
        &t.app,
        "PUT",
        "/api/v1/microsoft-todo",
        Some(&tok_admin),
        Some(configuracion.clone()),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{config}");
    assert_eq!(config["client_secret_configurado"], true);
    assert_eq!(config["conectado"], false);
    assert!(config.get("client_secret").is_none());

    let (estado, dispositivo) = pedir(
        &t.app,
        "POST",
        "/api/v1/microsoft-todo/dispositivo",
        Some(&tok_admin),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{dispositivo}");
    assert_eq!(dispositivo["user_code"], "ABCD-EFGH");

    let (estado, conectado) = pedir(
        &t.app,
        "POST",
        "/api/v1/microsoft-todo/dispositivo/completar",
        Some(&tok_admin),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{conectado}");
    assert_eq!(conectado["conectado"], true);
    assert_eq!(
        conectado["cuenta"],
        "Administrador Prueba (admin@ejemplo.mx)"
    );

    let (estado, probado) = pedir(
        &t.app,
        "POST",
        "/api/v1/microsoft-todo/probar",
        Some(&tok_admin),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{probado}");
    assert_eq!(probado["listas"][0]["id"], "lista-prueba");
    assert_eq!(probado["listas"][0]["predeterminada"], true);

    let (estado, creado) = pedir(
        &t.app,
        "POST",
        "/api/v1/documentos",
        Some(&tok),
        Some(json!({
            "titulo": "Oficio de prueba",
            "descripcion": "Descripción inicial",
            "archivo": {
                "nombre": "oficio.txt",
                "mime": "text/plain",
                "contenido_base64": STANDARD.encode(b"hola")
            }
        })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{creado}");
    assert_eq!(creado["sync_estado"], "SINCRONIZADO", "{creado}");
    let id = creado["id"].as_str().unwrap().to_string();
    let tarea_id = creado["microsoft_task_id"]
        .as_str()
        .expect("id de tarea")
        .to_string();

    {
        let datos = mock.lock().unwrap();
        let tarea = datos.tareas.get(&tarea_id).expect("tarea creada en Graph");
        assert_eq!(tarea["title"], "Oficio de prueba");
        assert_eq!(tarea["body"]["content"], "Descripción inicial");
        assert_eq!(datos.adjuntos.len(), 1);
        let adjunto = datos.adjuntos.values().next().unwrap();
        assert_eq!(adjunto["name"], "oficio.txt");
    }
    let adjunto_original = mock.lock().unwrap().adjuntos.keys().next().unwrap().clone();

    let (estado, editado) = pedir(
        &t.app,
        "PUT",
        &format!("/api/v1/documentos/{id}"),
        Some(&tok),
        Some(json!({
            "titulo": "Oficio editado",
            "descripcion": "Descripción editada"
        })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{editado}");
    assert_eq!(editado["sync_estado"], "SINCRONIZADO", "{editado}");
    assert_eq!(
        mock.lock().unwrap().tareas[&tarea_id]["title"],
        "Oficio editado"
    );
    assert_eq!(
        mock.lock().unwrap().adjuntos.len(),
        1,
        "no debe duplicar el adjunto"
    );

    let (estado, reemplazado) = pedir(
        &t.app,
        "PUT",
        &format!("/api/v1/documentos/{id}"),
        Some(&tok),
        Some(json!({
            "titulo": "Oficio editado",
            "descripcion": "Descripción editada",
            "archivo": {
                "nombre": "oficio-v2.txt",
                "mime": "text/plain",
                "contenido_base64": STANDARD.encode(b"contenido nuevo")
            }
        })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{reemplazado}");
    assert_eq!(reemplazado["sync_estado"], "SINCRONIZADO", "{reemplazado}");
    {
        let datos = mock.lock().unwrap();
        assert!(!datos.adjuntos.contains_key(&adjunto_original));
        let adjunto = datos.adjuntos.values().next().expect("adjunto nuevo");
        assert_eq!(adjunto["name"], "oficio-v2.txt");
    }

    // Con la integración inactiva queda pendiente y luego se sincroniza a mano.
    let mut inactiva = configuracion.clone();
    inactiva["activo"] = json!(false);
    let (estado, _) = pedir(
        &t.app,
        "PUT",
        "/api/v1/microsoft-todo",
        Some(&tok_admin),
        Some(inactiva),
    )
    .await;
    assert_eq!(estado, StatusCode::OK);
    let (estado, pendiente) = pedir(
        &t.app,
        "POST",
        "/api/v1/documentos",
        Some(&tok),
        Some(json!({
            "titulo": "Pendiente de sincronizar",
            "descripcion": "Se enviará después"
        })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{pendiente}");
    assert_eq!(pendiente["sync_estado"], "PENDIENTE");
    let pendiente_id = pendiente["id"].as_str().unwrap().to_string();

    let (estado, _) = pedir(
        &t.app,
        "PUT",
        "/api/v1/microsoft-todo",
        Some(&tok_admin),
        Some(configuracion),
    )
    .await;
    assert_eq!(estado, StatusCode::OK);
    let (estado, sincronizacion) = pedir(
        &t.app,
        "POST",
        "/api/v1/documentos/sincronizar",
        Some(&tok),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{sincronizacion}");
    assert_eq!(sincronizacion["configurada"], true);
    assert!(sincronizacion["procesados"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(sincronizacion["errores"], 0);

    let (estado, detalle) = pedir(
        &t.app,
        "GET",
        &format!("/api/v1/documentos/{pendiente_id}"),
        Some(&tok),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{detalle}");
    assert_eq!(detalle["sync_estado"], "SINCRONIZADO", "{detalle}");

    let (estado, eliminado) = pedir(
        &t.app,
        "DELETE",
        &format!("/api/v1/documentos/{id}"),
        Some(&tok),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{eliminado}");
    assert!(
        !mock.lock().unwrap().tareas.contains_key(&tarea_id),
        "la tarea remota debe eliminarse"
    );

    t.cerrar().await;
}

#[tokio::test]
async fn sincroniza_documento_creado_sin_conexion_y_snapshot() {
    let t = setup().await;
    crear_usuario(&t.db, "almacen@test.mx", "ALMACEN").await;
    let (token, _) = iniciar_sesion(&t.app, "almacen@test.mx").await;
    let dispositivo = common::registrar_dispositivo(&t.app, &token, "equipo-offline").await;
    let id = uuid::Uuid::new_v4();
    let clave = uuid::Uuid::new_v4();
    let archivo = STANDARD.encode("contenido offline");

    let (estado, creado) = common::push_operacion(
        &t.app,
        &token,
        &dispositivo,
        clave,
        "CREAR_DOCUMENTO",
        json!({
            "id": id,
            "titulo": "Documento sin conexión",
            "descripcion": "Creado sin Internet",
            "archivo": {
                "nombre": "nota.txt",
                "mime": "text/plain",
                "contenido_base64": archivo
            }
        }),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{creado}");
    assert_eq!(creado["estado"], "ACEPTADA", "{creado}");
    assert_eq!(creado["resultado"]["id"], id.to_string());
    assert_eq!(creado["resultado"]["titulo"], "Documento sin conexión");
    assert_eq!(creado["resultado"]["sync_estado"], "PENDIENTE");

    // Reintentar con la misma clave no debe duplicar el documento.
    let (estado, repetido) = common::push_operacion(
        &t.app,
        &token,
        &dispositivo,
        clave,
        "CREAR_DOCUMENTO",
        json!({ "id": id, "titulo": "Documento sin conexión", "descripcion": "Creado sin Internet" }),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{repetido}");
    assert_eq!(repetido["estado"], "ACEPTADA", "{repetido}");

    let (estado, snapshot) = pedir(
        &t.app,
        "GET",
        &format!("/api/v1/sync/snapshot?dispositivo_id={dispositivo}"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{snapshot}");
    let documentos = snapshot["documentos"].as_array().expect("documentos en snapshot");
    assert!(
        documentos.iter().any(|documento| documento["id"] == id.to_string()),
        "{snapshot}"
    );

    let (estado, actualizado) = common::push_operacion(
        &t.app,
        &token,
        &dispositivo,
        uuid::Uuid::new_v4(),
        "ACTUALIZAR_DOCUMENTO",
        json!({
            "id": id,
            "titulo": "Documento actualizado sin conexión",
            "descripcion": "Cambio pendiente"
        }),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{actualizado}");
    assert_eq!(actualizado["estado"], "ACEPTADA", "{actualizado}");
    assert_eq!(actualizado["resultado"]["titulo"], "Documento actualizado sin conexión");

    let (estado, eliminado) = common::push_operacion(
        &t.app,
        &token,
        &dispositivo,
        uuid::Uuid::new_v4(),
        "ELIMINAR_DOCUMENTO",
        json!({ "id": id }),
    )
    .await;
    assert_eq!(estado, StatusCode::OK, "{eliminado}");
    assert_eq!(eliminado["estado"], "ACEPTADA", "{eliminado}");

    let (estado, _) = pedir(
        &t.app,
        "GET",
        &format!("/api/v1/documentos/{id}"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);

    t.cerrar().await;
}