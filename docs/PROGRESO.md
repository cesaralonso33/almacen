# Progreso real del proyecto

Última actualización: 2026-11-15

## Resumen

El repositorio contiene un **starter funcional pero de prototipo**: la API Rust compila, migra y
ejecuta el ciclo de pedido → preparación → descarte → entrega parcial → acuse → custodia →
devolución. No hay autenticación, ni pruebas automatizadas, ni sincronización, ni una UI real, y
el escritorio Tauri no compila por falta de iconos. No es desplegable.

## Entorno de diagnóstico

| Herramienta | Versión | Estado |
|---|---|---|
| cargo / rustc | 1.90.0 | disponible |
| node / npm | v22.18.0 / 11.19.1 | disponible |
| docker | — | **no disponible** |
| PostgreSQL | 14.5 (Laragon, localhost:5432) | disponible |
| git | disponible, pero el proyecto **no es repositorio** | — |

## Comandos ejecutados y resultados reales

| Comando | Directorio | Resultado |
|---|---|---|
| `cargo check` | `server/` | **OK**, 1 advertencia (`Postgres`, `Transaction` sin usar) |
| `cargo test` | `server/` | **OK**, `running 0 tests` |
| `npm install` | `desktop/` | OK, 43 paquetes, 3 vulnerabilidades bajas, aviso de scripts de `esbuild` |
| `npm run build` | `desktop/` | **OK**, `dist/` generado (38.36 kB JS) |
| `cargo check` | `desktop/src-tauri/` | **FALLA**: ``icons/icon.ico` not found; required for generating a Windows Resource file`` |
| `npm run check` | `desktop/` | no existe el script |

## Verificación funcional de la API

Base de prueba creada para la revisión: `expedientes_review` (PostgreSQL local, usuario `postgres`).
La API se ejecutó con `DATABASE_URL` apuntando a esa base y aplicó la migración `0001` al arrancar
(`_sqlx_migrations` = 1 fila). Se sembraron 4 usuarios y 6 expedientes ficticios.

Escenario ejecutado por HTTP (códigos reales):

1. `POST /pedidos` con 5 expedientes → **200**.
2. Detalle inicial → `PENDIENTE`, 0 entregados, 0 descartados.
3. Preparar 2 renglones → **200/200**; descartar 1 con motivo → **200**; motivo `"No"` → **400**.
4. `POST /entregas` con 2 renglones → **200**, `PENDIENTE_RECEPCION`. Pedido → `PARCIAL` (1 descartado).
5. Repetir despacho del mismo renglón → **409**.
6. Confirmar con usuario distinto al receptor → **403**; receptor correcto → **200**; repetir → **409**.
7. Preparar/despachar/confirmar los 2 restantes → pedido **COMPLETADO** con 4 entregados + 1 descartado.
8. Devolución por el custodio → **200** y el expediente vuelve a `ALMACEN` **sin acuse del almacén**.
9. Pedido nuevo sobre un expediente en custodia → **200** (debería rechazarse).
10. Pedido con expediente inexistente → **500** (debería ser 404/422).
11. Ruta inexistente → **404** con cuerpo vacío; método incorrecto → **405** con cuerpo vacío.
12. Concurrencia: dos despachos simultáneos del mismo renglón → **200 y 409**, una sola entrega.
13. Concurrencia: dos confirmaciones simultáneas del mismo acuse → **200 y 409**, **1 custodia activa**,
    3 movimientos, ninguna entrega duplicada.

Conclusión: los criterios 1, 2, 5 y 8 se sostienen; 3, 4 y 11 son parciales; 6, 7, 9, 10 y 12 no se
cumplen.

## Hallazgos por severidad

### Críticos

1. **Identidad suministrada por el cliente** (`server/src/main.rs:13-18`): `actor_id`,
   `solicitante_id` y `receptor_id` vienen del cuerpo. Sin login no hay cadena de custodia válida.
2. **Devolución sin acuse del almacén** (`main.rs:138-152`): el custodio cierra la custodia y deja el
   expediente en `ALMACEN` en una sola llamada. Viola el criterio 6 y el modelo de doble confirmación.
3. **Sin RBAC**: cualquier usuario puede preparar, descartar, despachar y confirmar por cualquiera.
4. **Escritorio no compila** (falta `src-tauri/icons/icon.ico`), por lo que no hay aplicación instalable.
5. **Sin control de versiones**: no existe `.git`; cualquier cambio es irreversible.

### Altos

6. Errores inconsistentes: FK inexistente → **500**; framework → 400/404/405 con cuerpo vacío.
   No hay tipo de error uniforme `{code, message, correlation_id}`.
7. `POST /pedidos` no valida existencia ni disponibilidad de los expedientes; acepta expedientes ya
   entregados o en custodia (verificado).
8. No hay reservas ni vencimiento: `PREPARADO` es el único bloqueo y no caduca (`main.rs:63-80`).
9. No hay idempotencia efectiva: la tabla `processed_commands` existe pero ningún endpoint la usa;
   un reintento de red puede duplicar movimientos.
10. `entregas.estado` usa `PENDIENTE_RECEPCION`/`CONFIRMADA` en lugar de `DESPACHADA`/`RECIBIDA`
    exigidos; `pedido_items` no admite `RESERVADO` ni `CANCELADO`; no existe `CANCELADO` de pedido.
11. `expedientes.numero` es `UNIQUE` global; el requisito pide unicidad parametrizable por unidad/año.
12. Inversión de orden de bloqueo: `prepare` bloquea renglón → expediente (`main.rs:65-70`) y
    `dispatch` bloquea expediente → renglón (`main.rs:91-98`). Riesgo de deadlock bajo carga;
    no se reprodujo en 12 intentos con dos procesos, queda como riesgo abierto.
13. Sin tabla de auditoría append-only: `movimientos` es mutable y no guarda resultado, ubicación,
    dispositivo, IP ni ID de correlación.

### Medios

14. Escritorio: la outbox serializa el payload como `"numero|descripcion"` (`desktop/src-tauri/src/lib.rs:23`),
    no hay motor de sincronización, ni migraciones locales versionadas, ni cifrado de SQLite.
15. Escritorio: `crear_expediente_local` usa el estado `PENDIENTE_SYNC`, que el servidor no conoce;
    `numero UNIQUE` local chocará con números ya sincronizados.
16. UI (`desktop/src/App.svelte`): 20 líneas, sin navegación, autenticación, pedidos, entregas,
    estados de conexión, accesibilidad ni Tailwind.
17. `package.json` no incluye Tailwind, `svelte-check`, pruebas ni script `check`; `bundle.active=false`
    en `tauri.conf.json` (no se genera instalador).
18. Infra: solo PostgreSQL; faltan API, Caddy, healthchecks, `.env.example`, backups y restauración.
19. API: sin configuración (`DATABASE_URL` por entorno), puerto `0.0.0.0:3000` fijo, sin CORS, sin TLS,
    sin límite de tasa, sin apagado ordenado, `/health` no comprueba la base.
20. Sin `docs/`, `scripts/`, `tests/`, `.gitignore` ni `.env.example`.

## Avance 2026-11-15 — segundo bloque

### Control de versiones

- `git init -b main` y `.gitignore` (Rust, Node, entornos, bases locales, esquemas generados de Tauri).
- Commit inicial `9cbe5fa` con 37 archivos versionados.

### Escritorio

- `scripts/generar-iconos.ps1` genera `icon.ico` (PNG 256 incrustado) y los PNG que espera Tauri.
- `cargo check` en `desktop/src-tauri` → **OK** (antes fallaba por `icons/icon.ico` ausente).

### Modelo de datos (migración `0002_modelo_institucional.sql`)

Añadido, sin eliminar datos:

- `usuarios` (renombrada desde `users`) con correo, hash de contraseña, estado y marcas de tiempo.
- RBAC: `roles`, `permisos`, `rol_permisos`, `usuario_roles` con índice único de asignación activa.
- `dispositivos`, `sesiones` (refresh único, revocación, reemplazo) y `sync_devices`.
- `ubicaciones` jerárquicas EDIFICIO > AREA > ESTANTE > CAJA con trigger de validación y
  unicidad de código por padre (incluido el nivel raíz).
- `expedientes`: `unidad`, `anio`, `ubicacion_id`; la unicidad de `numero` ahora es por
  unidad/año mediante índice único.
- `reservas` con `expira_en` y una sola reserva activa por expediente.
- `motivos_descarte` (5 claves) y `descartes` con detalle obligatorio para `OTRO`.
- `acuses` e `incidencias`.
- `auditoria` append-only con reglas `DO INSTEAD NOTHING` para UPDATE y DELETE.
- `sync_events` con secuencia global y tombstones; `operaciones_idempotentes` por
  (clave, dispositivo).
- Semillas de roles, 17 permisos, motivos de descarte y una ubicación base.

### Pruebas

`cargo test` (12 pruebas de integración, base efímera por prueba): **12 passed, 0 failed**.
Verificado también que la migración `0002` se aplica sobre la base ya poblada de la revisión
(2 migraciones) y que el flujo pedido → preparar → despachar → confirmar sigue devolviendo
`COMPLETADO` con una custodia activa.

### Pendiente inmediato

- Alinear `entregas.estado` y `pedido_items.estado` con el modelo exigido (DESPACHADA/RECIBIDA,
  RESERVADO/CANCELADO) al reescribir los endpoints en Fase 2–3.
- Semillas de usuarios de demostración con Argon2id (requiere el código de autenticación).
- Conectar `reservas` a `prepare`/`dispatch` (hoy solo existe la tabla).

### Autenticación y RBAC (Fase 2)

Reestructuración del servidor en biblioteca + binario:

```
server/src/
  lib.rs, main.rs, config.rs, error.rs, limiter.rs, audit.rs
  auth/{mod,password,tokens,extractor}.rs
  api/{mod,entrada,auth,admin,pedidos,entregas,expedientes}.rs
  bin/seed_demo.rs
