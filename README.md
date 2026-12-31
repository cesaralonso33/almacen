# CONTROL CradSystem

Sistema para solicitud, entrega, devolución y cadena de custodia de expedientes jurídicos físicos.
Estado actual: **funcional, con autenticación, RBAC, operación offline e interfaz de escritorio**.
La API autentica con Argon2id + JWT, aplica permisos por rol, registra auditoría y ejecuta el ciclo
de pedidos y custodia. La aplicación de escritorio consume la API y mantiene caché local.

## Requisitos

- Rust estable (probado con 1.90)
- Node.js 20+ y npm
- PostgreSQL 14+ (probado con 14.5 local)
- Dependencias de Tauri 2 para el sistema operativo

## Base de datos y API

Con Docker Compose (recomendado para desarrollo):

```bash
cd infra
cp .env.example .env      # ajustar POSTGRES_PASSWORD y JWT_SECRET
docker compose up -d
export DATABASE_URL='postgres://expedientes:cambie_esta_clave_de_desarrollo@localhost:5432/expedientes'
```

O con un PostgreSQL local:

```bash
createdb expedientes
export DATABASE_URL='postgres://usuario:clave@localhost:5432/expedientes'
```

Iniciar la API (las migraciones se aplican al arrancar):

```bash
cd server
export JWT_SECRET='un_secreto_aleatorio_de_al_menos_32_caracteres'
cargo run                      # escucha en http://localhost:3000
cargo run --bin seed_demo      # opcional: cuentas y expedientes de demostración
```

Variables reconocidas: `DATABASE_URL`, `JWT_SECRET` (obligatorias), `ACCESS_TTL_MINUTOS` (1080),
`REFRESH_TTL_MINUTOS` (1440), `IDLE_TTL_MINUTOS` (1080), `RESERVA_TTL_MINUTOS` (30),
`BIND_ADDR` (`0.0.0.0:3000`), `RUST_LOG`. Ver `server/.env.example`.

`GET /health` comprueba la base de datos.

### Cuentas de demostración (`seed_demo`)

| Correo | Rol | Contraseña |
|---|---|---|
| `admin@demo.mx` | ADMINISTRADOR | `Demo#2026` |
| `almacen@demo.mx` | ALMACEN | `Demo#2026` |
| `solicitante@demo.mx` | USUARIO | `Demo#2026` |
| `consulta@demo.mx` | CONSULTA | `Demo#2026` |

Todas se crean con `debe_cambiar_password = true`; nunca deben usarse en producción.

### Pruebas

```bash
cd server
export TEST_ADMIN_DATABASE_URL='postgres://postgres:clave@localhost:5432/postgres'
cargo test
```

Cada prueba crea una base efímera, aplica todas las migraciones y la elimina. Cubre autenticación,
sesiones, RBAC, administración de usuarios, flujo de pedidos, jerarquía de ubicaciones, reservas,
descartes catalogados, auditoría append-only, sincronización, idempotencia y custodia única.

## Autenticación y autorización

- `POST /api/v1/auth/login` `{ "correo", "password" }` → tokens, roles y permisos.
- `POST /api/v1/auth/refresh` `{ "refresh_token" }` → rota el refresh (el anterior se revoca).
- `POST /api/v1/auth/logout` → revoca la sesión actual.
- `POST /api/v1/auth/password` `{ "actual", "nueva" }` → cambia la contraseña y revoca todas las sesiones.
- `GET /api/v1/auth/me` → identidad, roles y permisos.

Las rutas protegidas exigen `Authorization: Bearer <access_token>`. El token de acceso dura 18
horas; el refresh es opaco, se guarda como hash SHA-256, dura 24 horas y rota en cada uso.
Las contraseñas se almacenan con Argon2id. Los errores tienen la forma
`{"error": {"code", "message", "correlacion_id"}}`.

La identidad **nunca** se acepta desde el cuerpo: enviar `actor_id`, `solicitante_id` o
`receptor_id` produce 400.

## Endpoints de negocio

