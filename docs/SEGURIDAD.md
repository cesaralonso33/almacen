# Seguridad

## Autenticación

- Contraseñas con **Argon2id** (sal aleatoria); el hash nunca se expone.
- **JWT HS256** de acceso de 18 horas con `sub` y `sid`; cada petición valida que la sesión
  siga viva, no revocada y que el usuario esté activo.
- **Refresh opaco** de 32 bytes, almacenado como SHA-256, rotativo, de un solo uso y con 24 horas
  de vigencia; el escritorio lo usa para renovar el acceso sin volver a pedir la contraseña.
- Cambio de contraseña y desactivación revocan todas las sesiones.
- Límite de 5 intentos fallidos por correo en 15 minutos (429). El limitador es en memoria;
  complemente con límite por IP en el proxy y fail2ban.
- Cuerpo máximo de 2 MiB, timeout de 60 segundos y captura de pánicos para evitar caídas.
- Cabeceras de seguridad en todas las respuestas: `nosniff`, `DENY`, `no-referrer`,
  `no-store`, CSP restrictiva, HSTS y `Permissions-Policy`.
- Correo máximo de 254 caracteres y contraseña máxima de 512 para evitar entradas abusivas.
- La sesión dura como máximo **24 horas** y se cierra tras **18 horas sin actividad del usuario**
  (`IDLE_TTL_MINUTOS`). La sincronización automática no cuenta como actividad.

## Autorización

- RBAC con permisos atómicos (`pedidos:preparar`, `entregas:confirmar`, `admin:usuarios`, …).
- La identidad **solo** proviene del token; `actor_id`, `solicitante_id` y `receptor_id` están
  prohibidos en los cuerpos (`deny_unknown_fields` → 400).
- El receptor de una entrega y el custodio de un expediente se comparan contra la sesión.
- Un usuario sin `pedidos:preparar` no ve pedidos ajenos (404, sin filtrar existencia).
- El rol `CONSULTA` puede registrar su dispositivo y descargar eventos (`sync:pull`), pero no
  enviar operaciones (`sync:push`).
- P.A. contiene datos personales sensibles. `pa:leer` se asigna a todos los roles; crear/editar a
  Administración, Almacén y Usuario; eliminar solo a Administración. Cada mutación y cada consulta
  de documento requieren sesión y quedan sujetas a auditoría.
- DARFES está reservado al perfil `ADMINISTRATIVO` y a `ADMINISTRADOR`. El perfil
  `ADMINISTRATIVO` solo puede acceder a DARFES: el servidor filtra sus permisos a `darfes:*`,
  `AuthUser::puede` rechaza cualquier permiso de otro módulo y el escritorio no le muestra otros
  módulos ni sincroniza datos operativos. Los documentos adjuntos se limitan a 8 MiB, se guardan
  en la base y requieren `darfes:documentos`; la exportación y los reportes tienen permisos
  separados.
- `ADMINISTRADOR` omite la comprobación de permisos en `AuthUser::puede`, de modo que conserva
  acceso a todos los módulos presentes y futuros sin depender de que cada migración le conceda
  permisos. `ADMINISTRATIVO` queda limitado a `darfes:*` (salvo que el usuario también tenga
- En el módulo FUDs cada rol tiene acceso solo a sus pestañas: `FUDS` a **FUDs**
  (`fud:*` y `fud_documentos:*`), `REGISTRO` a **Registro** (`registros:leer/crear/editar`
  y `fud:leer` para abrir el FUD vinculado) y `DAJ` a **Designaciones** y **Asesores**
  (`designaciones:*` y `asesores:*`); `AYUDAS` a **Historial De Ayudas** (`fud:leer`, `fud:crear`,
  `fud:editar`, `fud:eliminar`). El escritorio calcula las pestañas visibles por rol
  (migraciones `0032_roles_fuds_pestanas.sql` y `0033_rol_ayudas.sql`); `ADMINISTRADOR` conserva todas las pestañas.
  `ADMINISTRADOR`).
- El PDF de depósito se procesa en el servidor: extrae número de cuenta, monto y nombre, compara
  contra lo capturado y guarda `coincide` y las diferencias. La falta de coincidencia no descarta
  la carga; queda visible para revisión humana y en la auditoría.
- En los reportes SPEI se toma la cuenta/CLABE y el nombre del **beneficiario**; la cuenta y el
  nombre del **ordenante** se ignoran para no comparar contra los datos de la institución.
- La generación del recibo PDF exige `darfes:editar`, asigna el folio dentro de una transacción con
  bloqueo de la fila del DARFE y registra `darfes.formato` en la auditoría.