```

- Argon2id, JWT HS256 de 18 horas ligado a `sesiones.id`, refresh opaco rotativo con hash SHA-256
  y detección de reuso (el refresh anterior devuelve 401 tras rotar).
- Extraer identidad del token: se eliminaron `actor_id`, `solicitante_id` y `receptor_id` de los
  cuerpos; `deny_unknown_fields` hace que enviarlos devuelva 400.
- Permisos verificados en cada endpoint (`pedidos:crear`, `pedidos:preparar`, `entregas:despachar`,
  `entregas:confirmar`, `devoluciones:solicitar`, `admin:usuarios`, ...).
- Limitador de login: 5 fallos → 429.
- Cambio de contraseña revoca todas las sesiones; desactivar un usuario revoca y bloquea el acceso.
- Errores uniformes también en 404, 405 y JSON inválido; se añadió `fallback` y
  `method_not_allowed_fallback`.
- `seed_demo` crea 4 cuentas y 6 expedientes ficticios con Argon2id; es idempotente
  (verificado: 4 usuarios, 6 expedientes y 4 asignaciones tras ejecutarlo dos veces).

### Pruebas de la Fase 2

`cargo test`: **28 pruebas, 0 fallos** (16 de autenticación/RBAC + 12 de modelo de datos).

Verificación manual contra PostgreSQL real (`expedientes_fase2`, API en el puerto 3000):

| Escenario | Resultado |
|---|---|
| Login de solicitante, almacén y consulta | 200 con permisos distintos por rol |
| `GET /auth/me` sin token | 401 `NO_AUTENTICADO` |
| `POST /pedidos` con `solicitante_id` en el cuerpo | 400 |
| Pedido creado por sesión | 200, solicitante = usuario del token |
| Preparar con perfil CONSULTA | 403 `SIN_PERMISO` |
| Despacho y confirmación por el receptor | 200, pedido `COMPLETADO` |
| Confirmación por el almacén | 403 |
| Refresh reutilizado | 401 |
| Logout y reutilización del access | 401 |
| Ruta inexistente / método incorrecto | 404 / 405 con JSON uniforme |
| Auditoría | 7 eventos con actor y resultado |
| Sesiones | 4 creadas, 2 revocadas |

### Pendientes conocidos de la Fase 2

- La API no emite tokens para dispositivos: `sesiones.dispositivo_id` queda nulo hasta la Fase 4.
- `debe_cambiar_password` se informa en el login, pero no bloquea las demás rutas.
- No hay CORS ni TLS: se resuelven en la Fase 6 dentro de la red institucional.

### Devoluciones, transferencias y cancelación (Fase 3)

Migración `0003_devoluciones_y_transferencias.sql`:

- `entregas.estado` pasa a `PREPARADA | DESPACHADA | RECIBIDA | CANCELADA | INCIDENCIA`; los datos
  existentes se convierten (`PENDIENTE_RECEPCION` → `DESPACHADA`, `CONFIRMADA` → `RECIBIDA`).
- `pedido_items` admite `RESERVADO` y `CANCELADO`, con `cancelado_motivo`.
- `pedidos.cancelado_en`, `cancelado_por`, `cancelado_motivo` con restricción de coherencia.
- `devoluciones` (SOLICITADA/CONFIRMADA/CANCELADA) con índice único de una solicitud activa.
- `transferencias` (SOLICITADA/ACEPTADA/RECHAZADA/CANCELADA) con índice único de una activa.
- Permiso `transferencias:solicitar` para ADMINISTRADOR, ALMACEN y USUARIO.

Endpoints nuevos:

- `POST /devoluciones` y `POST /devoluciones/{id}/confirmar`, `GET /devoluciones`.
- `POST /transferencias` y `POST /transferencias/{id}/aceptar|rechazar`.
- `POST /pedidos/{id}/cancelar`.
- Se retiró `POST /expedientes/{id}/devolver`, que permitía cerrar la custodia sin acuse.

Pruebas nuevas (`tests/custodia.rs`, 8):

1. La devolución no cierra la custodia hasta el acuse del almacén; el custodio recibe 403 y un
   segundo acuse devuelve 409.
2. Solo el custodio puede solicitar la devolución (409 en caso contrario).
3. La transferencia no cambia de custodio hasta la aceptación; el origen no puede aceptar (403).
4. El rechazo no altera la custodia.
5. Dos aceptaciones simultáneas → 200 y 409, una sola custodia y una sola transferencia aceptada.
6. Devolución y transferencia son mutuamente excluyentes (409).
7. Cancelar un pedido libera reservas, marca los renglones como CANCELADO y conserva el pedido.
8. No se cancela un pedido con renglones entregados o en tránsito (409).

`cargo test`: **36 pruebas, 0 fallos** (16 auth/RBAC + 8 custodia + 12 modelo).

Verificación manual sobre `expedientes_fase2` (base con datos de la Fase 2):

| Escenario | Resultado |
|---|---|
| Migración 0003 sobre datos existentes | entrega `CONFIRMADA` quedó como `RECIBIDA` |
| Devolución solicitada | 200, custodia activa sigue en 1 |
| Acuse del almacén | 200, custodia activa 0, expediente `ALMACEN` |
| Segundo acuse | 409 |
| Transferencia solicitada | 200, custodio sigue siendo el origen |
| Aceptación por el destino | 200, custodio `admin@demo.mx`, una sola custodia |
| Cancelación de pedido | 200, estado `CANCELADO`, renglón `CANCELADO` |
| Bandeja `/devoluciones` | 200 |

### Sincronización offline (Fase 4)

Servidor:

- Migración `0004`: `pedidos.version`, índice de eventos por usuario y reglas que hacen
  `sync_events` inmutable.
- `POST /sync/dispositivos`, `POST /sync/push`, `GET /sync/pull`, `GET /sync/snapshot`.
- Los eventos se emiten dentro de la transacción de negocio en pedidos, ítems, entregas,
  devoluciones y transferencias.
- Visibilidad: `GLOBAL` (expedientes/custodia), `ROL` (`ALMACEN`) y `USUARIO` (solicitante).
- Push idempotente por (clave, dispositivo): replay del resultado, rechazo de duplicados
  concurrentes y `operaciones_idempotentes` como registro.
- Solo `CREAR_PEDIDO` se acepta offline; cualquier otra operación devuelve `RECHAZADA`.

Escritorio (`desktop/src-tauri/src/{db,sync,api}.rs`):

- Esquema SQLite v1 con proyecciones (`expedientes`, `pedidos`, `pedido_items`, `entregas`),
  `outbox`, `sync_metadata`, `sync_conflicts` y `sync_status`.
- El lote de eventos y el cursor se escriben en una sola transacción; si un evento es inválido,
  se revierte todo y el cursor no avanza (probado).
- Retroceso exponencial con jitter para reintentos; los rechazos crean conflicto y no se reenvían.
- Snapshot cuando el cursor ya no es válido.
- Comandos Tauri: `login`, `logout`, `estado_sync`, `sincronizar`, `crear_pedido_local`,
  `listar_expedientes`, `listar_conflictos`.

Pruebas:

- Servidor: **45 pruebas** (16 auth/RBAC + 8 custodia + 12 modelo + 9 sync).
- Escritorio: **8 pruebas** del motor de sincronización.
- Casos cubiertos: snapshot, paginación y orden, cursor inválido, filtrado por usuario,
  idempotencia, duplicado concurrente, operación no permitida offline, dispositivo ajeno,
  corte de red con outbox persistente, lote inválido sin avance de cursor.

Verificación manual contra `expedientes_fase2`:

| Escenario | Resultado |
|---|---|
| Flujo completo tras añadir eventos | preparar/despachar/confirmar 200 |
| Registro de dispositivo | 200 con `dispositivo_id` |
| Push `CREAR_PEDIDO` | `ACEPTADA`, pedido creado |
| Replay con la misma clave | `ACEPTADA`, mismo `pedido_id`, sin duplicado |
| Pull con cursor 0 | eventos ordenados y filtrados por usuario |
| Snapshot | 6 expedientes, 5 pedidos, cursor |

Limitaciones conocidas:

- No hay SSE/WebSocket: el pull periódico recupera los cambios; es suficiente para la fase.
- Los tokens viven en memoria del proceso; al reiniciar la aplicación se requiere iniciar sesión.
- La interfaz Svelte todavía no consume los comandos (Fase 5).

### Interfaz Svelte 5 (Fase 5)

- Tailwind CSS 3 + PostCSS; `svelte.config.js` con `vitePreprocess`.
- Componentes: `Login`, `Shell` (navegación por permisos, barra de sincronización, conflictos),
  `Modal`, `Insignia` y nueve paneles.
- Endpoints de consulta añadidos en el servidor: tablero, pedidos, custodias, expedientes,
  historial, entregas pendientes y directorio de usuarios.
- El detalle de pedido ahora incluye número y descripción del expediente de cada renglón.
- Comando Tauri `peticion`: proxy autenticado con lista blanca de rutas `/api/v1/`; la interfaz
  nunca recibe el token.
- Sin conexión: la tabla de expedientes cae a la copia local con aviso; el alta de pedido se
  guarda en el outbox y se marca como pendiente.

Verificación:

| Comprobación | Resultado |
|---|---|
| `npm run check` (svelte-check) | **0 errores, 0 advertencias** |
| `npm run build` | OK, 85 kB JS y 19.5 kB CSS |
| `cargo build` escritorio | OK |
| `cargo test` servidor | **52 pruebas, 0 fallos** |
| `cargo test` escritorio | **8 pruebas, 0 fallos** |

Limitación honesta: no se ejecutó la ventana Tauri de forma automatizada, por lo que los flujos
están verificados por compilación y por las pruebas de la API que consumen, no por una prueba E2E
de interfaz. Queda para la Fase 6 junto con la instalación.

### Despliegue institucional (Fase 6)

- `server/Dockerfile` multi-etapa; `expedientes-api`, `seed_demo` y `crear_admin` en imagen Debian slim con usuario 10001.
- `infra/docker-compose.yml`: PostgreSQL 17, API y Caddy con healthchecks, reinicio automático y
  red interna; solo Caddy publica 80/443.
- `infra/Caddyfile` (certificados institucionales) y `Caddyfile.interno` (CA interna de Caddy).
- `infra/backup/backup.sh` y `infra/restore/restore.sh` con retención, confirmación y respaldo previo.
- `.env.example`, `.gitattributes` (LF en scripts) y `.dockerignore`.
- `crear_admin` para aprovisionar la cuenta administradora inicial sin datos de demostración.
- Paquete NSIS activado, iconos y CSP; dirección del servidor configurable desde el acceso y
  persistida en SQLite (`servidor_actual` / `configurar_servidor`).
- Documentación: `DESPLIEGUE.md`, `OPERACION.md`, `SEGURIDAD.md`, `ARQUITECTURA.md`,
  `MODELO_DATOS.md`, `SINCRONIZACION.md`, `PRUEBAS.md`.

Verificación:

| Comprobación | Resultado |
|---|---|
| Compose YAML | válido; servicios `postgres`, `api`, `caddy`; sin puertos en base ni API |
| `bash -n` de respaldo y restauración | OK, sin CRLF |
| `tauri.conf.json` | aceptado por `cargo check` |
| `npm run check` / `npm run build` | 0 errores / build OK |
| `cargo test` servidor | 72 pruebas en verde |
| `cargo test` escritorio | 8 pruebas en verde |

Limitación: **Docker no está instalado en este equipo**, por lo que `docker compose up`, la
construcción de la imagen y la emisión TLS no se ejecutaron aquí. El paquete NSIS tampoco se
generó (requiere herramientas de empaquetado y red). Queda como verificación pendiente en el
servidor Debian de destino.

## Estado frente a las fases

- Fase 0: **completada** (este documento y `docs/PLAN.md`).
- Fase 1: **parcial**. Modelo institucional y pruebas de invariantes listos; falta revisar el uso de
  `movimientos` frente a `auditoria`.
- Fase 2: **completada**. Autenticación, sesiones rotativas, RBAC, administración y auditoría.
- Fase 3: **completada**. Devoluciones con acuse, transferencias con aceptación, cancelación y
  estados operativos.
- Fase 4: **completada**. Push idempotente, pull incremental filtrado, snapshot y motor local con
  outbox y conflictos.
- Fase 5: **completada**. Interfaz Svelte 5 con Tailwind, paneles por rol y estados de
  sincronización; pendiente la prueba E2E de la ventana.
- Fase 6: **completada** en artefactos y documentación; verificación con Docker pendiente en el
  servidor de destino.

## Siguiente acción recomendada

1. Inicializar git y añadir `.gitignore`.
2. Corregir el build del escritorio (iconos) para poder verificar la cadena completa.
3. Migración `0002` con RBAC, sesiones, ubicaciones, reservas, catálogos y auditoría.
4. Sustituir `actor_id` por identidad de sesión y añadir el tipo de error uniforme.
5. Implementar devolución con acuse de almacén y transferencias con acuse de receptor.
6. Añadir suite de integración Rust contra PostgreSQL (criterios 1–6 y concurrencia).

## Limitaciones del diagnóstico

- No hay Docker en el equipo, por lo que el `docker-compose.yml` no se pudo validar.
- La base de prueba quedó en `expedientes_review`; los datos son ficticios.
- El escritorio no se pudo ejecutar por el fallo de compilación indicado.

## Adecuación para VPS con Portainer (17/11/2026)

- El VPS responde `http://129-121-117-177.sslip.io/health` con `{"ok":true}`, pero rechaza TLS en
  443. Dentro del contenedor, `caddy validate` y los logs muestran `automatic HTTPS is completely
  disabled` y un sitio `:80`: el contenedor quedó creado con `Caddyfile.http` aunque `.env` ya
  declara `CADDYFILE=./Caddyfile.publico`. Si el stack lo administra Portainer, el valor efectivo
  puede estar en la UI; actualícelo allí y use *Update the stack*. Recrear solo Caddy desde el host
  corrige el contenedor de forma temporal, pero la próxima actualización puede revertirlo.