- `POST /api/v1/pedidos` `{ "expedientes": ["UUID"] }` — permiso `pedidos:crear`.
- `GET /api/v1/pedidos/{id}` — propietario o permiso `pedidos:preparar`.
- `POST /api/v1/items/{id}/preparar` — permiso `pedidos:preparar`; crea reserva con vencimiento.
- `POST /api/v1/items/{id}/descartar` `{ "motivo_clave", "detalle" }` — permiso `pedidos:descartar`.
- `POST /api/v1/entregas` `{ "item_ids": ["UUID"] }` — permiso `entregas:despachar`.
- `POST /api/v1/entregas/{id}/confirmar` — solo el receptor designado; genera el acuse.
- `POST /api/v1/pedidos/{id}/cancelar` `{ "motivo" }` — solo el solicitante, sin renglones entregados.
- `POST /api/v1/devoluciones` `{ "expediente_id", "observaciones" }` — el custodio solicita.
- `POST /api/v1/devoluciones/{id}/confirmar` `{ "ubicacion_id"? }` — el almacén acusa la recepción.
- `GET /api/v1/devoluciones` — bandeja de devoluciones pendientes (almacén).
- `POST /api/v1/transferencias` `{ "expediente_id", "destino_id" }` — el custodio solicita.
- `POST /api/v1/transferencias/{id}/aceptar` y `/rechazar` — solo el usuario destino.

Administración (rol ADMINISTRADOR):

- `GET /api/v1/admin/usuarios` y `POST /api/v1/admin/usuarios`
- `POST /api/v1/admin/usuarios/{id}/activar` y `/desactivar`
- `GET /api/v1/admin/roles`

Motivos de descarte: `NO_LOCALIZADO`, `NO_DISPONIBLE`, `EN_CUSTODIA_OTRO`, `REGISTRO_ERRONEO`, `OTRO`
(este último exige descripción).

## Sincronización offline

- `POST /api/v1/sync/dispositivos` `{ "nombre", "plataforma" }` — registra el dispositivo del usuario.
- `POST /api/v1/sync/push` `{ "dispositivo_id", "operaciones": [{ "clave", "tipo", "payload" }] }`
  — idempotente por (clave, dispositivo). Solo `CREAR_PEDIDO` se acepta sin conexión; cualquier
  confirmación de custodia, entrega, devolución o permiso se rechaza.
- `GET /api/v1/sync/pull?dispositivo_id=...&cursor=...&limite=...` — eventos ordenados y filtrados
  por permisos (global, por rol o por usuario).
- `GET /api/v1/sync/snapshot?dispositivo_id=...` — estado inicial autorizado y cursor.

El escritorio mantiene en SQLite las proyecciones autorizadas, el `outbox` con reintentos
exponenciales y la tabla `sync_conflicts` para los rechazos del servidor. El cursor local solo
avanza en la misma transacción que aplica los cambios.

## Escritorio

### Compilar el instalador (Windows)

Requisitos: Rust estable, Node.js 20+, Microsoft C++ Build Tools y WebView2 (incluido en Windows 10/11).

```bash
cd desktop
npm install
npm run check        # svelte-check

# La compilación de producción exige la llave de firma del updater
export TAURI_SIGNING_PRIVATE_KEY="$HOME/.tauri/custodia-updater.key"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
npm run tauri build
```

La llave privada no se versiona. Si se genera una nueva, hay que reemplazar la llave pública en
`desktop/src-tauri/tauri.conf.json` antes de distribuir. El instalador queda en:

```
desktop/src-tauri/target/release/bundle/nsis/CONTROL CradSystem_0.1.29_x64-setup.exe
```

### Configurar el primer acceso

1. Abra la aplicación. La pantalla de acceso pide correo y contraseña; el campo **Servidor** está
   oculto y se muestra con el icono de ajustes de la esquina inferior derecha.
2. La dirección viene precargada con `https://129-121-117-177.sslip.io`; ajústela si su instalación usa otro nombre o el modo sin cifrado, sin barra final:
   - `https://129-121-117-177.sslip.io` si usa TLS,
   - `http://129.121.117.177` si usa el modo sin cifrado.
3. Use la cuenta administradora creada con `crear_admin`.
4. La dirección se guarda en la base local del equipo; para cambiarla, cierre sesión y edítela.
5. En **Administración** cree los usuarios y asigne roles.
6. Cada usuario entra con su contraseña temporal y la cambia con el botón **Contraseña** del menú lateral.

Si la URL empieza con `http://`, la aplicación muestra **«Sin cifrado»**: es intencional, indica que
el tráfico no está protegido.

