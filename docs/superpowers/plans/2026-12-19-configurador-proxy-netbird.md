# Configurador de proxy NetBird — Plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Permitir que el administrador configure desde la pantalla Configuración un proxy NetBird ya existente y que la API lo use para Paperless-ngx y la consulta de expedientes.

**Architecture:** La integración `NETBIRD` reutiliza la tabla `integraciones` (`url` + `activo`). Un helper del backend construye los clientes `reqwest` con `Proxy::all` cuando la integración está activa. La UI agrega una tarjeta con guardar/probar.

**Tech Stack:** Rust (Axum, SQLx, reqwest con feature `socks`), PostgreSQL, Svelte 5 + TypeScript.

**Spec:** `docs/superpowers/specs/2026-12-19-configurador-proxy-netbird-design.md`

## Global Constraints
- Idioma de interfaz y mensajes: español (México).
- Solo `ADMINISTRADOR` con permiso `admin:integraciones`.
- Esquemas de proxy permitidos: `socks5`, `socks5h`, `http`, `https`; host y puerto obligatorios; sin credenciales en la URL.
- No instalar ni administrar NetBird desde la aplicación.
- Microsoft To Do no debe usar el proxy.

## Review Focus
- URL de proxy con esquema válido pero sin puerto explícito: debe rechazarse.
- URL con `usuario:clave@`: debe rechazarse para no guardar secretos en URL/auditoría.
- NetBird inactivo o sin URL: las integraciones deben seguir funcionando sin proxy.
- Proxy activo pero inalcanzable: el error debe incluir la cadena de causas y no confundirse con un error de token.
- Paperless sin configurar al probar NetBird: debe devolver un mensaje claro, no un 500.

---
### Task 1: Migración y validación del proxy

**Files:**
- Create: `server/migrations/0025_netbird.sql`
- Modify: `server/Cargo.toml` (feature `socks` en reqwest)
- Modify: `server/src/api/integraciones.rs`

**Interfaces:**
- Produces: `validar_url_proxy(valor: &str, activo: bool) -> Result<String, ApiError>`; clave `NETBIRD` aceptada por `guardar`.

- [ ] **Step 1:** Crear migración con `INSERT INTO integraciones (clave) VALUES ('NETBIRD') ON CONFLICT DO NOTHING;`.
- [ ] **Step 2:** Escribir pruebas unitarias de `validar_url_proxy`: acepta `socks5h://netbird:1080` y `http://127.0.0.1:3128`; rechaza `ftp://host:21`, `socks5h://host` (sin puerto), `socks5h://u:p@host:1080` y URL activa vacía.
- [ ] **Step 3:** Implementar `validar_url_proxy` y caso `NETBIRD` en `guardar` (sin `normalizar_url`, sin token).
- [ ] **Step 4:** Ejecutar `cargo test --lib validar_url_proxy` en `server/` y verificar que pasa.

### Task 2: Clientes HTTP con proxy y endpoint de prueba

**Files:**
- Modify: `server/src/api/integraciones.rs`
- Modify: `server/src/api/mod.rs`

**Interfaces:**
- Produces: `cargar_proxy_netbird(&AppState) -> Result<Option<String>, ApiError>`, `construir_cliente_http(proxy: Option<&str>, timeout: Duration) -> Result<reqwest::Client, reqwest::Error>`, handler `probar_netbird`, ruta `POST /api/v1/integraciones/netbird/probar`.

- [ ] **Step 1:** Escribir pruebas unitarias de `construir_cliente_http` con `socks5h://127.0.0.1:1080`, `http://127.0.0.1:3128` y `None`.
- [ ] **Step 2:** Implementar `cargar_proxy_netbird` y `construir_cliente_http`.
- [ ] **Step 3:** Usar `cargar_proxy_netbird` + `construir_cliente_http` en `consultar_expediente`, `probar_paperless` e `importar_paperless`.
- [ ] **Step 4:** Implementar `probar_netbird`: exige admin, valida que NetBird esté activo, toma la URL de Paperless, hace GET a `/api/documents/?page_size=1` con el proxy, y responde éxito indicando el código HTTP (falla en error de red, 407 o 5xx).
- [ ] **Step 5:** Registrar la ruta en `api/mod.rs`; ejecutar `cargo test --lib` y `cargo check`.

### Task 3: Tarjeta en Configuración

**Files:**
- Modify: `desktop/src/lib/paneles/Configuracion.svelte`

**Interfaces:**
- Consome `PUT /api/v1/integraciones/NETBIRD` y `POST /api/v1/integraciones/netbird/probar`.

- [ ] **Step 1:** Agregar estados `netbirdUrl`, `netbirdActivo`, `netbirdProbando` y aplicar la integración `NETBIRD` al cargar.
- [ ] **Step 2:** Agregar la tarjeta “NetBird (proxy de salida)” con URL, casilla activa, Guardar y Probar conexión.
- [ ] **Step 3:** Implementar `guardarNetbird` y `probarNetbird`; al probar guardar primero y avisar si está inactivo.
- [ ] **Step 4:** Ejecutar `npm run check` y `npm run build` en `desktop/`.

### Task 4: Documentación y verificación final

**Files:**
- Modify: `docs/PROGRESO.md`
- Modify: `docs/DESPLIEGUE.md` (sección breve de NetBird si ya hay sección de Paperless)

- [ ] **Step 1:** Documentar en `docs/PROGRESO.md` el configurador, migración y pruebas ejecutadas.
- [ ] **Step 2:** Agregar instrucción breve de uso en `docs/DESPLIEGUE.md`.
- [ ] **Step 3:** Ejecutar `cargo test --lib`, `cargo check`, `npm run check`, `npm run build` y registrar resultados reales.