- `docker-compose.yml` (CLI): `BIND_IP` opcional, `CERTS_DIR`, imagen local estable, límites de
  logs, `no-new-privileges` y periodos de gracia. No se publica 443/udp para no anunciar HTTP/3 sin
  abrir y verificar su firewall.
- `docker-compose.portainer.yml`: stack para Portainer con **imagen ya construida** y rutas
  **absolutas** de Caddy. No usa `build` ni montajes relativos, porque los stacks Git de Portainer
  clonan el repositorio dentro de su contenedor y esos paths se resuelven en el host.
- `preparar-vps.sh --portainer`: genera secretos, `infra/.env` e `infra/portainer.env` (600, ignorado
  por Git) con `API_IMAGE`, `CADDYFILE` y `CERTS_DIR` absolutos; no levanta el stack ni crea el
  administrador.
- `verificar-tls.sh`: usa Docker directamente (sin exigir el plugin `compose`), lee el `SITIO`
  efectivo del contenedor, separa el saludo TLS del estado de `/health`, revisa certificado, HTTP
  en claro, rutas de montaje huérfanas y acceso externo.
- Documentación de Portainer corregida: los puertos publicados por Docker no pasan por UFW; se
  recomienda publicar 9443 solo en loopback con túnel SSH y retirar 8000 si no se usa Edge.
- Validación local: `bash -n`, YAML con PyYAML, `--portainer` en copia temporal y `verificar-tls.sh`
  con Docker/curl simulados (HTTP obsoleto, TLS fallido, TLS correcto y montaje huérfano).
- **Pendiente:** desplegar y medir el flujo real en el VPS con Portainer; hasta entonces no se
  afirma que el stack Repository esté verificado en producción.

## Sesión extendida (17/11/2026)

- Valores predeterminados: `ACCESS_TTL_MINUTOS=1080`, `REFRESH_TTL_MINUTOS=1440` e
  `IDLE_TTL_MINUTOS=1080` (24 horas máximas, 18 horas sin actividad). El escritorio renueva el
  token de acceso automáticamente.
- El escritorio usa el mismo límite de 18 horas en `INACTIVIDAD_MS`; si solo se cambiara el
  servidor, la aplicación seguiría cerrando antes.
- Las pruebas de sesión ahora cubren 24 horas de duración, cierre tras 19 horas sin actividad,
  actividad reciente a las 17 horas y exclusión de la sincronización.
- Las instalaciones existentes deben actualizar su `.env` o las variables de Portainer; el cambio
  de valores predeterminados no modifica archivos `.env` ya creados.

## Asignación masiva de pedidos (17/11/2026)

- El permiso `pedidos:asignar` permite al administrador crear un pedido a nombre de otro usuario
  desde un listado de expedientes.
- La custodia no cambia en la asignación: el pedido entra al flujo normal de almacén y el
  destinatario confirma la recepción con su acuse.
- La operación valida usuario destino activo y con permiso de lectura de pedidos, rechaza
  duplicados y expedientes inexistentes, y registra `pedidos.asignar` en auditoría.
- La interfaz añade el panel **Asignaciones**, con búsqueda, filtro de disponibilidad y selección
  múltiple. Las pruebas nuevas cubren el flujo, el permiso y los rechazos.

## Endurecimiento de la API (17/11/2026)

- Límite de cuerpo de 2 MiB, timeout de 60 segundos y `CatchPanicLayer`.
- Cabeceras de seguridad en todas las respuestas, incluidas las de error.
- Límites de longitud para correo y contraseña.
- El limitador de login sigue siendo por correo y en memoria; el límite por IP corresponde al
  proxy/firewall.
- Pruebas nuevas: cabeceras, rechazo de cuerpos grandes y credenciales abusivas.

## Rendimiento integrado (18/11/2026)

- Se incorporaron los índices trigram para búsqueda parcial (`0008`), el tablero en una sola
  consulta, las cargas concurrentes de inicio/reportes y el single-flight de sincronización.
- `server/build.rs` fuerza recompilar los binarios cuando cambian las migraciones embebidas.
- Pruebas: búsqueda con Unicode/comodines/índices y coordinación de sincronización.

## Actualización firmada y SQLCipher (18/11/2026)

- SQLite local cifrada con SQLCipher; la clave se guarda en el Administrador de credenciales de
  Windows (DPAPI). La migración desde una base plana conserva los datos y elimina la copia plana.
- Tauri updater configurado con firma minisign, `createUpdaterArtifacts`, revisión al iniciar y
  cada 6 horas, y panel de actualización con confirmación antes de reiniciar.
- La API publica `/updates` desde el volumen `UPDATES_DIR`; el manifiesto y el NSIS se generan con
  `scripts/publicar-actualizacion.ps1`.
- Versión `0.1.4`: agrega el perfil Administrativo y DARFES. Incluye P.A. y el listado de años
  desde 2020 sobre la base de updater/SQLCipher de `0.1.1`; las instalaciones anteriores a
  `0.1.1` requieren una instalación manual única.
- CI añadido para pruebas del servidor y escritorio; release de escritorio en tag `desktop-v*`.
- Firma Authenticode pendiente de certificado institucional.

## Decisión de numeración (18/11/2026)

- El número de expediente es **único en todo el sistema**, no por unidad/año.
- La migración `0006_numero_expediente_unico.sql` crea el índice único global
  `expedientes_numero_global`; el alta y la importación rechazan u omiten duplicados.
- La prueba `numero_de_expediente_es_unico_globalmente` verifica la restricción.

## Rol CONSULTA y sincronización (18/11/2026)

- El registro del dispositivo ahora exige `sync:pull`, no `sync:push`: un usuario de consulta
  puede descargar la caché autorizada sin poder enviar operaciones.
- La migración `0010_consulta_sync_pull.sql` concede `sync:pull` al rol `CONSULTA`.
- El push de operaciones sigue exigiendo `sync:push`; la prueba
  `consulta_registra_dispositivo_y_descarga_pero_no_envia` cubre ambos casos.

## Módulo P.A. (18/11/2026)

- Tablas `pa_folios` y `pa_registros`; folio `PA-<año>-<consecutivo>` generado en transacción.
- Campos FECHA, CURP, NOMBRE, GÉNERO, MUNICIPIO, EDAD, OBSERVACIONES y campos adicionales JSONB.
- Permisos `pa:leer`, `pa:crear`, `pa:editar`, `pa:eliminar`; borrado lógico y auditoría.
- Filtros por fecha, folio, CURP, nombre, género, municipio, edad y campos adicionales.
- Constancia PDF generada al crear/editar y almacenada; descarga desde la app.
- Fuente Noto Sans incluida en `server/assets` con licencia OFL.

## Perfil Administrativo y DARFES (18/11/2026)

- Nuevo rol `ADMINISTRATIVO`; también se habilitó DARFES para `ADMINISTRADOR`.
- Tablas `darfes` y `darfe_documentos`; CRUD, búsqueda avanzada, campos adicionales y borrado lógico.
- Documentos de CURP, RFC, registro, identificación y estado de cuenta (máximo 8 MiB).
- Exportación `.xlsx` con los filtros activos y reportes por estatus, banco, mes y documentos.
- El perfil recibe `sync:pull` y `pedidos:leer` para que el escritorio sincronice sin poder enviar
  operaciones.

## DARFES: canastas, depósito y archivos arrastrables (18/11/2026)

- Migración `0013_darfes_campos_deposito.sql`: agrega `descripcion`, `monto`, `numero_cuenta`,
  `tipo` (`CANASTA`/`REEMBOLSO`), `grupo_canasta` e `item_canasta`; agrega `datos_extraidos` y
  `coincide` a `darfe_documentos` y permite el campo `DEPOSITO`.
- El número de DARFE sigue siendo único para reembolsos; las tres canastas comparten número y se
  distinguen por grupo e ítem, con índice único parcial.
- Al guardar `TIPO=CANASTA` se crean tres registros en una transacción, con fechas +1 mes y las
  descripciones `1ra canasta 3`, `2da canasta de 3` y `3ra canasta de 3`.
- El PDF de depósito se procesa con `pdf-extract` + `regex`; se comparan cuenta, monto y nombre
  contra lo capturado y se guarda `coincide` con las diferencias. La falta de coincidencia se
  informa pero no impide la carga.
- La interfaz agrega tipo, descripción, monto y número de cuenta; filtro por tipo; columnas nuevas
  en la tabla y exportación; los seis campos de archivo aceptan arrastrar y soltar.
- `AuthUser::puede` otorga acceso implícito al rol `ADMINISTRADOR` para todos los módulos.
- Pruebas: `cargo test --test darfes` → 3 pruebas (CRUD/documentos/depósito, canasta mensual y
  permisos); pruebas unitarias de extracción del PDF de depósito (coincidencia y diferencias).
  Suite completa del servidor: 89 pruebas sin fallos.
- Versión `0.1.6`: interpreta el **Reporte de Transferencia a Nacionales SPEI** (cuenta/CLABE del
  beneficiario, `Importe a Transferir` y `Nombre del Beneficiario`), ignorando la cuenta y el
  nombre del ordenante. Se validó contra un PDF real del banco y se agregaron dos pruebas con
  datos ficticios. El login oculta el campo Servidor y lo muestra con un icono en la esquina
  inferior derecha.
- Versión `0.1.7`: formulario DARFE al 78 % del ancho; número de expediente, número de registro,
  CURP y RFC en renglones completos; columna «Número de expediente» con registro, CURP y RFC en
  líneas separadas; selector de columnas visibles; orden por fecha de creación y semáforo de
  estatus (PENDIENTE rojo, INCOMPLETO ámbar, COMPLETO verde). La migración
  `0014_darfes_orden_creacion.sql` agrega el índice por `creado_en`.
- Versión `0.1.8`: formulario DARFE al 85 % del ancho y organizado en tarjetas (identificación,
  datos de pago, datos personales y contacto, documentos y campos adicionales); teléfono y correo;
  documento `ESCRITO_LIBRE`; columna «Número de cuenta»; Registro, CURP y RFC bajo el No. DARFE; la
  selección de columnas se guarda por usuario en el equipo. La migración
  `0015_darfes_contacto_escrito.sql` agrega teléfono, correo y el campo de escrito libre.
- Versión `0.1.9`: se retiran los textos «Estado de cuenta» e «Identificación» (se conservan los
  documentos adjuntos); el formulario genera el **Recibo de ayuda a víctimas** en PDF con el
  encabezado institucional. El folio inicia en 557, es consecutivo por año, reinicia cada año y se
  conserva en las reimpresiones. La migración `0016_darfe_folios.sql` crea `darfe_folios` y las
  columnas `folio_formato`/`folio_anio`.
- Versión `0.1.10`: el recibo usa el formato **F-554** con los datos del ítem (beneficiario, monto,
  expediente, detalle `1 DE 3` para canastas y fecha del DARFE), encabezado con CEEAVI y pie de
  página institucional. El formulario agrega el botón **Duplicar**, que abre un nuevo DARFE con los
  mismos datos y el número de DARFE en blanco.