La variable `EXPEDIENTES_API_URL` solo se usa como valor inicial en la primera ejecución; después
manda la dirección guardada en la pantalla de acceso.

### Operación

- Navegación por permisos: Inicio, Expedientes, Mis pedidos, Almacén, Entregas, Mis custodias,
  Devoluciones, Reportes y Administración.
- Interfaz adaptable: menú lateral colapsable en ventanas pequeñas, tablas con desplazamiento horizontal y formularios que reorganizan sus columnas.
- Módulo **P.A.**: CRUD de personas con folio consecutivo por año, campos adicionales libres, filtros avanzados y constancia PDF generada al guardar; el municipio se elige de la lista de los **217 municipios de Puebla**, con la opción **Otros** al final.
- Módulo **DARFES** para el perfil Administrativo: el rol `ADMINISTRATIVO` solo tiene acceso a este módulo. CRUD con formulario en pestañas (datos generales, pago, contacto, documentos y campos adicionales), número de expediente normalizado a 8 caracteres antes de la barra, documentos adjuntos que se pueden **visualizar** (PDF e imágenes) o descargar, teléfono y correo, exportación a Excel, buscador, campos libres, columnas configurables por usuario y reportes/indicadores.
- **Auditoría de DARFES** (solo administrador): historial completo de cada edición con actor, fecha y valores anterior/nuevo por campo; CURP, RFC y número de cuenta se enmascaran en la vista.
- **Recibo de ayuda en DOCX**: se descarga desde el formulario usando la plantilla institucional y sustituye folio, año/mes, tipo, beneficiario, monto y No. DARFE. El folio es consecutivo anual, inicia en 557 y se conserva en reimpresiones; solo el administrador puede modificarlo o **quitarlo** y ver el botón **Duplicar**.
- **Mis custodias** con buscador por número, descripción o estado y paginación sobre los resultados.
- **Respaldo de la base de datos** desde Administración: el administrador genera un `.dump` restaurable con `pg_restore`; el archivo se descarga al equipo y la acción queda auditada.
- **Restaurar base de datos** desde Administración (permiso `admin:backup`): el administrador selecciona un archivo `.dump` (cabecera `PGDMP`, máximo 512 MiB), confirma escribiendo `RESTAURAR` en un modal y la aplicación envía el archivo binario a `POST /api/v1/admin/restaurar`. La operación reemplaza **toda la base operativa actual** (expedientes, pedidos, usuarios, sesiones y bitácora); no incluye la base FUD externa ni los archivos de RustFS. Requiere una ventana de mantenimiento y un respaldo previo; si la sesión se invalida, hay que volver a iniciar sesión. El script `infra/restore/restore.sh` se conserva como alternativa por SSH si la API no está disponible.
- DARFES con tipo **REEMBOLSO** o **CANASTA**: al guardar una canasta se generan tres registros mensuales con descripción automática (`1ra canasta 3`, `2da canasta de 3`, `3ra canasta de 3`). Los campos de archivo aceptan arrastrar y soltar.
- Asignación masiva: un administrador selecciona un listado de expedientes y crea un pedido a nombre de otro usuario; almacén lo prepara y el destinatario confirma la recepción.
- Alta de expedientes por cualquier usuario operativo: el creador queda como custodio inicial hasta que lo devuelva al almacén.
- Importación masiva desde CSV/TXT (`numero;descripcion`) para administración y almacén; los expedientes quedan en almacén y se reportan duplicados y errores.
- Reporte de expedientes nuevos por usuario, agrupado por día, mes y año.
- Expedientes con total, resumen por estado, filtros avanzados compactos y paginación del servidor; la tabla ocupa la altura disponible y se desplaza internamente.
- **Exportar Excel** en Expedientes (solo administrador): descarga el inventario con los filtros activos.
- **Editar descripción** de un expediente desde su detalle (Administrador y Almacén), con registro en el historial.
- **Módulo FUDs** en el menú (permiso `fud:leer`), 100 % en el escritorio Tauri: pestañas para FUDs, Designaciones, Asesores y Registro sobre una conexión PostgreSQL directa desde el escritorio a la base existente compatible con Filament (`fuds`, `designaciones`, `asesores`, `documentos`, `users`, `BD_`); los usuarios se identifican por correo. La conexión se configura en **Configuración → Base FUD** (host, puerto, base, usuario, contraseña, SSL y activación, con prueba de conexión) y se guarda cifrada en el SQLite/SQLCipher local del equipo, sin involucrar a la API del servidor. Incluye alta/edición de FUD (incluidos los campos JSON), asignación y edición de designaciones, catálogo de asesores, documentos del FUD. El servidor ya no tiene módulo ni rutas FUD; los permisos FUD los entrega el login mediante las migraciones `0026_fud_permisos.sql`, `0027_fud_imprimir.sql` y `0028_registros_permisos.sql`, `0029_rol_registro.sql`, `0030_rol_fuds.sql`, `0032_roles_fuds_pestanas.sql` y `0033_rol_ayudas.sql`. Roles del módulo: `FUDS` solo accede a la pestaña FUDs, `REGISTRO` solo a Registro, `DAJ` a Designaciones y Asesores y `AYUDAS` a Historial De Ayudas; `ADMINISTRADOR` conserva todas las pestañas. Si no hay conexión FUD configurada, el resto de la aplicación funciona normalmente. **Modo offline FUD**: con la sesión iniciada, si la PostgreSQL de la Base FUD no es alcanzable, el panel muestra un indicador de sincronización (`En línea`, `Sin conexión`, `Pendiente de sincronizar (N)`, `Conflicto de sincronización` / `Error de sincronización` o `Sin configurar`) y un botón **Sincronizar ahora**; las lecturas salen de la caché local SQLite/SQLCipher de lo ya consultado y las altas, ediciones y eliminaciones se guardan en una cola local con ids temporales para enviarse al recuperar la conexión. Si la aplicación no puede autenticarse contra la API del servidor no se puede iniciar sesión, por lo que el modo offline aplica con una sesión ya iniciada. **Columnas y documentos del FUD**: cada tabla (FUDs, Designaciones, Asesores y Registro) incluye un menú **Columnas** con casillas accesibles y **Mostrar todas**; la selección se persiste por equipo en `localStorage` (`custodia.fud.columnas.fuds`, `custodia.fud.columnas.designaciones`, `custodia.fud.columnas.asesores` y `custodia.fud.columnas.registros`) y la columna **Acciones** siempre permanece visible. La tabla de FUDs incluye además la columna **Edad** (configurable, visible por defecto aun con preferencias antiguas guardadas), que muestra la edad de la víctima (`edad_victima`) como «N años» o «—» si no existe, y también aparece en las tarjetas móviles. El modal de **Documentos** permite seleccionar uno o varios archivos PDF o imagen (MIME `application/pdf`, `image/png`, `image/jpeg`, `image/webp`, `image/gif`, hasta 10 MiB cada uno) y opcionalmente capturar una etiqueta (**Nombre del documento**) y un **Comentario**; el nombre del archivo y la ruta local (`local://fud-doc/...`) los genera automáticamente el sistema al subirlos, sin que el usuario los capture. Los archivos se almacenan cifrados en el SQLite/SQLCipher local del escritorio y **Vista previa** de PDF e imágenes usa ese archivo local cifrado; los documentos existentes registrados solo con metadatos (`file_path`) sin archivo local se muestran como **Sin archivo local** y no son previsualizables hasta cargarse de nuevo en el equipo. **Impresión del PDF oficial del FUD**: la acción **Imprimir FUD** (icono PDF en la tabla de escritorio y en las tarjetas móviles, visible con el permiso `fud:imprimir`) genera el `formulario_{id}.pdf` con la plantilla oficial y sus fondos locales mediante `POST /api/v1/fuds/{id}/pdf` (a través de `fud_peticion`), lo guarda en la carpeta **Descargas** e informa la ruta en un aviso; usa Microsoft Edge o Chromium instalado en la PC, no requiere internet ni Google Maps, funciona también en modo offline con los datos locales y puede tardar unos segundos. **RustFS (S3)**: en **Configuración → Base FUD** se configura también el almacenamiento S3 compatible con RustFS (endpoint, bucket, access key, secret key, región, path-style y activación); cuando está activo, los documentos nuevos se suben a RustFS y la vista previa lee documentos existentes en el bucket. La secret key se guarda cifrada en el SQLite/SQLCipher local, nunca se devuelve al cliente (solo se indica si está configurada) y la conexión se puede probar con **Probar RustFS (S3)**. **Filtros avanzados**: las tablas de FUDs, Designaciones y Asesores incluyen un botón **Filtros avanzados** con contador de filtros activos (`aria-expanded` y `aria-controls`) que despliega un panel con rango de edades (edad mínima y máxima de 0 a 150 años), año (2000–2099), sexo y tipo de víctima, municipio de hechos, delito, asesor actual, rango de fechas, con documentos y con asesor para **FUDs** (el filtro Estatus se reemplazó por el rango de edades, enviado como `edad_min`/`edad_max`); estatus, asunto (AA/RA), asesor, rango de fechas y enviado para **Designaciones**; estatus, sexo y con designaciones activas para **Asesores**; y con registro, año, tipo de víctima y sexo para **Registro**. Los filtros por pestaña se validan en la interfaz (rango de fechas, año y rango de edades 0–150, avisando si la edad mínima supera la máxima), se guardan en el `localStorage` del equipo (`custodia.fud.filtros.fuds`, `custodia.fud.filtros.designaciones`, `custodia.fud.filtros.asesores` y `custodia.fud.filtros.registros`), muestran un resumen de filtros activos, conservan la búsqueda básica y la paginación, y ofrecen un estado vacío específico con **Limpiar filtros**. Los mismos filtros se aplican en línea y en modo offline FUD sobre la caché local. La baja lógica de un FUD queda restringida al rol `ADMINISTRADOR` en la tabla de escritorio y en las tarjetas móviles; las designaciones, asesores y documentos conservan sus permisos. La pestaña **Registro** (tabla `BD_`, permisos `registros:leer/crear/editar/eliminar`) permite buscar, filtrar, crear, editar y eliminar registros, consultar sus seguimientos y abrir el FUD o sus documentos; funciona también offline. No incluye envío Acumulativo RENAVI, generación de Memo/Oficio, plantillas Word, exportación ni gráficos.
- **Designaciones (FUDs)**: el formulario ubica **Fecha de recepción SAJ** antes de **Registro de oficialía** y agrega **Fecha del Oficio** (texto) antes de **No. de oficio de autoridad**; el formato Word muestra **Instancia que dirige** como destinatario y usa **Fecha del Oficio** cuando está capturada.
- **Registro (FUDs)**: cada columna visible de la tabla tiene su propio filtro de texto (contiene, sin distinguir acentos/mayúsculas); se aplica a paginación, exportación y caché offline y se conserva por equipo.
- **Designaciones (FUDs)**: la columna **Registro de oficialía** es un enlace que busca en Paperless-ngx el documento titulado `reg <valor>` y abre su vista previa dentro de la aplicación (requiere la integración Paperless-ngx activa en la API).
- **FUDs**: el campo **Municipio** de **Hechos** es una lista con los municipios de Puebla y **Otro**; en la tabla, el valor de **Único** es un enlace que abre el formulario del FUD.
- **Registro (FUDs)**: la pestaña **Documentos** del formulario enlaza en línea los documentos del FUD vinculado (listado con metadatos y actualización), sin redirigir al modal de documentos.
- **Configuración de integraciones** (solo administrador, con validación de rol en servidor e interfaz): URL y token de la API que consulta expedientes y de Paperless-ngx, y proxy NetBird opcional para las llamadas a servicios privados.
- **NetBird (proxy de salida)**: en Configuración se registra la URL de un proxy SOCKS5/HTTP (`socks5`, `socks5h`, `http` o `https`) ya disponible en el servidor; cuando está activo, la API lo usa para Paperless-ngx y la consulta de expedientes. Incluye prueba de conexión contra la URL configurada de Paperless-ngx. El despliegue opcional con NetBird se activa definiendo `NB_SETUP_KEY` en `infra/.env` y ejecutando `./preparar-vps.sh` (sidecar interno `netbird:1080`, sin puertos publicados); las PCs usuarias necesitan su propio cliente NetBird para acceder a PostgreSQL FUD y RustFS. Ver `docs/DESPLIEGUE.md`.
- En DARFES, **Consultar expediente** llena nombre, correo y teléfono desde la API externa (la CURP solo si la API la devuelve), y **Importar desde Paperless** adjunta un documento por su ID.
- Sesión de 24 horas y cierre automático tras 18 horas sin actividad. El escritorio renueva el token de acceso automáticamente.
- Actualización firmada del escritorio desde `https://<dominio>/updates/latest.json`.
- SQLite local cifrada con SQLCipher y clave protegida por Windows/DPAPI.
- CI para pruebas del servidor y escritorio; release firmado para tags `desktop-v*`.
- Tablero con contadores, búsqueda de expedientes con historial, alta de pedidos múltiples,
  preparación y descarte, despacho, acuse, devoluciones, transferencias y administración.