- `darfes:folio` y `darfes:duplicar` se conceden únicamente a `ADMINISTRADOR`. El primero habilita
  la edición del folio del recibo; el segundo, el botón **Duplicar** del formulario.
- `DELETE /api/v1/darfes/{id}/folio` exige `darfes:folio` y comprueba además el rol `ADMINISTRADOR`.
  Limpia folio, año y fecha del recibo, registra `darfes.folio.quitar` con los valores anteriores y
  no reutiliza el folio; la siguiente descarga asigna uno nuevo.
- `darfes:auditoria` se concede únicamente a `ADMINISTRADOR`. El endpoint
  `GET /api/v1/darfes/{id}/auditoria` comprueba además el rol, de modo que otro rol con el permiso
  recibe 403. El historial es completo y guarda actor, fecha, dispositivo, IP y valores
  anterior/nuevo por campo; la interfaz enmascara CURP, RFC y número de cuenta.
- El recibo se entrega como DOCX generado a partir de `server/assets/plantillas/recibo_ayuda.docx`.
  La plantilla no contiene datos personales; solo marcadores que el servidor sustituye.
- `admin:backup` se concede únicamente a `ADMINISTRADOR`. La API ejecuta `pg_dump` con las
  credenciales de `DATABASE_URL`, escribe el archivo en el directorio temporal, lo entrega y lo
  elimina; el contenido del respaldo no se registra en logs. La acción queda en auditoría como
  `admin.backup`.
- `expedientes:exportar` también es exclusivo de `ADMINISTRADOR`. La API aplica los filtros de la
  consulta y entrega un `.xlsx`; el botón de la interfaz solo se muestra con ese permiso.
- `admin:integraciones` es exclusivo de `ADMINISTRADOR`. Las URL y tokens de la API de expedientes y
  de Paperless-ngx se guardan en la tabla `integraciones`; los tokens nunca se devuelven a la
  interfaz. Las llamadas externas las realiza el servidor, con timeout y validación de URL http/https.
- La configuración de integraciones comprueba además el rol `ADMINISTRADOR` en el servidor y en la
  interfaz: aunque otro rol recibiera el permiso, no puede consultar ni modificar la configuración
  ni ver el apartado **Configuración**.
- La consulta de expediente requiere `darfes:leer`; la importación desde Paperless requiere
  `darfes:documentos` y limita el archivo a 8 MiB. Los respaldos de la base incluyen los tokens, por
  lo que deben protegerse como información sensible.
- La descripción de un expediente solo puede modificarse con `expedientes:administrar` (Administrador
  y Almacén). La API valida la longitud, bloquea la fila, incrementa la versión, registra el
  movimiento y la auditoría, y emite el evento de sincronización.

## Transporte y secretos

- TLS terminado en Caddy con la CA institucional; HSTS, `X-Content-Type-Options`,
  `X-Frame-Options`, `Referrer-Policy` y `Permissions-Policy`.
- Solo Caddy publica puertos; PostgreSQL y la API viven en la red interna de contenedores.
- `JWT_SECRET` y `POSTGRES_PASSWORD` vienen del entorno; `.env` está ignorado por Git.
- La aplicación de escritorio guarda los tokens en memoria del proceso; nunca en la base local.
- La SQLite local se cifra con SQLCipher. La clave se guarda en el Administrador de credenciales
  de Windows y queda protegida por DPAPI; una base antigua se migra sin perder el outbox.
- El updater verifica la firma minisign del instalador; la llave privada no se versiona.
- Al instalar, la CA institucional debe estar en el almacén de certificados del cliente.

## Auditoría

- Tabla `auditoria` **append-only** (reglas `DO INSTEAD NOTHING` para UPDATE y DELETE).
- Registra actor, sesión, acción, entidad, resultado, detalle JSON y correlación.
- Las operaciones de negocio escriben su evento en la misma transacción.

## Riesgos abiertos

| Riesgo | Mitigación recomendada |
|---|---|
| Pérdida de la credencial local de Windows | Restaurar desde el servidor/snapshot; respaldar el perfil y la llave del updater |
| Sin segundo factor | Evaluar 2FA institucional |
| Límite de login por correo | Complementar con límite por IP en el proxy |
| Usuario de base con privilegios de propietario | Crear un rol de aplicación con permisos mínimos |
| Sin pinning de certificado en el cliente | Validación por CA institucional instalada |
| Modo HTTP sin TLS (`Caddyfile.http`) | Solo con firewall/VPN; migrar a TLS cuanto antes |
| Instalador sin Authenticode | Firmar con el certificado de código institucional cuando esté disponible |