- Versión `0.1.11`: el catálogo de tipo de apoyo agrega `APOYO PARA VIÁTICOS`, `MEDICAMENTO`,
  `OTRAS AYUDAS`, `VIATICOS`, `AYUDAS EN MATERIA DE SALUD` y
  `GASTOS DE TRASLADO, HOSPEDAJE (VIATICOS)`. El recibo usa las variables de la plantilla
  `plantilla_AYUDA.docx`: folio, año/mes actuales, tipo, beneficiario, monto y No. DARFE en el
  campo EXPEDIENTE. La migración `0017_darfe_tipos_apoyo.sql` amplía el catálogo, mantiene único el
  número para los tipos distintos de canasta y agrega `formato_fecha`.
- Versión `0.1.12`: en P.A. el campo «Municipio donde radica» es una lista con los **217 municipios
  de Puebla** en orden alfabético y la opción **Otros** al final; los registros antiguos con un
  municipio fuera de la lista conservan su valor al editar.
- Versión `0.1.13`: nuevo icono de la aplicación (carpeta con insignia de verificación); el recibo
  se descarga en **DOCX** usando la plantilla `plantilla_AYUDA.docx` y sustituyendo sus variables;
  el administrador puede editar el folio del recibo desde el formulario y es el único que ve el
  botón **Duplicar**. La migración `0018_darfes_permisos_admin.sql` crea los permisos
  `darfes:folio` y `darfes:duplicar`, exclusivos de `ADMINISTRADOR`.
- Versión `0.1.14`: interfaz adaptable. El menú lateral se convierte en un cajón con botón de
  menú por debajo de 1024 px; el encabezado, las barras de herramientas y los formularios ajustan
  sus columnas; las tablas tienen desplazamiento horizontal y ancho mínimo legible; el acceso y los
  modales reducen márgenes en pantallas pequeñas.
- Versión `0.1.15`: los documentos de DARFES se pueden **visualizar** dentro de la aplicación
  (PDF e imágenes) desde la tabla y el formulario, con opción de descargarlos. Se agregó el comando
  `ver_documento_darfe`, el visor modal y la política CSP para `blob:`.
- Versión `0.1.16`: el administrador puede generar un respaldo completo de PostgreSQL desde
  Administración. La API ejecuta `pg_dump --format=custom`, entrega un archivo `.dump` y registra
  `admin.backup`; la imagen incluye `postgresql-client-17`. La migración
  `0019_admin_backup.sql` crea el permiso `admin:backup`, exclusivo de `ADMINISTRADOR`.
- Versión `0.1.17`: **Mis custodias** incluye un buscador por número, descripción o estado, con
  normalización de acentos y paginación sobre los resultados filtrados.
- El `Dockerfile` de la API fija el builder en `rust:1.90-slim-bookworm` para que el binario enlace
  con la glibc de `debian:bookworm-slim` y evitar `GLIBC_2.39 not found`. La reconstrucción debe
  hacerse con `--pull --no-cache`.
- Versión `0.1.18`: el formulario de DARFES se organiza en pestañas (**Datos generales**,
  **Pago**, **Contacto**, **Documentos** y **Campos adicionales**) para mostrar una sección a la vez
  y evitar el desplazamiento vertical del formulario completo.
- Versión `0.1.19`: **Expedientes** agrega el botón **Exportar Excel** con los filtros activos,
  visible únicamente para el administrador mediante el permiso `expedientes:exportar`. La migración
  `0020_expedientes_exportar.sql` crea el permiso y lo concede solo a `ADMINISTRADOR`.
- Versión `0.1.20`: **Expedientes** usa una vista de altura completa: la tabla ocupa el espacio
  restante y se desplaza internamente, mientras los filtros avanzados quedan en una rejilla
  compacta. Al abrirlos ya no desplazan toda la página ni provocan el scroll general.
- Versión `0.1.21`: en **Expedientes** se puede editar la **descripción** desde el detalle del
  expediente, con el permiso `expedientes:administrar`. La edición incrementa la versión, registra
  un movimiento `EDICION`, queda en auditoría y emite un evento de sincronización con la nueva
  descripción.
- Versión `0.1.22`: el **Número de expediente** de DARFES se normaliza a 8 caracteres antes de la
  barra, rellenando con ceros (`2898/2026` → `00002898/2026`). Se aplica al guardar y al salir del
  campo; los números sin barra se conservan.
- Versión `0.1.23`: agrega el panel **Configuración** (solo administrador) para la API que consulta
  expedientes y para **Paperless-ngx**. La consulta por número de expediente llena nombre, correo y
  teléfono (usa `correo2`/`tel2` como respaldo) y CURP si la respuesta la incluye. En DARFES se puede
  importar un documento de Paperless por ID a cualquiera de sus campos. La migración
  `0021_integraciones.sql` crea la configuración, el permiso `admin:integraciones` y limita el
  acceso al `ADMINISTRADOR`.
- Versión `0.1.28`: **Auditoría de DARFES** exclusiva del `ADMINISTRADOR`. Cada edición conserva
  en la bitácora los valores anterior y nuevo de los campos modificados, con actor, fecha,
  dispositivo e IP. La migración `0022_auditoria_darfes.sql` agrega el permiso `darfes:auditoria`,
  lo limita al administrador y crea el índice por entidad y fecha. La fila de DARFES muestra una
  acción de auditoría que abre la línea de tiempo completa; CURP, RFC y número de cuenta se
  enmascaran en la vista.
- Versión `0.1.29`: el administrador puede **quitar el folio** del recibo desde el apartado de folio
  de DARFES. La API limpia folio, año y fecha del recibo, registra `darfes.folio.quitar` en la
  auditoría con los valores anteriores y conserva el consecutivo sin reutilizarlo; la siguiente
  descarga asigna un folio nuevo. La acción exige el rol `ADMINISTRADOR` además del permiso
  `darfes:folio`.
- Versión `0.1.30`: **Devoluciones** agrega un buscador por expediente, custodio u observaciones,
  con normalización de acentos y paginación sobre los resultados filtrados. En **DARFES**, el
  catálogo de tipo de apoyo agrega `GASTOS FUNERARIOS`; la migración
  `0023_darfe_tipo_gastos_funerarios.sql` amplía la restricción `darfes_tipo_check` y el servidor
  valida el nuevo tipo tanto en el alta como en la edición. El **formato descargado** (recibo DOCX)
  muestra el **número de expediente** en el campo `EXPEDIENTE` en lugar del número de DARFE; si el
  registro no tiene expediente capturado, conserva el número de DARFE para no dejar el campo vacío.
- Versión `0.1.31` (pendiente de publicar): **DARFES** permite al administrador leer el **PDF del
  depósito** para llenar el formulario con nombre del beneficiario, cuenta/CLABE/celular, RFC,
  banco destino, importe a transferir, fecha de aplicación y concepto de la transferencia. La API
  expone `POST /api/v1/darfes/deposito/leer` y `POST /api/v1/darfes/{id}/deposito/leer`, ambos
  exclusivos del rol `ADMINISTRADOR`; el parser del comprobante amplía `datos_extraidos` con RFC,
  banco, fecha y concepto. La tabla de DARFES agrega la columna **Folio**.
- Versión `0.1.27`: mejoras de accesibilidad y retroalimentación sin cambios en los flujos. Los
  modales cierran con `Escape`, enfocan el primer control, atrapan `Tab`/`Shift+Tab` y restauran el
  foco al cerrar. Las filas de **Pedidos**, **Almacén** y **Expedientes** se abren con `Enter` o
  `Espacio`. En DARFES, `Escape` cierra el menú de columnas y los filtros, y la tabla muestra
  “Buscando…” con `aria-busy`. **Inicio** distingue la carga de una lista vacía y se respeta la
  preferencia del sistema `prefers-reduced-motion`.
- Versión `0.1.26`: se extiende el lenguaje visual minimalista a todos los módulos. El menú lateral
  se agrupa en **General**, **Operación**, **Análisis** y **Sistema**, con iconos y sección activa.
  Se agregan componentes reutilizables de icono y botón de icono; las listas (expedientes, P.A.,
  custodias, pedidos, entregas, devoluciones, reportes y administración) usan barras de herramientas
  compactas, filtros plegables, acciones de fila con iconos accesibles y paginación integrada en la
  tarjeta. Los modales tienen encabezado y cierre compactos, y los botones de sincronización y
  conflictos son más discretos.
- Versión `0.1.25`: rediseño minimalista del área de la tabla de DARFES. Las vistas **Registros** y
  **Reportes** pasan a un control segmentado; la búsqueda, filtros, columnas y exportación se agrupan
  en una sola barra compacta con botones de icono accesibles, y las acciones de cada fila son iconos
  de editar y eliminar con etiquetas para lectores de pantalla. Los filtros avanzados se muestran en
  un panel plegable dentro de la misma tarjeta de la tabla.
- Versión `0.1.24`: el apartado **Configuración** queda restringido al rol `ADMINISTRADOR`, tanto en
  la interfaz como en los endpoints del servidor. Aunque otro rol reciba el permiso
  `admin:integraciones`, el servidor responde 403 y la opción no aparece en el menú.
- Instalador y manifiesto generados en `desktop/src-tauri/target/release/bundle/nsis/` e
  `infra/updates/`. **Pendiente**: publicar `0.1.29` en el VPS; el servidor responde por HTTPS y
  sigue sirviendo `0.1.17`, pero el puerto SSH `2702` presenta una clave de host distinta a la
  registrada, por lo que no se desplegó sin validarla.
- Versión `0.1.32` (en desarrollo): nuevo módulo **Documentos** para crear, editar, eliminar y
  consultar registros con título, descripción y archivo opcional (hasta 8 MiB), con descarga local y
  permisos `documentos:leer`, `documentos:crear`, `documentos:editar` y `documentos:eliminar`. La
  migración `0024_documentos.sql` crea la tabla y la configuración de la integración. La integración
  con **Microsoft To Do** (exclusiva de `ADMINISTRADOR` en **Configuración**) usa OAuth 2.0 con flujo
  de código de dispositivo y Microsoft Graph para crear, actualizar y eliminar tareas y adjuntar
  archivos; los documentos creados o editados se sincronizan automáticamente si la integración está
  activa y conectada, y `POST /api/v1/documentos/sincronizar` reintenta los pendientes o con error.
  Requiere una aplicación registrada en Microsoft Entra ID con permisos delegados
  `Tasks.ReadWrite`, `offline_access` y `User.Read`, y flujos de cliente público habilitados.