- Todas las tablas tienen paginación (15 registros por página; 8 en los buscadores de los modales).
- Estado de sincronización visible (`En línea`, `Sin conexión`, `Error`), pendientes y conflictos.
- Sin conexión, la búsqueda usa la copia local y los pedidos nuevos se guardan en el outbox.

Los iconos se generan con `powershell -File scripts/generar-iconos.ps1` y se versionan en
`desktop/src-tauri/icons`.

## Estado por fases

Ver `docs/PLAN.md` y `docs/PROGRESO.md`.

- Fase 0: completada (diagnóstico y plan).
- Fase 1: modelo institucional con pruebas de invariantes.
- Fase 2: completada (Argon2id, JWT, refresh rotativo, RBAC, administración de usuarios).
- Fase 3: completada (entregas parciales, acuses, devoluciones con acuse del almacén,
  transferencias con acuse del receptor y cancelación de pedidos).
- Fase 4: completada (push idempotente, pull incremental por permisos, snapshot y motor local
  con outbox y conflictos).
- Fase 5: completada (interfaz Svelte 5 con Tailwind, todos los paneles y estados de sincronización).
- Fase 6: completada (Docker Compose con Caddy y TLS, respaldos/restauración, paquete NSIS y
  documentación de operación).

## Despliegue