- Documentos offline (0.1.32): caché SQLite local (esquema v2), creación/edición/eliminación local con outbox CREAR_DOCUMENTO/ACTUALIZAR_DOCUMENTO/ELIMINAR_DOCUMENTO, snapshot/eventos globales y reconciliación al sincronizar; UI con respaldo local, banner sin conexión y estado pendiente de sincronizar.
- Integraciones (0.1.32): los errores de conexión de la API de expedientes y de Paperless-ngx incluyen la cadena de causas de `reqwest` (timeout, conexión rechazada, DNS, etc.) en la respuesta y en el log del servidor para facilitar el diagnóstico de red.
- NetBird (0.1.32): nueva tarjeta **NetBird (proxy de salida)** en Configuración (solo administrador) para registrar un proxy SOCKS5/HTTP ya existente en el servidor; migración `0025_netbird.sql` agrega la integración `NETBIRD`. Con la integración activa, la API usa el proxy para Paperless-ngx y la consulta de expedientes; `POST /api/v1/integraciones/netbird/probar` verifica la conexión contra la URL de Paperless-ngx. La URL valida esquemas `socks5`, `socks5h`, `http` y `https`, exige host y puerto, y rechaza credenciales incrustadas. Verificado con `cargo test --lib` (15 pruebas), `cargo check`, `npm run check` y `npm run build`. Las pruebas de integración `cargo test --test integraciones` no pudieron ejecutarse en este entorno por `PoolTimedOut`: no hay PostgreSQL escuchando en `127.0.0.1:5432`.
- Módulo FUD 100 % escritorio (0.1.34): el módulo **FUDs** (FUDs, Designaciones y Asesores) se ejecuta por completo en la aplicación Tauri sobre las tablas existentes del proyecto Filament (base `postgres`: `fuds`, `designaciones`, `asesores`, `documentos`, `users`), sin mezclarlas con las tablas operativas de almacén. El escritorio se conecta directamente a PostgreSQL mediante el comando Tauri `fud_peticion` con el mismo contrato de rutas `/api/v1/fuds...`, `/api/v1/asesores...`, `/api/v1/designaciones...` y `/api/v1/fud/configuracion` (`GET`, `PUT`, `POST .../probar`); el frontend usa `desktop/src/lib/fudApi.ts` para las llamadas FUD y conserva `api.ts` para el resto de la API del servidor. La configuración se captura en **Configuración → Base FUD** (host, puerto, base, usuario, contraseña, SSL, activación y prueba de conexión) y se guarda cifrada en el SQLite/SQLCipher local del equipo; la contraseña no se devuelve al cliente. El servidor/API ya no tiene módulo ni rutas FUD y `infra`/`FUD_DATABASE_URL` ya no se usa ni se necesita. Los permisos FUD (15 para ADMINISTRADOR) se crean con la migración `0026_fud_permisos.sql` y el login los entrega al escritorio. Incluye validación, paginación, bajas lógicas, generación de `unico`/`expediente`, documentos del FUD y auditoría. Panel Svelte `Fuds.svelte` en el menú **FUDs** con pestañas FUDs, Designaciones y Asesores. Verificado el 2026-12-20 con `cargo test --lib` en `desktop/src-tauri` (19 pruebas, incluidas 8 de FUD y la migración local v3), `cargo test --lib` en `server` (15 pruebas), `npm run check` (0 errores/0 advertencias) y `npm run build` en `desktop/`; queda pendiente prueba manual con datos reales y publicar la versión/despliegue.
- Módulo FUD offline en UI y documentación (0.1.34): el panel `desktop/src/lib/paneles/Fuds.svelte` consulta `GET /api/v1/fud/sincronizacion` y muestra un indicador accesible (`role="status"`, `aria-live="polite"`) con los estados **En línea**, **Sin conexión** (indica que se muestran datos locales y que las altas/ediciones se encolan), **Pendiente de sincronizar (N)**, **Conflicto de sincronización** / **Error de sincronización** (con el detalle textual de `ultimo_error`) y **Sin configurar**; incluye el botón **Sincronizar ahora** (`POST /api/v1/fud/sincronizar`) visible cuando hay pendientes, conflictos o falta de conexión, deshabilitado mientras sincroniza, que refresca el estado y recarga la pestaña activa. Las operaciones de FUDs, Designaciones, Asesores y documentos refrescan el estado; si tras guardar/eliminar quedan pendientes o el módulo está sin conexión, el aviso cambia a **Guardado localmente; pendiente de sincronizar**. Documentado en `README.md` y `docs/DESPLIEGUE.md`: caché local SQLite/SQLCipher (`fud_cache`), cola `fud_outbox`, mapa de ids temporales (`fud_id_map`) y estado `fud_sincronizacion`; lecturas offline de datos ya consultados, altas/ediciones/eliminaciones con ids temporales negativos pendientes, sincronización manual o al reintentar, conflictos que no se sobrescriben y sincronización limitada al usuario de la sesión actual (las pendientes de otro usuario esperan). Limitación documentada: sin autenticación contra la API del servidor no se puede iniciar sesión; el modo offline del FUD aplica con sesión iniciada y PostgreSQL FUD inalcanzable. Verificado en `desktop/` con `npm run check` (0 errores, 0 advertencias) y `npm run build`; las pruebas Rust de la capa offline (caché, outbox, ids temporales y conflictos) las reporta el cambio del backend en `desktop/src-tauri`.
- Módulo FUD: columnas configurables, carga de múltiples documentos y vista previa (0.1.34): las tablas de **FUDs**, **Designaciones** y **Asesores** de `desktop/src/lib/paneles/Fuds.svelte` agregan un botón **Columnas** con casillas accesibles por columna y **Mostrar todas**; la selección se persiste en `localStorage` (`custodia.fud.columnas.fuds`, `custodia.fud.columnas.designaciones` y `custodia.fud.columnas.asesores`) con al menos una columna de datos visible y la columna **Acciones** siempre fija. El modal de **Documentos** permite seleccionar varios archivos PDF o imagen (`application/pdf`, `image/png`, `image/jpeg`, `image/webp`, `image/gif`) de hasta 10 MiB cada uno, mostrar nombre, tamaño y MIME con opción de quitar o agregar más, y enviarlos por archivo a `POST /api/v1/fuds/{fud_id}/documentos` como `archivo_base64`, `archivo_mime` y `archivo_nombre` (más `file_path`, `nombre_doc` y comentario opcionales); el backend los guarda cifrados en el SQLite/SQLCipher local. La captura manual de `file_path` permanece como alternativa de metadatos cuando no se seleccionan archivos. Los documentos con archivo local muestran **Vista previa** (PDF en iframe o imagen en modal con nombre, MIME y tamaño) obtenida de `GET /api/v1/fuds/{fud_id}/documentos/{doc_id}/archivo`, con `URL.createObjectURL` revocado al cerrar o cambiar de archivo; los documentos antiguos sin archivo local indican **Sin archivo local** y no son previsualizables. La baja lógica de FUD queda exclusiva de `ADMINISTRADOR` (`app.esAdministrador()`) en tabla de escritorio y tarjetas móviles; designaciones, asesores y documentos conservan sus permisos. Documentado en `README.md` y `docs/DESPLIEGUE.md`. Verificado en `desktop/` con `npm run check` (0 errores, 0 advertencias) y `npm run build`; las pruebas Rust del soporte de archivos/eliminación las reporta el cambio del backend en `desktop/src-tauri`.
- Módulo FUD: filtros avanzados por pestaña en la UI (0.1.34): `desktop/src/lib/paneles/Fuds.svelte` agrega un botón **Filtros avanzados** con contador de activos (`aria-expanded`, `aria-controls`), un panel desplegable accesible bajo la barra de herramientas y un resumen de filtros activos con opción de limpiar. En **FUDs**: estatus, año (2000–2099), sexo de la víctima (`Hombre`/`Mujer`), tipo de víctima (`1`/`2`/`3`), municipio de hechos, delito, asesor actual, fecha desde/hasta, con documentos y con asesor. En **Designaciones**: estatus, asunto (`AA`/`RA`), asesor, fecha desde/hasta y enviado. En **Asesores**: estatus, sexo (`hombre`/`mujer`/`sin_definir`) y con designaciones activas. La UI valida en frontend `fecha_desde <= fecha_hasta` y el año numérico antes de aplicar, avisando con `app.avisar(..., 'error')` sin lanzar petición; **Aplicar filtros** (o Enter en el formulario) reinicia la página a 1, cierra el panel y recarga; **Limpiar filtros** solo limpia los filtros avanzados de la pestaña activa y conserva `buscar`; Escape y **Cerrar** ocultan el panel. Los filtros se persisten por pestaña en `localStorage` (`custodia.fud.filtros.fuds`, `custodia.fud.filtros.designaciones`, `custodia.fud.filtros.asesores`) con try/catch, se cargan al iniciar y se aplican en la primera consulta. La construcción de parámetros se centralizó en `construirParametrosFuds`, `construirParametrosDesignaciones` y `construirParametrosAsesores`, de modo que paginación, búsqueda, recargas tras guardar/eliminar/documentos y sincronización offline incluyen los filtros activos; los valores vacíos o `todos` no se envían y los booleanos se envían como `true`/`false`. Si hay filtros activos y no hay resultados se muestra «No hay resultados con los filtros seleccionados.» con botón **Limpiar filtros**, sin alterar el estado vacío previo. Documentado en `README.md` y `docs/DESPLIEGUE.md`. Verificado en `desktop/` con `npm run check` (0 errores, 0 advertencias) y `npm run build` (Vite build correcto); en este cambio de UI no se ejecutaron pruebas Rust.
- Módulo FUD: alta de documentos solo con archivos y vista previa robusta (0.1.34): en `desktop/src/lib/paneles/Fuds.svelte`, el formulario de alta de documentos ya no muestra ni envía `Nombre` ni `Ruta del archivo` (`name`/`file_path`): el usuario selecciona uno o varios archivos PDF o imagen (hasta 10 MiB cada uno, con lista, tamaños y opción de quitar/agregar más) y opcionalmente captura **Nombre del documento** (etiqueta) y **Comentario**; el nombre del archivo y la ruta local los genera el backend automáticamente al subir. Se eliminó el flujo metadata-only del frontend: sin archivos se muestra «Seleccione al menos un archivo para agregar.» con `app.avisar` sin llamar al backend, y el botón de envío se deshabilita sin archivos o mientras guarda (con texto de ayuda visible). En `cargarDocumentos` se normaliza `archivo_mime` a minúsculas y se calcula `previsualizable` como `previsualizable === true` o `tiene_archivo` con MIME permitido, de modo que el icono PDF sigue siendo clicable aunque el backend omita el flag; `verDocumento` conserva la validación de archivo local y acepta los cinco MIME permitidos. Documentado en `README.md` y `docs/DESPLIEGUE.md`. Verificado en `desktop/` con `npm run check` (0 errores, 0 advertencias) y `npm run build` (Vite build correcto); en este cambio de UI no se ejecutaron pruebas Rust.
- Módulo FUD: rango de edades en filtros y columna Edad (0.1.34): en `desktop/src/lib/paneles/Fuds.svelte`, la pestaña **FUDs** reemplaza el filtro **Estatus** por **Rango de edades** con dos campos numéricos etiquetados **Edad mínima** y **Edad máxima** (`type="number"`, 0–150, sufijo «años»); los parámetros `edad_min`/`edad_max` se envían a `/api/v1/fuds` (en línea y offline, paginación incluida) solo cuando tienen valor, se validan enteros 0–150 y que la edad mínima no supere la máxima (aviso de error sin consultar), se resumen en los chips activos («Edad: 18–60», «Edad: ≥18» o «Edad: ≤60») y los datos antiguos con `status` en `localStorage` se ignoran al normalizar; no se modifica el filtro Estatus ni la lógica de Designaciones/Asesores. La tabla de escritorio de FUDs agrega la columna configurable **Edad** (visible por defecto también con preferencias antiguas sin esa clave, incluida en **Mostrar todas** y en el panel **Columnas**) que muestra `edad_victima` como «N años» o «—», y las tarjetas móviles muestran el mismo dato. Documentado en `README.md` y `docs/DESPLIEGUE.md`. Verificado en `desktop/` con `npm run check` (0 errores, 0 advertencias) y `npm run build` (Vite build correcto); en este cambio de UI no se ejecutaron pruebas Rust.
- Módulo FUD: configuración de RustFS (S3) en Base FUD (0.1.34): `desktop/src/lib/paneles/Configuracion.svelte` amplía el tipo `ConfigFud` y el formulario de **Configuración → Base FUD** con una sección separada **RustFS (S3) para documentos**: casilla **Usar RustFS para documentos** (`s3_activo`), **Endpoint S3** (http/https), **Bucket**, **Access key**, **Secret key** (password, nunca se devuelve; placeholder «Secreto configurado; deje vacío para conservarlo» con insignia **Configurado** según `s3_secret_configurado`), **Región** (`us-east-1` por defecto) y casilla **Usar path-style** (activada por defecto). **Probar RustFS (S3)** envía `POST /api/v1/fud/configuracion/s3/probar` con `cuerpoFud()` (valores capturados sin guardar; el backend usa la secret key recibida o la guardada) y funciona aunque `s3_activo` sea falso; **Guardar cambios** envía todos los campos S3 por `PUT /api/v1/fud/configuracion`, omite `s3_secret_key` si el campo está vacío, limpia el secreto tras guardar y toma `s3_secret_configurado` de la respuesta. Validaciones ligeras en la UI al activar (endpoint http/https, bucket, access key y secret key nueva o ya configurada) con `app.avisar(..., 'error')`; la validación fuerte queda en el backend. La prueba PostgreSQL existente (**Probar conexión**) se conserva. El backend Tauri agrega la migración SQLite local v6 con las columnas S3 en `configuracion_fud`, guarda la secret key cifrada en SQLCipher y prueba S3 antes de persistir cuando `s3_activo=true`. Documentado en `README.md` y `docs/DESPLIEGUE.md`: con RustFS activo los documentos nuevos se suben al bucket y la vista previa puede leer documentos existentes en RustFS (p. ej. `uploads/...`), mientras los documentos locales previos siguen siendo compatibles. Verificación de UI: `npm run check` en `desktop/` (0 errores, 0 advertencias) y `npm run build` (Vite build correcto); las pruebas Rust del backend S3 las reporta el cambio correspondiente en `desktop/src-tauri`.
- Impresión del PDF oficial del FUD (0.1.34): `desktop/src/lib/paneles/Fuds.svelte` agrega el estado `imprimiendoFudId` y la función `imprimirFud(fila)`, que evita dobles clics mientras hay una generación en curso, llama a `POST /api/v1/fuds/{id}/pdf` mediante `fudApi` (`fud_peticion`) y muestra el aviso «PDF guardado en …» con la ruta devuelta (o «PDF del FUD generado» si no viene ruta); los errores se avisan con `app.avisar(String(error), 'error')` y el estado se limpia en `finally`. La acción **Imprimir FUD** usa `BotonIcono` con icono `pdf`, etiqueta accesible/tooltip «Imprimir FUD …», `disabled` global mientras imprime y animación `animate-pulse` en la fila en proceso; está visible solo con el permiso `fud:imprimir` (el `ADMINISTRADOR` lo tiene por bypass) y se añade tanto en la tabla de escritorio como en las tarjetas móviles de FUDs, sin alterar los permisos existentes de Documentos, Editar ni Desactivar (solo administrador). El backend (en implementación por otro agente) genera localmente `formulario_{id}.pdf` con la plantilla oficial y los 15 fondos incluidos en el binario, lo guarda en **Descargas** usando Microsoft Edge/Chromium local, sin internet ni Google Maps, y funciona en línea y offline con los datos locales; el permiso `fud:imprimir` se añade en la migración del servidor. Documentado en `README.md` y `docs/DESPLIEGUE.md`. Verificación de UI en `desktop/`: `npm run check` (0 errores, 0 advertencias) y `npm run build` (Vite 6.4.6, 145 módulos, compilación correcta); en este cambio de UI no se ejecutaron pruebas Rust.

- Revisión de despliegue (2026-12-23): rama `fud` con cambios locales sin commit/push; `main` y `origin/main` siguen en `99450a2`. `infra/docker-compose*.yml` y `.env.example` no requieren variables FUD; las migraciones `0026_fud_permisos.sql` y `0027_fud_imprimir.sql` se aplican al reconstruir y reiniciar la API. `infra/updates/latest.json` sigue en 0.1.32 y no existe instalador 0.1.34 publicado (solo hay 0.1.33 local en target); el workflow de release deja un artefacto descargable que debe copiarse al servidor. Validación: `npm test` 3/3, `cargo test --lib` 70 aprobadas y 1 ignorada (generación real con Edge), `npm run check` y `npm run build` correctos. En cada PC, el escritorio 0.1.34 requiere ruta a PostgreSQL FUD y RustFS (LAN/NetBird), configuración en Base FUD y Edge/Chromium para generar el PDF.

- NetBird opcional en despliegue (2026-12-23): `infra/.env.example` agrega `NB_SETUP_KEY` vacío; `infra/docker-compose.yml`, `docker-compose.portainer.yml` y `docker-compose.npm.yml` incluyen el servicio `netbird` con perfil `netbird` (imagen `netbirdio/netbird:latest`, netstack, SOCKS5 interno `netbird:1080`, volumen `netbird_data`, sin puertos publicados). `preparar-vps.sh` sincroniza `COMPOSE_PROFILES=netbird`, escribe `NB_SETUP_KEY` y `COMPOSE_PROFILES` en `portainer.env` solo si la key está definida, arranca con `--profile netbird` y retira el sidecar cuando se desactiva. Documentación actualizada con modos intranet vs NetBird, requisitos de PCs/ACLs y desactivación. Validado con `bash -n infra/preparar-vps.sh` y `git diff --check`; Docker no está disponible en este entorno local para validar el Compose.

- Correcciones de despliegue NetBird/TLS/PostgreSQL (2026-12-24): formaliza en la rama `fud` (sin commit/push) los ajustes aplicados en el VPS Alpine 3.25 en LXC sin `/dev/net/tun`. `infra/Caddyfile.interno-lan` (nuevo) usa bloque global `default_sni {$SITIO}`, sitio `{$SITIO}, {$IP_LAN}, {$IP_NETBIRD}` con `tls internal`, cabeceras de seguridad, `encode zstd gzip`, `reverse_proxy api:3000` con `health_uri /health` y log rotado, y documenta exportar la CA con `docker compose exec caddy cat /data/caddy/pki/authorities/local/root.crt > caddy-root.crt` y recrear Caddy al cambiar `CADDYFILE`, `SITIO` o las IPs. `infra/.env.example` documenta la variante `Caddyfile.interno-lan` (requiere `IP_LAN` e `IP_NETBIRD`), agrega `IP_LAN`/`IP_NETBIRD` comentadas, aclara que el aviso de recrear Caddy aplica también a las IPs y describe el sidecar NetBird en red host con netstack y forwarding local (SOCKS en `127.0.0.1:1080`). `infra/preparar-vps.sh` copia `IP_LAN` e `IP_NETBIRD` a `portainer.env` cuando tienen valor, actualiza el mensaje de NetBird activo al modo de ingreso en LXC y agrega a los diagnósticos la referencia a `./sincronizar-password-db.sh`; no invoca el script automáticamente para no ejecutar `ALTER ROLE` sin confirmar el estado real de PostgreSQL. `infra/sincronizar-password-db.sh` (nuevo) lee `POSTGRES_USER`, `POSTGRES_PASSWORD` y `POSTGRES_DB` de `infra/.env` sin ejecutarlo (limpiando `\r`), verifica que el servicio `postgres` esté corriendo, ejecuta `ALTER ROLE ... WITH PASSWORD` por STDIN con `psql -U <usuario> -d <base> -v ON_ERROR_STOP=1 -q` escapando comillas dobles y simples, no imprime la contraseña ni el SQL y pide recrear la API; no toca esquema ni migraciones. `.gitignore` agrega `*.bak*`, `infra/caddy-root.crt` e `infra/raiz-interna.crt` (los `.env`, `infra/certs/*`, `infra/updates/*` ya estaban); `infra/docker-compose.yml.bak-20261224` no existe en este checkout. `docs/DESPLIEGUE.md` actualiza NetBird (requisitos de red host, netstack y forwarding local, síntoma `connection was refused`, proxy SOCKS solo en loopback y aclaración de que la API en bridge no debe usar `socks5h://netbird:1080`), agrega «NetBird como ingreso a la API en LXC sin TUN», «TLS con CA interna de Caddy (LAN + NetBird: `Caddyfile.interno-lan`)» y el procedimiento «Contraseña de PostgreSQL desincronizada»; `docs/OPERACION.md` actualiza la rotación de `POSTGRES_PASSWORD`. Validaciones ejecutadas en este entorno Windows: `bash -n infra/preparar-vps.sh` (exit 0), `bash -n infra/sincronizar-password-db.sh` (exit 0), `git diff --check` (exit 0) y parseo YAML de `infra/docker-compose.yml`, `infra/docker-compose.portainer.yml` e `infra/docker-compose.npm.yml` con PyYAML 6.0.2 (`YAML OK`); prueba local del script con un `docker` simulado que confirmó el SQL `ALTER ROLE "expedientes" WITH PASSWORD 'Clave''Con"Comilla\2026';` y que la contraseña no aparece en argv ni en la salida. No hay Docker, `caddy` ni `shellcheck` instalados localmente, y no hay acceso al VPS: quedan pendientes `docker compose config`, validación de sintaxis de Caddy, `docker exec expedientes-netbird-1 netbird status`, `curl -sk https://<IP NetBird>/health` y `curl -sk https://<IP LAN>/health` (esperado 200) y `ss -tlnp | grep ':1080'` (solo `127.0.0.1:1080`), además de `./sincronizar-password-db.sh` real contra el contenedor PostgreSQL. El bit ejecutable de `infra/sincronizar-password-db.sh` quedó registrado en el índice de Git con modo `100755` mediante `git update-index --chmod=+x` (el archivo quedó agregado al índice, sin commit; en NTFS `core.filemode=false`).

- Pestaña Registro en módulo FUD (2026-12-24): `desktop/src/lib/paneles/Fuds.svelte` agrega la pestaña **Registro** (permisos `registros:leer`, `registros:crear`, `registros:editar`, `registros:eliminar`, creados en `server/migrations/0028_registros_permisos.sql` para `ADMINISTRADOR`) con búsqueda, filtros persistidos (`custodia.fud.filtros.registros`: con/sin registro, año, tipo de víctima y sexo), columnas configurables (`custodia.fud.columnas.registros`), tabla/tarjetas y modal de alta/edición con secciones Solicitante, Víctima, Autoridad, Grupos vulnerables y Registro; al editar muestra Seguimiento, enlace **Abrir FUD** y **Ver documentos** del FUD. `desktop/src-tauri/src/fud.rs` agrega el contrato `/api/v1/registros` y `/api/v1/registros/{id_db}` (listado, detalle con `seguimientos`, alta, actualización y baja) contra la tabla existente `BD_` verificada al vuelo, con validación de obligatorios/tipos, sincronización `tipodevictima`/`tipvictima`, `id`, `AnioExpediente` y `CONTROLR` solo editables por administrador, auditoría, caché local y outbox offline (`entidad=registro`, `id_db` como id local/oficial sin sobrescribir el `id` de negocio) y remapeo de ids temporales. No se portaron del módulo Filament: envío Acumulativo RENAVI, acción «Generar Registro» (Memo/Oficio), plantillas Word, exportación y gráficos del resumen. Verificado en `desktop/src-tauri` con `cargo test --lib fud::pruebas::` (58 aprobadas, 1 ignorada, 0 fallidas; 15 filtradas) y en `desktop/` con `npm run check` (0 errores, 0 advertencias) y `npm run build` (145 módulos, Vite 6.4.6); pendiente prueba manual contra una base FUD real y aplicar la migración 0028.
- Revisión del módulo FUD (2026-12-24): `Fuds.svelte` invalida la solicitud de detalle en curso al abrir un registro nuevo o cerrar el modal (evita aplicar una respuesta tardía o mostrar un error tras cancelar), valida en el formulario que `EDAD` esté entre 0 y 150 años y muestra «—» cuando `REGISTRO` es 0 y sin `/` cuando `DREGISTRO` está vacío. `fud.rs` valida el mismo rango de edad en `preparar_datos_registro`, rechaza un `tipvictima` no reconocido que dejaría el campo inconsistente con `tipodevictima`, y registra en stderr el error si falla la consulta de `seguimientos` en `detalle_registro` en lugar de devolver `[]` en silencio. Verificado con `cargo test --lib fud::pruebas::` (58 aprobadas, 1 ignorada, 0 fallidas), `npm run check` (0 errores, 0 advertencias), `npm run build` (145 módulos) y `git diff --check`.
- Restauración desde archivo `.dump` en escritorio (2026-12-23): `desktop/src-tauri/src/lib.rs` agrega el comando Tauri `restaurar_base_datos(archivo_base64, nombre)` registrado en `generate_handler`; decodifica base64 estándar (tolera prefijo data URL), rechaza vacío o más de 512 MiB antes de enviar, obtiene base y token de la sesión, envía `POST /api/v1/admin/restaurar` con `Authorization: Bearer`, `Content-Type: application/octet-stream` y timeout de 30 minutos, renueva la sesión y reintenta una vez ante 401, devuelve el JSON de éxito y en error conserva el estado HTTP con `error.message` del servidor (sin exponer el contenido). `desktop/src/lib/paneles/Admin.svelte` agrega la tarjeta **Restaurar base de datos** (permiso `admin:backup`) con selector de archivo `.dump` etiquetado y accesible, validación de tamaño 0–512 MiB y cabecera `PGDMP`, nombre/tamaño/fecha de selección, botón **Quitar**, modal de confirmación con resumen y texto obligatorio `RESTAURAR`, estado «Restaurando base de datos… esto puede tardar varios minutos; no cierre la aplicación», bloqueo de dobles envíos y de cierre durante la operación, `FileReader` a base64 mediante `invoke('restaurar_base_datos', { archivoBase64, nombre })`, aviso de éxito con indicación de reiniciar sesión (sin cierre automático) y error con `role="alert"` conservando el archivo para reintentar. La tarjeta advierte que reemplaza toda la base operativa y que no incluye la base FUD externa ni RustFS. Documentado en `README.md`, `docs/DESPLIEGUE.md` y `docs/OPERACION.md` (procedimiento UI y alternativa `restore/restore.sh`). Validado en `desktop/`: `npm run check` (0 errores, 0 advertencias), `npm run build` (Vite 6.4.6, 145 módulos, compilación correcta); en `desktop/src-tauri`: `cargo check` correcto y `cargo test --lib` (70 aprobadas, 1 ignorada). El endpoint `POST /api/v1/admin/restaurar` y su prueba de integración corresponden al cambio del servidor de otro agente; no se ejecutó restauración real contra el VPS en este entorno.