```bash
cd infra
cp .env.example .env      # completar secretos y SITIO
chmod +x preparar-vps.sh
./preparar-vps.sh --admin-correo 'jefe@institucion.mx' --admin-password 'UnaClaveLargaYUnica#2026'
set -a; . ./.env; set +a
curl -fsS "https://$SITIO/health"
```

En un VPS con dominio público defina `CADDYFILE=./Caddyfile.publico` en `infra/.env` para TLS
automático con Let's Encrypt. Si no es posible configurar TLS, existe `Caddyfile.http` para redes
cerradas, con advertencia visible en la aplicación; el tráfico queda **sin cifrar**.

En un VPS administrado con **Portainer**, construya primero la imagen
(`docker compose -f docker-compose.yml build api`) y ejecute
`./preparar-vps.sh --portainer --sitio <dominio>`. El script genera `infra/portainer.env` con
`API_IMAGE`, `CADDYFILE` y `CERTS_DIR` en rutas absolutas; cree el stack *Repository* con
`infra/docker-compose.portainer.yml`, nombre `expedientes` y esas variables. Portainer no compila
la API en este flujo. Después compruebe el acceso con `bash ./verificar-tls.sh`. Ver
`docs/DESPLIEGUE.md` (secciones «Ruta rápida para VPS», «Sin TLS» y «Coexistencia con Portainer»),
`docs/OPERACION.md` y `docs/SEGURIDAD.md`.

## Documentación

`docs/PLAN.md`, `docs/PROGRESO.md`, `docs/ARQUITECTURA.md`, `docs/MODELO_DATOS.md`,
`docs/SEGURIDAD.md`, `docs/SINCRONIZACION.md`, `docs/DESPLIEGUE.md`, `docs/OPERACION.md`,
`docs/PRUEBAS.md`, `docs/MANUAL_USUARIO.md`.

## Cadena de custodia

La custodia oficial solo cambia con un acuse autenticado:

1. El despacho **no** transfiere custodia: queda `DESPACHADA` y el custodio anterior continúa siéndolo.
2. La recepción del solicitante crea el acuse y abre la nueva custodia (`RECIBIDA`).
3. La devolución no cierra la custodia hasta que el almacén confirma la recepción física.
4. La transferencia no cambia de custodio hasta que el usuario destino la acepta.

En todo momento existe **una sola custodia activa por expediente**, garantizada por un índice único
parcial en base de datos.
"# almacen" 