- UI/UX del modal de Documentos FUD (2026-12-24): `desktop/src/lib/paneles/Fuds.svelte` rediseña el modal de documentos del FUD: resumen con Único, Folio FUD, total de documentos y cuántos tienen archivo; encabezado de lista con contador y botón de actualizar; conserva la lista al fallar una recarga; alerta de acciones (eliminar) separada del formulario para que sea visible sin permiso de creación; tarjetas con estado visible (Archivo disponible / No previsualizable / Sin archivo local), tamaño, tipo legible, comentario y botón explícito **Vista previa** además de eliminar. El formulario **Agregar documentos** usa zona de arrastrar y soltar accesible (resaltado al arrastrar, clic/teclado), lista de archivos con icono por tipo, tamaño total, quitar individual y **Quitar todos**, validación previa existente (PDF/PNG/JPG/WEBP/GIF, 10 MiB, vacíos y duplicados), nombre y comentario con contadores y límites (150/500), barra de progreso con `role="progressbar"` y bloqueo de cierre mientras sube. `Icono.svelte` agrega iconos `imagen` y `subir`; la vista previa muestra el tipo legible. Verificado en `desktop/`: `npm run check` (0 errores, 0 advertencias), `npm run build` correcto y `npm test` 3/3; no se probó visualmente la app Tauri en ejecución.

- Mejoras de interfaz FUD, datos JSON y renombrado (2026-12-24): el formulario de alta/edición de FUD ya no se muestra en modal sino como vista inline dentro del panel, con navegación por secciones y pie fijo; se agregaron secciones estructuradas para Daño médico, físico, psicológico, sexual, económico, patrimonial y otro, además de Agresor, Grupos, Familia, Redes de contexto, Contexto y Plan individual, manteniendo sincronizado el editor JSON avanzado y preservando claves heredadas (`opc1..opc10`, `items` migrado a `RedesDeApoyo`, `Servicio`/`Identificacion`). La aplicación se renombró a **CONTROL CradSystem** (productName, título de ventana/HTML, encabezados, documentación y script de publicación; se conservó el identificador y el servicio de keyring para no perder las llaves SQLCipher existentes) y el título visible del sidebar/login se redujo. Se aplicó pulido visual y de accesibilidad en DARFE y paneles (estados de carga/vacío, `aria-busy`, botones ocupados, validaciones, foco visible, normalización a mayúsculas en DARFE, limpieza de Inicio/Reportes y eliminación de rama muerta de Documentos en Shell). Verificado en `desktop/`: `npm run check` (0 errores, 0 advertencias), `npm run build` 144 módulos, `npm test` 3/3 y `cargo test --lib fud::pruebas::` 58 passed/1 ignored; `git diff --check` solo avisos CRLF. Pendiente probar contra PostgreSQL FUD real, aplicar migración 0028 y probar instalador/actualizador.
- Selector de ubicación al guardar documentos y modales persistentes (0.1.37, 2026-12-29): `desktop/src-tauri/src/lib.rs` reemplaza la escritura directa en Descargas por un diálogo nativo de Windows (`GetSaveFileNameW`, `windows-sys`) para todos los documentos generados (PDF del FUD, exportaciones de designaciones/registros/DARFES/expedientes, recibos, designaciones Word, formatos de registro, constancias P.A., documentos y respaldo); si se cancela devuelve ruta vacía y `fud.rs` omite auditoría y actualización de `NameFile`, mientras las vistas omiten el aviso. `desktop/src/lib/Modal.svelte` desactiva el cierre con Escape y clic fuera (`closeOnEscape={false}`, `closeOnOutsideClick={false}`) y se elimina `cerrarFondo`, de modo que solo la cruz (botón Cerrar) o las acciones explícitas cierran los modales. Versión 0.1.37 en `package.json`, `Cargo.toml` y `tauri.conf.json`; `windows-sys` agregado solo para Windows; instalador NSIS firmado y manifiesto generados en `infra/updates`. Verificado en `desktop/`: `npm run check` (0 errores, 0 advertencias), `npm test` (3/3), `cargo test --lib` (88 aprobadas, 1 ignorada), `npm run tauri build` (exit 0) y arranque del ejecutable release.
- Corrección de conflicto FUD por longitud de campos (0.1.38, 2026-12-29): los errores PostgreSQL `value too long for type character varying(150)` al crear/actualizar FUD (incluida la creación desde designación y la sincronización de outbox) dejaban el estado **Conflicto de sincronización**. Se agregó validación de longitudes en `Fuds.svelte` antes de guardar y truncamiento defensivo en `fud.rs` (`FUD_LIMITES` / `truncar_textos_fud`) para crear, actualizar, duplicar, crear desde designación y operaciones offline/sync; `error_datos` ahora conserva el detalle de PostgreSQL. Verificado con `npm run check` (0 errores, 0 advertencias), `cargo test --lib` (89 aprobadas, 1 ignorada) y `npm run tauri build` 0.1.38 (exit 0); instalador y `latest.json` generados en `infra/updates`.
- Designaciones RA con expediente nuevo o existente (0.1.39, 2026-12-29): en `Fuds.svelte`, al crear una designación con asunto `RA` el formulario pregunta **¿Se creará un nuevo expediente?**; si elige **No**, muestra **Número de expediente** y lo envía como `numero_expediente`. En `fud.rs`, `crear_designacion` y `crear_designacion_offline` resuelven el número contra `fuds.unico` (o `expediente` numérico si es único, o formato `NNNN/AAAA`), vinculan la designación al FUD existente y completan víctima/carpeta desde el expediente si faltaban; si elige crear nuevo se conserva el flujo previo. Verificado con `npm run check` (0 errores), `cargo test --lib` (90 aprobadas, 1 ignorada) y `npm run tauri build` 0.1.39 (exit 0); instalador y `latest.json` en `infra/updates`.
- Columna Registro en FUDs corregida (0.1.40, 2026-12-29): la subconsulta de `FUD_SELECT`/`detalle_fud` enlazaba `BD_.FolioFUD = f.unico` incluso cuando `f.unico` estaba vacío, y el `ORDER BY (b.id = f.id) DESC` colocaba primero los `NULL` de `BD_.id`; eso hacía que 9,567 FUDs sin único mostraran `—` o un registro ajeno. Ahora se prioriza `b.id = f.id` con `CASE`, se compara `FolioFUD` solo si `unico` no está vacío y `enriquecer_fud_offline` aplica la misma regla. Verificado en PostgreSQL remoto (FUD 1 y 104 muestran sus registros 5/2021 y 1/2021) y en `desktop/`: `npm run check` 0 errores, `cargo test --lib` 91 aprobadas/1 ignorada y `npm run tauri build` 0.1.40 (exit 0); instalador y `latest.json` generados.
- Registro FUD por ID FUD exacto (0.1.41, 2026-12-29): `FUD_SELECT`, `detalle_fud` y `enriquecer_fud_offline` enlazan la columna Registro únicamente con `BD_.id = fuds.id` (se eliminó el respaldo por `FolioFUD`/`unico`). Verificado con `npm run check` 0 errores, `cargo test --lib` 91 aprobadas/1 ignorada y build 0.1.41 exitoso; instalador y `latest.json` generados.
- Recibo de Historial de ayudas con datos reales (0.1.42, 2026-12-29): la plantilla `desktop/src-tauri/assets/plantillas/recibo.docx` conservaba valores de muestra fijos (`DERECHOS SEXUALES Y REPRODUCTIVOS`, `ILE`, `JULIO GASPAR HORTA`, `CA IZM`, `0:00`, `1`) y la generación solo sustituía `ambito` y `fecha`, por lo que un recibo de tipo `MENTAL`/`Psicológico` salía con el formato y datos de otro trámite. Se reemplazaron los campos de ambas copias por marcadores (`tipo`, `ambito`, `victima`, `expediente`, `lugar`, `hora`, `fecha`, `descripcion`, `receptor`, `parentesco`, `folio`, `costo`) y `generar_recibo_histo_ayuda` ahora consulta `histo_ayudas` con `LEFT JOIN fuds` para llenarlos con los datos reales (víctima, persona que recibe, expediente, folio, lugar, hora, descripción y monto con letra). Verificado con `npm run check` (0 errores), `cargo test --lib` (92 aprobadas, 1 ignorada) y `npm run tauri build` 0.1.42 (exit 0); instalador y `latest.json` generados.
- Acceso exclusivo de Administrativo a DARFES (0.1.43, 2026-12-29): la migración `server/migrations/0031_administrativo_solo_darfes.sql` retira del rol `ADMINISTRATIVO` todos los permisos ajenos a `darfes:*` (incluidos `pedidos:leer`, `sync:pull` y `documentos:*`). El servidor (`server/src/auth/extractor.rs`, `server/src/api/auth.rs`) filtra los permisos de ese perfil a `darfes:*` en el login y en `AuthUser`, y `AuthUser::puede` rechaza cualquier permiso fuera de DARFES aunque se conceda por error; el rol `ADMINISTRADOR` conserva acceso total. El escritorio (`desktop/src/lib/estado.svelte.ts`, `Shell.svelte`, `AppSidebar.svelte`, `App.svelte` y `desktop/src-tauri/src/lib.rs`) inicia en DARFES, muestra solo ese módulo, oculta la sincronización operativa y omite el registro de dispositivo/sincronización del perfil Administrativo. Se agregó la prueba de integración `administrativo_solo_accede_a_darfes` en `server/tests/auth_rbac.rs`. Verificado con `cargo check` y `cargo test --lib` en `server` (18 aprobadas), `npm run check` 0 errores/0 advertencias, `npm test` 3/3, `cargo test --lib` en `desktop/src-tauri` (92 aprobadas, 1 ignorada), `npm run tauri build` 0.1.43 (exit 0), instalador y `latest.json` generados y arranque del ejecutable release. La prueba de integración no pudo ejecutarse en este entorno por ausencia de PostgreSQL local de pruebas (`PoolTimedOut`). Pendiente aplicar la migración 0031 al desplegar el servidor y copiar `infra/updates` al VPS.
- Roles del módulo FUDs por pestaña (0.1.44, 2026-12-30): la migración `0032_roles_fuds_pestanas.sql` crea el rol `DAJ` con permisos `designaciones:*` y `asesores:*`, deja al rol `FUDS` solo con permisos `fud:*`/`fud_documentos:*` y al rol `REGISTRO` solo con `registros:leer/crear/editar` y `fud:leer` (para abrir el FUD vinculado). En `desktop/src/lib/paneles/Fuds.svelte` las pestañas visibles se calculan por rol (FUDS → FUDs; REGISTRO → Registro; DAJ → Designaciones y Asesores; ADMINISTRADOR → todas), con pestaña inicial y carga acorde al rol. `estado.svelte.ts`, `AppSidebar.svelte`, `Shell.svelte`, `Inicio.svelte` y `App.svelte` muestran el módulo FUDs a los roles del módulo, ocultan el resto de módulos para usuarios solo-FUDs y omiten la sincronización operativa cuando no aplica; `desktop/src-tauri/src/lib.rs` omite el registro de dispositivo para esos perfiles. `server/tests/auth_rbac.rs` agrega la prueba de permisos de FUDS, REGISTRO y DAJ. Verificado con `npm run check` (0 errores/0 advertencias), `npm test` (3/3), `cargo test --lib` (92 aprobadas, 1 ignorada), `cargo check` y `cargo test --lib` en servidor (18 aprobadas), compilación de `auth_rbac` y `npm run tauri build` 0.1.44 (exit 0); instalador y `infra/updates/latest.json` generados. La prueba de integración `auth_rbac` no se ejecutó por falta de PostgreSQL local de pruebas; queda pendiente aplicar la migración 0032 al servidor y copiar `infra/updates` al VPS.
- Rol AYUDAS para Historial De Ayudas (0.1.45, 2026-12-30): la migración `0033_rol_ayudas.sql` crea el rol `AYUDAS` con permisos `fud:leer`, `fud:crear`, `fud:editar` y `fud:eliminar` para operar la pestaña **Historial De Ayudas** del módulo FUDs. En `Fuds.svelte`, `estado.svelte.ts` y `desktop/src-tauri/src/lib.rs` se agrega `AYUDAS` a los roles del módulo, con pestaña inicial Historial De Ayudas, sin acceso a FUDs, Designaciones, Asesores ni Registro; `ADMINISTRADOR` conserva todas las pestañas. `server/tests/auth_rbac.rs` valida los permisos del nuevo rol. Verificado con `npm run check` (0 errores/0 advertencias), `npm test` (3/3), `cargo test --lib` (92 aprobadas, 1 ignorada), `cargo check` y `cargo test --lib` en servidor (18 aprobadas), compilación de `auth_rbac` y `npm run tauri build` 0.1.45 (exit 0); instalador y `infra/updates/latest.json` generados. La prueba de integración `auth_rbac` no se ejecutó por falta de PostgreSQL local de pruebas; queda pendiente aplicar la migración 0033 al servidor y copiar `infra/updates` al VPS.
- Designaciones FUD: destinatario, Fecha del Oficio y orden de campos (0.1.46, 2026-12-30): en `desktop/src/lib/paneles/Fuds.svelte` se movió **Fecha de recepción SAJ** antes de **Registro de oficialía**, se agregó el campo de texto **Fecha del Oficio** antes de **No. de oficio de autoridad** y se guarda/edita en la columna `fecha_oficio` de `designaciones`. En `desktop/src-tauri/src/fud.rs` se agrega `fecha_oficio` a `DESIGNACION_CREATE`/`DESIGNACION_UPDATE`, se asegura la columna `fecha_oficio TEXT` al conectar a la base FUD y `generar_word_designacion` usa `inst_dirige` como destinatario (`${mp}`) y `fecha_oficio` como `${fechadeloficio}` con respaldo a la fecha calculada anterior. La columna se aplicó a la base FUD remota con `ALTER TABLE designaciones ADD COLUMN IF NOT EXISTS fecha_oficio TEXT`. Verificado con `npm run check` (0 errores/0 advertencias), `npm test` (3/3), `cargo test --lib` en `desktop/src-tauri` (92 aprobadas, 1 ignorada), `npm run tauri build` 0.1.46 (exit 0), arranque del ejecutable release e instalador/manifiesto `infra/updates/latest.json` generados.
- Filtros por columna en Registro FUD (0.1.47, 2026-12-30): en `desktop/src/lib/paneles/Fuds.svelte` cada columna visible de la tabla **Registro** agrega un campo de filtro de texto (contiene, sin distinguir acentos ni mayúsculas) en una segunda fila del encabezado; los filtros se guardan por equipo en `custodia.fud.filtros.registros.columnas`, se combinan con los filtros avanzados y la búsqueda, se resumen en los chips activos, se limpian con **Limpiar filtros** y se aplican al listado, la paginación y la exportación. En `desktop/src-tauri/src/fud.rs`, `FiltroRegistros` agrega `columnas` (parámetros `col_<columna>` con lista blanca de las 23 columnas), se traducen a condiciones SQL parametrizadas (`registro` formateado y `tipodevictima` como etiqueta) y se aplican también en `listar_registros_offline`; pruebas unitarias nuevas de parseo y filtros offline. Verificado con `npm run check` (0 errores/0 advertencias), `npm test` (3/3), `cargo test --lib` en `desktop/src-tauri` (93 aprobadas, 1 ignorada) y consultas de las expresiones SQL contra la base FUD remota; `npm run tauri build` 0.1.47 (exit 0), arranque del ejecutable release e instalador/manifiesto `infra/updates/latest.json` generados.
- Inicio de sesión con roles sin sincronización operativa (0.1.48, 2026-12-30): al iniciar sesión con un usuario cuyos roles no tienen `sync:pull` (por ejemplo `REGISTRO`, `FUDS`, `DAJ`, `AYUDAS` o un rol sin permisos de sincronización) el escritorio intentaba registrar el dispositivo y sincronizar, y el servidor respondía 403 `SIN_PERMISO` («La operación requiere el permiso sync:pull»). `desktop/src-tauri/src/lib.rs` ahora solo registra el dispositivo si el usuario tiene `sync:pull` o es `ADMINISTRADOR`, omite ese registro en roles solo-FUDs y tolera un 403 al registrarlo; `desktop/src/lib/estado.svelte.ts`, `App.svelte` y `Shell.svelte` usan `usaSincronizacionOperativa()` para omitir y ocultar la sincronización operativa cuando el usuario no tiene `sync:pull`. Prueba unitaria `pruebas_login::omite_sincronizacion_sin_permiso_o_en_perfiles_solo_fuds`. Verificado con `npm run check` (0 errores/0 advertencias), `npm test` (3/3), `cargo test --lib` en `desktop/src-tauri` (94 aprobadas, 1 ignorada), `npm run tauri build` 0.1.48 (exit 0), arranque del ejecutable release e instalador/manifiesto `infra/updates/latest.json` generados.
- Registro de oficialía en Designaciones FUD enlazado a Paperless-ngx (0.1.49, 2026-12-31): en `desktop/src/lib/paneles/Fuds.svelte` se agrega la columna configurable **Registro de oficialía** (y su dato en tarjetas móviles); el valor se muestra como enlace que arma el título `reg <valor>` y solicita `GET /api/v1/integraciones/paperless/documento?titulo=...` a la API, mostrando el documento en el modal de vista previa existente (PDF o imagen). En `server/src/api/integraciones.rs` el nuevo endpoint requiere `designaciones:leer`, usa la configuración activa de Paperless-ngx con el proxy NetBird, busca por título (`title__icontains`), selecciona la coincidencia exacta (o el único resultado) y devuelve el preview (con respaldo a descarga) en base64 con límite de 25 MiB; ruta registrada en `server/src/api/mod.rs` y prueba unitaria `selecciona_el_documento_de_paperless_por_titulo`. Verificado con `cargo test --lib` en `server` (19 aprobadas), `npm run check` (0 errores/0 advertencias), `npm test` (3/3), `cargo test --lib` en `desktop/src-tauri` (94 aprobadas, 1 ignorada), `npm run tauri build` 0.1.49 (exit 0), arranque del ejecutable release e instalador/manifiesto `infra/updates/latest.json` generados. Requiere reconstruir/reiniciar la API para exponer el nuevo endpoint y copiar `infra/updates` al VPS.
- Título de búsqueda en Paperless-ngx en minúscula para Registro de oficialía (0.1.50, 2026-12-31): en `Fuds.svelte` el enlace de **Registro de oficialía** ahora arma el título `reg <valor>` (con `reg` en minúscula) en lugar de `Reg <valor>`; la búsqueda del servidor ya es insensible a mayúsculas. Verificado con `npm run check` (0 errores/0 advertencias) y `npm run tauri build` 0.1.50 (exit 0); instalador y `infra/updates/latest.json` generados.
- UI del formulario de Designaciones y destinatario en el formato (0.1.51, 2026-12-31): en `desktop/src/lib/paneles/Fuds.svelte` el modal de alta/edición se amplía al 72 %, organiza los campos en tres tarjetas numeradas (**Expediente y asesor**, **Oficios, recepción y destinatario**, **Partes y seguimiento**) con rejillas, ayudas visuales y pie fijo; se aclara que **Instancia que dirige** se imprime como destinatario y **Fecha del Oficio** en el texto del formato, conservando el orden **Fecha de recepción SAJ** antes de **Registro de oficialía** y **Fecha del Oficio** antes de **No. de oficio de autoridad**. En `desktop/src-tauri/src/fud.rs` se extrajo `encabezado_designacion` para resolver destinatario (`inst_dirige` con respaldo a juez/MP) y fecha del oficio, con prueba unitaria nueva; `cargo test --lib` 95 aprobadas, 1 ignorada. Verificado con `npm run check` (0 errores/0 advertencias), `npm run tauri build` 0.1.51 (exit 0), arranque del ejecutable release e instalador/manifiesto `infra/updates/latest.json` generados. Rama `main` de GitHub queda sincronizada con `shadcn`.
- FUDs: municipio de hechos y enlace en Único (0.1.52, 2026-12-31): en `desktop/src/lib/paneles/Fuds.svelte`, el campo `municipio_hechos` del apartado **Hechos** ahora es una lista desplegable con los 217 municipios de Puebla (`municipiosPuebla.ts`) y la opción **Otro**, conservando valores antiguos que no coincidan; en la tabla de FUDs el valor de la columna **Único** es un enlace que abre el formulario del FUD (también en la tarjeta móvil). Verificado con `npm run check` (0 errores/0 advertencias), `npm run tauri build` 0.1.52 (exit 0), arranque del ejecutable release e instalador/manifiesto `infra/updates/latest.json` generados; rama `main` sincronizada con `shadcn`.
- Registro FUD: documentos del FUD en línea (0.1.53, 2026-12-31): en `desktop/src/lib/paneles/Fuds.svelte`, la sección **Documentos** del formulario de Registro ya no redirige al modal de documentos del FUD: al abrirla consulta `GET /api/v1/fuds/{id}/documentos` y muestra el listado en línea (título, archivo, comentario, fecha, tamaño, tipo y estado de archivo), con estados de carga, error con reintento, vacío, contador y botón para actualizar. Verificado con `npm run check` (0 errores/0 advertencias), `npm run tauri build` 0.1.53 (exit 0), arranque del ejecutable release e instalador/manifiesto `infra/updates/latest.json` generados; rama `main` sincronizada con `shadcn`.
