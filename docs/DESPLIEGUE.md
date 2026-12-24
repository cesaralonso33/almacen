# Despliegue institucional

## Requisitos

- Servidor Debian 12 con Docker Engine y el plugin `docker compose`.
- DNS interno que resuelva el nombre elegido (por ejemplo `almacen.institucion.mx`).
- Puertos 80 y 443 abiertos solo en la LAN institucional o VPN.
- Reloj sincronizado (NTP): los tokens y la auditoría dependen de la hora.
- Certificado emitido por la CA institucional, o la CA interna de Caddy para pruebas.

## Ruta rápida para VPS con dominio público

Resumen: DNS → SSH → firewall → Docker → configuración → TLS automático → arranque →
administrador → respaldos.

### 1. DNS

Cree un registro `A` (y `AAAA` si el VPS tiene IPv6) para el dominio elegido apuntando a la IP
del VPS. Espere la propagación antes de arrancar Caddy; de lo contrario falla la emisión del
certificado.

Si usa Cloudflare, deje el registro en modo **DNS only** (nube gris) durante la emisión.

### 2. Endurecer el acceso

```bash
# Como root, una sola vez
adduser --gecos "" deploy
usermod -aG sudo deploy
rsync --archive --chown=deploy:deploy ~/.ssh /home/deploy

# /etc/ssh/sshd_config
#   PermitRootLogin no
#   PasswordAuthentication no
systemctl restart ssh
```

A partir de aquí trabaje como `deploy`.

### 3. Firewall

```bash
sudo apt update && sudo apt install -y ufw fail2ban
sudo ufw default deny incoming
sudo ufw default allow outgoing
sudo ufw allow OpenSSH
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw enable
```

No abra 3000 ni 5432: no están publicados por el Compose y no deben estarlo.

Docker publica los puertos en sus propias cadenas de iptables; **UFW no filtra** los puertos de un
contenedor. Si la instalación debe quedar solo en LAN/VPN, fije `BIND_IP` a la IP institucional del
servidor en `infra/.env`; así Docker no publica 80/443 en todas las interfaces. Para los puertos de
Portainer, use loopback, VPN o la cadena `DOCKER-USER`/firewall del proveedor.

### 4. Docker

```bash
sudo install -m 0755 -d /etc/apt/keyrings
curl -fsSL https://download.docker.com/linux/debian/gpg -o /tmp/docker.asc
sudo install -m 0644 /tmp/docker.asc /etc/apt/keyrings/docker.asc

echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian $(. /etc/os-release && echo $VERSION_CODENAME) stable" \
  | sudo tee /etc/apt/sources.list.d/docker.list

sudo apt update
sudo apt install -y docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
sudo usermod -aG docker deploy
newgrp docker
```

Dimensionamiento sugerido: 2 vCPU, 4 GB de RAM y 40 GB de disco. La compilación de la imagen
consume memoria; con 2 GB agregue swap antes de construir:

```bash
sudo fallocate -l 2G /swapfile && sudo chmod 600 /swapfile
sudo mkswap /swapfile && sudo swapon /swapfile
echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
```

### 5. Desplegar

**Opción en un paso (recomendada).** El script genera secretos, elige `sslip.io` + Let's Encrypt,
levanta el stack y verifica `/health`:

```bash
sudo mkdir -p /opt/expedientes && sudo chown deploy:deploy /opt/expedientes
git clone <repositorio> /opt/expedientes
cd /opt/expedientes/infra
chmod +x preparar-vps.sh

./preparar-vps.sh \
  --admin-correo 'jefe@institucion.mx' \
  --admin-password 'UnaClaveLargaYUnica#2026' \
  --admin-nombre 'Dirección jurídica'
```

Si el proveedor bloquea 80/443 y no hay TLS posible:

```bash
./preparar-vps.sh --http
```

Opciones: `--sitio <dominio>` si ya tiene uno, `--http` para red cerrada, `--admin-*` para crear la
cuenta inicial.

**Opción manual**, si prefiere controlar cada paso:

```bash
sudo mkdir -p /opt/expedientes && sudo chown deploy:deploy /opt/expedientes
git clone <repositorio> /opt/expedientes
cd /opt/expedientes/infra

cp .env.example .env
chmod 600 .env

# Genere secretos y péguelos en .env
openssl rand -hex 32      # JWT_SECRET
openssl rand -hex 24      # POSTGRES_PASSWORD

# Edite SITIO y CADDYFILE DENTRO de .env (no solo en la shell)
sed -i 's|^SITIO=.*|SITIO=129-121-117-177.sslip.io|' .env
sed -i 's|^CADDYFILE=.*|CADDYFILE=./Caddyfile.publico|' .env
grep -E '^(SITIO|CADDYFILE)=' .env

docker compose up -d --build
docker compose ps
docker compose logs -f caddy   # espere "certificate obtained successfully"
```

La opción manual debe dejar `CADDYFILE=./Caddyfile.publico` **grabado en `.env`**; una asignación
suelta en la terminal no llega a `docker compose`. El valor de ejemplo `./Caddyfile` espera
certificados institucionales en `infra/certs/`. Publicar el puerto 443 no basta: Caddy también
debe montar el archivo TLS correcto. Si cambia `CADDYFILE` después de crear el contenedor, recree
Caddy con `docker compose up -d --force-recreate caddy`.

### 6. Crear el administrador

No use `seed_demo` en un VPS expuesto a internet. Cree solo la cuenta administradora:

```bash
docker compose exec api env \
  ADMIN_CORREO='jefe@institucion.mx' \
  ADMIN_PASSWORD='UnaClaveLargaYUnica#2026' \
  ADMIN_NOMBRE='Dirección jurídica' \
  /usr/local/bin/crear_admin
```

El comando es idempotente en el sentido de que rechaza correos duplicados; no crea datos de
demostración. Después cree el resto de usuarios desde el panel de Administración.

### 7. Comprobar

```bash
set -a; . ./.env; set +a
curl -fsS "https://$SITIO/health"
curl -sI https://$SITIO | grep -i strict-transport-security
docker compose logs --tail=50 api
```

Inicie sesión desde la aplicación con la URL `https://<dominio>`; con certificado público no hace
falta instalar ninguna CA en los clientes.

### 8. Respaldos y actualizaciones

Programe el respaldo y cópielo fuera del VPS (almacenamiento institucional, `rclone` o `scp`):

```cron
0 2,14 * * * cd /opt/expedientes/infra && bash ./backup/backup.sh >> backup/registro.log 2>&1
```

Actualizar:

```bash
cd /opt/expedientes && git pull
cd infra && bash ./backup/backup.sh && docker compose up -d --build
```

Si cambió `POSTGRES_PASSWORD` en `.env` sobre un volumen ya inicializado, ejecute antes
`./sincronizar-password-db.sh` y luego `docker compose up -d --force-recreate api` (ver
[Contraseña de PostgreSQL desincronizada](#contraseña-de-postgresql-desincronizada)).

### 9. Advertencia de datos

Los expedientes jurídicos son información sensible. Antes de alojarlos en un VPS confirme que la
institución autoriza esa ubicación, que el disco está cifrado, que los respaldos se guardan
cifrados y que el acceso SSH está restringido. Si la normativa exige residencia interna, use el
servidor Debian institucional en lugar de un VPS público.

### 10. Sin dominio: usar solo la IP

Es posible, pero **Let's Encrypt no emite certificados para direcciones IP** de forma general, así
que `Caddyfile.publico` no sirve. El camino correcto es la CA interna de Caddy:

1. En `infra/.env`:

   ```env
   SITIO=203.0.113.10
   ```

2. Indique la variante con CA interna en `.env`:

   ```env
   CADDYFILE=./Caddyfile.interno
   ```

   ```bash
   docker compose up -d --build
   ```

3. Extraiga la raíz de Caddy y distribúyala a los clientes:

   ```bash
   docker compose exec caddy cat /data/caddy/pki/authorities/local/root.crt > raiz-interna.crt
   ```

4. Instale `raiz-interna.crt` en cada equipo Windows:
   doble clic → **Instalar certificado** → **Equipo local** → *Entidades de certificación raíz de
   confianza*. En dominio, distribúyala por GPO.

5. Compruebe que el certificado incluye la IP como SAN:

   ```bash
   openssl s_client -connect 203.0.113.10:443 -servername 203.0.113.10 </dev/null 2>/dev/null \
     | openssl x509 -noout -subject -ext subjectAltName
   curl --cacert raiz-interna.crt https://203.0.113.10/health
   ```

6. En la aplicación, configure `https://203.0.113.10`.

El cliente de escritorio usa el almacén de certificados del sistema (`rustls-tls-native-roots`),
por lo que confía en la CA una vez instalada.

Consideraciones:

- La IP debe ser **fija**; si cambia, hay que volver a emitir y distribuir.
- HSTS no aplica a direcciones IP, pero el tráfico sigue cifrado.
- Para producción institucional es preferible un nombre DNS (aunque sea interno) y un certificado
  de la CA institucional; la IP es aceptable para pruebas o redes cerradas.

## Preparación

```bash
sudo mkdir -p /opt/expedientes
sudo chown "$USER" /opt/expedientes
git clone <repositorio> /opt/expedientes
cd /opt/expedientes/infra

cp .env.example .env
# Generar secretos fuertes
openssl rand -hex 32   # JWT_SECRET
openssl rand -base64 24 # POSTGRES_PASSWORD
chmod 600 .env
```

Edite `.env` con `SITIO`, credenciales y rutas de certificados. **Nunca** versione `.env`.

La sesión usa `ACCESS_TTL_MINUTOS=1080`, `REFRESH_TTL_MINUTOS=1440` e `IDLE_TTL_MINUTOS=1080`:
24 horas máximas y cierre tras 18 horas sin actividad. Si actualiza una instalación existente,
cámbielos también en su `.env` o en las variables del stack de Portainer; los valores anteriores
no se sustituyen automáticamente.

### Certificados

- Institucional: copie `tls.crt` y `tls.key` en `infra/certs/` (ver `certs/LEEME.md`).
- VPS con dominio público: use `Caddyfile.publico` (Let's Encrypt automático).
- Pruebas en LAN: use `Caddyfile.interno` (CA interna) y distribuya la raíz a los clientes.
- LAN + NetBird (sin dominio público): use `Caddyfile.interno-lan` (CA interna, responde por
  `SITIO`, por la IP de LAN y por la IP de NetBird). Ver
  [TLS con CA interna de Caddy](#tls-con-ca-interna-de-caddy-lan--netbird-caddyfileinterno-lan).

La variante se elige con `CADDYFILE` en `.env`; no hace falta copiar archivos:

```env
CADDYFILE=./Caddyfile.publico     # dominio público, Let's Encrypt
CADDYFILE=./Caddyfile.interno     # solo IP o LAN, CA interna
CADDYFILE=./Caddyfile.interno-lan # LAN + NetBird, CA interna (requiere IP_LAN e IP_NETBIRD)
CADDYFILE=./Caddyfile             # certificados institucionales en certs/
```

Estas rutas relativas son para el despliegue por CLI. En el stack de Portainer deben ser
**absolutas** (`/opt/.../infra/Caddyfile.publico` y `/opt/.../infra/certs`);
`preparar-vps.sh --portainer` las genera así.

### TLS con CA interna de Caddy (LAN + NetBird: `Caddyfile.interno-lan`)

Variante para un servidor en LXC/contenedor o VPS sin dominio público ni certificados
institucionales, alcanzable por LAN y eventualmente por NetBird. Caddy emite el certificado con
su CA interna y lo sirve por tres nombres: el hostname `SITIO`, la IP de la LAN y la IP de
NetBird. El bloque global `default_sni {$SITIO}` atiende a los clientes que se conectan por IP
sin SNI.

1. En `infra/.env` defina las cuatro variables; `IP_LAN` e `IP_NETBIRD` son obligatorias para
   esta variante (si falta una, Caddy no carga la lista de direcciones):

   ```env
   CADDYFILE=./Caddyfile.interno-lan
   SITIO=almacen.institucion.mx
   IP_LAN=192.168.1.50
   IP_NETBIRD=100.106.125.107
   ```

2. Recrea Caddy para aplicar el montaje y el entorno (los cambios de `CADDYFILE`, `SITIO`,
   `IP_LAN` o `IP_NETBIRD` no se aplican solos):

   ```bash
   docker compose up -d --force-recreate caddy
   ```

   En Portainer, actualice las variables del stack (incluidas `IP_LAN` e `IP_NETBIRD`; use la
   ruta absoluta en `CADDYFILE`) y pulse *Update the stack*. `preparar-vps.sh --portainer`
   agrega `IP_LAN` e `IP_NETBIRD` a `portainer.env` cuando tienen valor.

3. Exporte la raíz de la CA interna e instálela en cada equipo cliente (Windows: doble clic →
   **Instalar certificado** → **Equipo local** → *Entidades de certificación raíz de
   confianza*; en dominio, por GPO):

   ```bash
   cd /opt/expedientes/infra
   docker compose exec caddy cat /data/caddy/pki/authorities/local/root.crt > caddy-root.crt
   ```

   `infra/caddy-root.crt` está en `.gitignore`: no versione la CA ni los certificados.

4. Verifique el certificado y el servicio. Use `curl -sk` solo como diagnóstico; la validación
   definitiva es con la CA instalada:

   ```bash
   curl -sk https://192.168.1.50/health              # 200 por LAN (diagnóstico)
   curl -sk https://100.106.125.107/health           # 200 por IP NetBird (diagnóstico)
   curl --cacert caddy-root.crt https://almacen.institucion.mx/health   # 200 con CA
   openssl s_client -connect 192.168.1.50:443 -servername almacen.institucion.mx </dev/null \
     2>/dev/null | openssl x509 -noout -subject -ext subjectAltName
   ```

5. En la aplicación (y en **Configuración → Base FUD** si usa el hostname o la IP) configure la
   URL `https://almacen.institucion.mx` (o la IP de LAN/NetBird). El escritorio usa el almacén
   de certificados del sistema (`rustls-tls-native-roots`), por lo que confía en la CA una vez
   instalada. Si cambia una IP, vuelva a emitir (recreando Caddy) y redistribuya la CA solo si
   cambió el certificado raíz.

`Caddyfile.interno` sigue siendo válido para instalaciones solo-LAN que ya lo usan; no es
necesario migrar a `Caddyfile.interno-lan` si no se publica por NetBird.

## Sin TLS (solo HTTP, red cerrada)

Existe una variante sin cifrado para cuando no es posible configurar certificados:

```env
# infra/.env
SITIO=129.121.117.177
CADDYFILE=./Caddyfile.http
```

```bash
docker compose up -d --force-recreate caddy
docker exec expedientes-caddy-1 head -5 /etc/caddy/Caddyfile   # debe decir auto_https off
curl -v http://129.121.117.177/health
```

En la aplicación use `http://129.121.117.177`. La pantalla de acceso y la barra superior muestran
**«Sin cifrado»**.

### Riesgo y mitigación obligatoria

Con HTTP, las credenciales, los tokens y los datos de expedientes viajan **en claro**. Solo es
aceptable si el puerto 80 está restringido a la red institucional o a una VPN:

```bash
# Ejemplo: permitir solo la red institucional y cerrar al resto
sudo ufw delete allow 80/tcp
sudo ufw allow from 10.0.0.0/8 to any port 80 proto tcp
sudo ufw allow from 192.168.0.0/16 to any port 80 proto tcp
sudo ufw status numbered
```

Alternativas recomendadas, en orden:

1. Dominio público o `sslip.io` con Let's Encrypt (`Caddyfile.publico`).
2. VPN (WireGuard/Tailscale) que cifre el transporte aunque el servicio sea HTTP.
3. Certificado institucional (`certs/` + `Caddyfile`).

Planifique migrar a TLS: el modo HTTP es una contingencia, no un estado final.

## Módulo FUD (PostgreSQL existente de Filament, 100 % escritorio)

El módulo **FUDs** (FUDs, Designaciones, Asesores y Registro) funciona por completo en la aplicación de
escritorio Tauri y usa una base PostgreSQL separada de la base operativa de almacén. El escritorio
se conecta directamente a esa base para ejecutar los CRUD (FUDs, Designaciones, Asesores, Registro y
documentos); la API del servidor ya no tiene módulo ni rutas FUD y no requiere variables de
entorno adicionales. `infra` y `FUD_DATABASE_URL` ya no se usan ni se necesitan.

La conexión se configura en cada equipo desde **Configuración → Base FUD** (solo administrador):
indique host, puerto, base de datos, usuario, contraseña, modo SSL, active la conexión, use
**Probar conexión** y **Guardar cambios**. La validación comprueba la conexión y que existan las
tablas `fuds`, `designaciones`, `asesores` y `documentos`; la contraseña no se devuelve en las
respuestas. La tabla `BD_` (pestaña Registro) se comprueba al consultar esa pestaña, por lo que su
ausencia no impide usar el resto del módulo. La configuración se guarda cifrada en el
SQLite/SQLCipher local del escritorio. El escritorio nunca crea las tablas FUD ni ejecuta
migraciones sobre esa base.

Los permisos FUD se crean en la base operativa con las migraciones `0026_fud_permisos.sql`
(permisos de acceso y edición), `0027_fud_imprimir.sql` (permiso para generar el PDF) y
`0028_registros_permisos.sql` (permisos `registros:leer/crear/editar/eliminar` para
`ADMINISTRADOR`); el login los entrega al escritorio como el resto de permisos. Si no hay
configuración FUD activa en el equipo, el resto de la aplicación funciona normalmente y solo el
panel FUD muestra que no hay conexión.

### Pestaña Registro (tabla `BD_`)

- La pestaña **Registro** administra la tabla existente `BD_` de la base FUD: listado con búsqueda,
  paginación, filtros (con/sin registro, año `CONTROLR`, tipo de víctima y sexo) persistidos en
  `custodia.fud.filtros.registros`, columnas configurables en
  `custodia.fud.columnas.registros`, alta, edición y eliminación definitiva, sección de
  `seguimientos` (solo lectura) y accesos para abrir el FUD vinculado o sus documentos.
- Los campos `id`, `AnioExpediente` y `CONTROLR` solo los edita el rol `ADMINISTRADOR`; el backend
  los descarta si los envía otro usuario. `tipodevictima` y `tipvictima` se mantienen sincronizados.
- Funciona también sin conexión con la caché local y la cola FUD (`entidad=registro`, usando
  `id_db` como identificador y conservando el `id` de negocio de la tabla).
- No se portaron del Filament original: envío Acumulativo RENAVI, acción «Generar Registro»
  (creación de Memo/Oficio), plantillas Word de formatos, exportación y gráficos del resumen.
  `FECHAREGISTRO` se convierte de `dd/mm/yyyy` a `yyyy-mm-dd`; una fecha heredada no reconocible se
  guarda vacía al editar.

### Columnas, documentos y baja de FUD (versión 0.1.34)

- **Columnas configurables**: las tablas de FUDs, Designaciones, Asesores y Registro tienen un botón
  **Columnas** con casillas accesibles por columna y **Mostrar todas**. La selección por tabla se
  guarda en el `localStorage` del equipo (`custodia.fud.columnas.fuds`,
  `custodia.fud.columnas.designaciones`, `custodia.fud.columnas.asesores` y
  `custodia.fud.columnas.registros`); la columna **Acciones**
  no se puede ocultar. Las tarjetas móviles conservan todos los datos. La tabla de FUDs agrega la
  columna **Edad** (`edad_victima`), configurable y visible por defecto incluso si la selección
  guardada en `localStorage` es anterior a esta columna; se muestra como «N años» o «—».
- **Carga de múltiples archivos**: el modal de Documentos exige seleccionar al menos un archivo
  PDF o imagen (`application/pdf`, `image/png`, `image/jpeg`, `image/webp`, `image/gif`) de hasta
  10 MiB cada uno; el usuario solo elige archivos y, si lo desea, captura la etiqueta **Nombre del
  documento** y un **Comentario**. El nombre del archivo y la ruta local (`local://fud-doc/...`) los
  genera automáticamente el sistema al subir: la interfaz ya no solicita `name` ni `file_path` y
  solo envía a `POST /api/v1/fuds/{fud_id}/documentos` `archivo_base64`, `archivo_mime`,
  `archivo_nombre` (sin prefijo `data:`) y, opcionalmente, `nombre_doc` y `comentario`; el backend
  los almacena cifrados en el SQLite/SQLCipher local del escritorio.
- **Vista previa**: los documentos con archivo local (`tiene_archivo` y `previsualizable`; la UI
  también considera previsualizable un documento con archivo y MIME permitido aunque el backend
  omita el flag) ofrecen **Vista previa**, que descarga
  `GET /api/v1/fuds/{fud_id}/documentos/{doc_id}/archivo` y muestra PDF en un visor incrustado o
  imágenes en un modal, con nombre, MIME y tamaño legible; la vista previa usa el archivo local
  cifrado SQLite/SQLCipher. Los documentos heredados de PostgreSQL sin archivo local (registrados
  solo con metadatos) muestran **Sin archivo local** y no son previsualizables hasta cargarse de
  nuevo en el equipo.
- **Baja de FUD solo para administrador**: la eliminación lógica de un FUD solo es visible y
  ejecutable para el rol `ADMINISTRADOR` en la tabla de escritorio y en las tarjetas móviles. Las
  bajas de designaciones, asesores y documentos conservan sus permisos específicos.

### Generación e impresión del PDF del FUD (versión 0.1.34)

La acción **Imprimir FUD** (botón con icono PDF en la tabla de escritorio y en las tarjetas
móviles del panel **FUDs**, visible con el permiso `fud:imprimir`) llama a
`POST /api/v1/fuds/{id}/pdf` mediante `fud_peticion` y genera localmente el archivo
`formulario_{id}.pdf` con la plantilla oficial del FUD y sus 15 fondos/imágenes, incluidos en el
binario del escritorio; no requiere internet ni servicios externos como Google Maps.

El PDF se guarda en la carpeta **Descargas** del equipo y la interfaz muestra la ruta en un aviso
(**PDF guardado en …**). La generación usa Microsoft Edge o Chromium instalado localmente en modo
headless y puede tardar unos segundos; funciona igual en línea y en modo offline FUD (con los datos
disponibles en la caché local, incluidos registros con id temporal negativo), siempre reportando
los errores con un aviso de la aplicación.

El permiso `fud:imprimir` se crea en la base operativa con la migración del servidor
`0027_fud_imprimir.sql` (además de `0026_fud_permisos.sql`, que crea el resto de permisos FUD) y el
login lo entrega al escritorio; el rol `ADMINISTRADOR`
tiene acceso por su bypass de administrador. Si el permiso aún no está asignado a un usuario, debe
cerrar sesión y volver a entrar tras aplicar la migración.

### Documentos en RustFS (S3) (versión 0.1.34)

En **Configuración → Base FUD**, debajo de los datos de PostgreSQL, la sección **RustFS (S3)
para documentos** permite guardar los documentos del módulo FUD en un almacenamiento compatible
con S3 (RustFS/MinIO). Los campos son:

- **Endpoint S3**: URL `http://` o `https://` del servicio (por ejemplo
  `http://192.168.1.42:9000` o `https://rustfs.institucional.mx`). Debe ser accesible desde
  **cada PC** que use la aplicación; no se resuelve a través del servidor de almacén.
- **Bucket**, **Access key**, **Secret key** y **Región** (predeterminada `us-east-1`).
- **Usar path-style**: activado por defecto; requerido para RustFS/MinIO en red local.
- **Usar RustFS para documentos**: activa el uso de RustFS.

**Probar RustFS (S3)** llama a `POST /api/v1/fud/configuracion/s3/probar` con los valores
capturados en pantalla, aunque todavía no se hayan guardado; si no se escribe una secret key
nueva, el backend usa la guardada. La prueba funciona también con **Usar RustFS** desactivado
para verificar la conexión antes de activarla. **Guardar cambios** guarda en una sola operación
la configuración de PostgreSQL y la de RustFS; si se activa RustFS, el backend prueba la conexión
S3 antes de persistir y devuelve error si falla. Dejar la secret key vacía conserva la guardada;
escribir una nueva la reemplaza y el campo se limpia tras guardar. La secret key se guarda
cifrada en el SQLite/SQLCipher local del equipo (migración local v6, tabla
`configuracion_fud`) y nunca se devuelve al cliente: solo se informa `s3_secret_configurado`.

Con RustFS activo, los documentos nuevos se suben al bucket y la **Vista previa** puede leer
documentos existentes almacenados en el bucket (por ejemplo rutas `uploads/...`). Los documentos
locales previos guardados en el SQLite cifrado siguen siendo compatibles y se leen del
almacenamiento local como antes.

### Filtros avanzados del módulo FUD (versión 0.1.34)

Cada pestaña del panel **FUDs** (FUDs, Designaciones y Asesores) tiene un botón **Filtros
avanzados** con contador de filtros activos (`aria-expanded` y `aria-controls`) que despliega un
panel accesible bajo la barra de herramientas. Los campos disponibles son:

- **FUDs**: rango de edades (edad mínima y máxima, enteros opcionales de 0 a 150 años), año
  (2000–2099), sexo y tipo de víctima, municipio de hechos, delito, asesor actual, fecha
  desde/hasta, con documentos y con asesor. El filtro Estatus se retiró de esta pestaña.
- **Designaciones**: estatus (activas/inactivas), asunto (AA/RA), asesor, fecha desde/hasta y
  enviado.
- **Asesores**: estatus (activos/inactivos), sexo (hombre/mujer/sin definir) y con designaciones
  activas.

La interfaz valida el rango de fechas, el año numérico y el rango de edades (enteros 0–150; si la
edad mínima es mayor que la máxima muestra «La edad mínima no puede ser mayor que la edad máxima»)
antes de aplicar y avisa con el mensaje de error sin lanzar la petición. **Aplicar filtros** reinicia la página a 1, cierra el panel y recarga
la pestaña conservando la búsqueda básica; **Limpiar filtros** solo borra los filtros avanzados de
la pestaña activa. Los filtros se conservan por pestaña en el `localStorage` del equipo
(`custodia.fud.filtros.fuds`, `custodia.fud.filtros.designaciones` y
`custodia.fud.filtros.asesores`) y se muestran como resumen con opción de limpiarlos; el estado
vacío indica «No hay resultados con los filtros seleccionados.» y ofrece **Limpiar filtros**. La
paginación, las recargas tras guardar/eliminar/documentos y la sincronización offline construyen la
consulta con los filtros activos. Los filtros se envían con los mismos parámetros a la Base FUD y
a la caché local: `year`, `edad_min`, `edad_max` (solo si tienen valor), `sexo_victima`,
`tipovictima`, `municipio_hechos`, `delito`, `asesor`, `fecha_desde`, `fecha_hasta`,
`con_documentos` y `con_asesor` en `/api/v1/fuds` (ya no se envía `status` para FUDs y los datos
antiguos con `status` guardados en `localStorage` se ignoran al normalizar);
`status`, `asunto`, `asesor`, `fecha_desde`, `fecha_hasta` y `enviado` en
`/api/v1/designaciones`; `status`, `sexo` y `con_designaciones` en `/api/v1/asesores`. Por tanto,
se aplican igual en línea y en modo offline sobre la caché local.

### Operación offline del módulo FUD (versión 0.1.34)

El escritorio mantiene un modo local para que el módulo FUD siga siendo utilizable cuando la
PostgreSQL de la Base FUD no es alcanzable. Todo se guarda en el SQLite/SQLCipher local del
equipo:

- **Caché de lecturas (`fud_cache`)**: conserva los datos ya consultados o sincronizados (FUDs,
  designaciones, asesores y documentos). Sin conexión, las listas y los detalles se responden
  desde esta caché.
- **Cola de operaciones (`fud_outbox`)**: las altas, ediciones y eliminaciones realizadas sin
  conexión se encolan como pendientes y la respuesta usa la misma forma que en línea, con `id`
  temporal negativo en las creaciones. La UI las marca como pendientes de sincronizar y muestra el
  aviso **Guardado localmente; pendiente de sincronizar**.
- **Mapa de ids temporales (`fud_id_map`)**: relaciona los ids locales negativos con los ids
  definitivos asignados por PostgreSQL cuando la operación se sincroniza, de modo que las
  operaciones dependientes (por ejemplo, documentos o designaciones de un FUD creado offline) se
  envíen con el id real.
- **Estado de sincronización (`fud_sincronizacion`)**: guarda el estado que expone
  `GET /api/v1/fud/sincronizacion` (`configurada`, `fuera_de_linea`, `pendientes`, `conflictos`,
  `ultimo_error`, `ultima_sync`). `POST /api/v1/fud/sincronizar` procesa la cola y devuelve el
  mismo estado más `sincronizados`.

Al recuperar la conexión, la sincronización se dispara desde el botón **Sincronizar ahora** del
panel FUD o al reintentar operaciones. Los conflictos detectados (por ejemplo, un registro
modificado o eliminado en el servidor) no se sobrescriben: quedan contabilizados en `conflictos` y
descritos en `ultimo_error` para revisión humana. La cola solo procesa operaciones del usuario de
la sesión actual; si otro usuario inicia sesión en el mismo equipo, las operaciones pendientes del
usuario anterior permanecen en espera hasta que ese usuario vuelva a iniciar sesión.

El panel FUD muestra el estado con un indicador visible y accesible: **En línea**, **Sin
conexión** (se muestran datos locales y las altas/ediciones se encolan), **Pendiente de
sincronizar (N)**, **Conflicto de sincronización** o **Error de sincronización** (con el detalle
de `ultimo_error`) y **Sin configurar** cuando la Base FUD aún no se ha configurado.

**Limitación de autenticación**: si la aplicación no puede autenticarse contra la API del
servidor, no es posible iniciar sesión. El modo offline del FUD aplica con una sesión ya iniciada
y cuando la PostgreSQL FUD no es alcanzable (o cuando el módulo ya venía operando en modo local).
No concede permisos nuevos sin sesión y no sustituye la autenticación del servidor.

Verificación de la interfaz: en `desktop/`, `npm run check` (0 errores, 0 advertencias) y
`npm run build` pasan con la versión `0.1.34`. Las pruebas Rust de la capa offline (caché, outbox,
ids temporales y conflictos) son responsabilidad del cambio del backend en `desktop/src-tauri` y
se reportan por separado.

## NetBird para integraciones privadas

La API puede usar un proxy SOCKS5 o HTTP para alcanzar Paperless-ngx o la API de consulta de
expedientes en una red privada. El proxy debe ser **alcanzable desde el contenedor `api`** (red
bridge `interna` del stack). En el sidecar NetBird de este repositorio el proxy SOCKS escucha
solo en `127.0.0.1:1080` del host, por lo que la API en bridge no puede usar
`socks5h://netbird:1080` en ese modo (ver "NetBird como ingreso a la API en LXC sin TUN"). Si
dispone de un proxy alcanzable desde la API (por ejemplo `http://192.168.1.50:3128`, o un SOCKS
en la IP LAN del servidor), configúrelo en **Configuración → NetBird (proxy de salida)**:

1. Capture la URL del proxy, por ejemplo `http://192.168.1.50:3128` o
   `socks5h://192.168.1.50:1080`. Un `socks5h://netbird:1080` solo sirve si existe un proxy
   escuchando en la red `interna` del stack (por ejemplo, un cliente/proxy NetBird publicado en
   esa red o un sidecar con proxy accesible por los contenedores).
2. Active la integración y guarde. La API usará el proxy en Paperless-ngx y en la consulta de
   expedientes; Microsoft To Do no lo usa.
3. Use **Probar conexión** para verificar, a través del proxy, que el servidor alcanza la URL base
   configurada de Paperless-ngx.

No escriba usuario ni contraseña en la URL. Si la integración está inactiva, la API se conecta
directamente como antes.

### Despliegue en intranet o con NetBird

El stack `infra/docker-compose*.yml` incluye un servicio `netbird` opcional (perfil `netbird`).
Se activa solo si `NB_SETUP_KEY` está definido en `infra/.env` y se sincroniza el perfil con
`./preparar-vps.sh` (equivale a `COMPOSE_PROFILES=netbird` o `--profile netbird`):

- **Solo intranet/LAN:** deje `NB_SETUP_KEY=` vacío. `./preparar-vps.sh` limpia
  `COMPOSE_PROFILES` y no arranca el sidecar. Los clientes acceden por DNS/IP interna y TLS
  institucional o CA interna; cada PC debe alcanzar la API, PostgreSQL FUD (`5432`) y RustFS
  (`9000`) por LAN/VPN.
- **Con NetBird:** capture `NB_SETUP_KEY=...` en `infra/.env` y ejecute
  `./preparar-vps.sh`. El script sincroniza `COMPOSE_PROFILES=netbird` y arranca el sidecar;
  también puede ejecutar `docker compose --profile netbird up -d --build` manualmente. En
  Portainer, `./preparar-vps.sh --portainer` agrega `NB_SETUP_KEY` y
  `COMPOSE_PROFILES=netbird` a `portainer.env`; regenere el archivo y actualice las variables
  del stack.

El sidecar `netbird` corre con la red del host (`network_mode: host`, sin `networks`) y actúa
como **punto de ingreso a la API**: recibe el tráfico de los peers NetBird en la IP NetBird del
servidor y lo reenvía por forwarding local a Caddy (`https://<IP NetBird>/health` → 200). No
publica puertos al exterior (`docker port expedientes-netbird-1` no muestra puertos del sidecar)
y el proxy SOCKS local queda en `127.0.0.1:1080` del host. Tampoco conecta por sí solo a las PCs
hacia PostgreSQL FUD o RustFS: si el despliegue completo debe funcionar solo por NetBird, cada PC
necesita el cliente NetBird y ACL/rutas para los puertos necesarios (`443` API, `5432`
PostgreSQL FUD, `9000` RustFS). El módulo FUD se conecta directamente desde el escritorio a
PostgreSQL FUD y RustFS, por lo que cada PC necesita esa ruta y configurar
**Configuración → Base FUD**.

#### NetBird como ingreso a la API en LXC sin TUN

En un VPS Alpine en LXC (Proxmox) no existe `/dev/net/tun` (`mknod /dev/net/tun` devuelve
"Operation not permitted") y NetBird no puede crear la interfaz TUN. Por eso el sidecar debe
cumplir tres requisitos, ya aplicados en los `docker-compose`:

1. **Red del host:** `network_mode: host` y sin `networks` (incompatible con host). El forwarding
   local reenvía al host, así que Caddy debe escuchar en una dirección alcanzable desde él: por
   omisión `BIND_IP=0.0.0.0` (si fija `BIND_IP` solo a la IP LAN, el reenvío local a
   `127.0.0.1:443` no encontrará a Caddy y el ingreso por NetBird fallará).
2. **Modo netstack:** `NB_USE_NETSTACK_MODE: "true"`, para operar sin TUN.
3. **Forwarding local:** `NB_ENABLE_LOCAL_FORWARDING: "true"` y
   `NB_ENABLE_NETSTACK_LOCAL_FORWARDING: "true"`. Sin estas variables, en netstack el contenedor
   **rechaza** las conexiones entrantes a su IP de NetBird (`connection was refused`: `connect to
   100.106.125.107:443 failed: connection was refused`). El proxy SOCKS queda en loopback del
   host con `NB_SOCKS5_LISTENER_ADDRESS: "127.0.0.1"` y `NB_SOCKS5_LISTENER_PORT: "1080"`.

Activación: capture `NB_SETUP_KEY` en `infra/.env` y ejecute `./preparar-vps.sh` (sincroniza
`COMPOSE_PROFILES=netbird` y arranca con `--profile netbird`), o use
`docker compose --profile netbird up -d --build` directamente.

Verificación (la IP entre `<>` es la que asigna NetBird al servidor, p. ej. `100.106.125.107`;
la IP LAN es la del servidor en la red institucional, p. ej. `192.168.1.50`):

```bash
# 1. El sidecar está conectado a la red NetBird
docker exec expedientes-netbird-1 netbird status

# 2. Desde otro peer de la red NetBird: debe responder 200
curl -sk https://<IP NetBird>/health

# 3. Desde la LAN: debe responder 200
curl -sk https://<IP LAN>/health

# 4. Por hostname con la CA interna (validación TLS real)
curl --cacert caddy-root.crt https://<SITIO>/health

# 5. El SOCKS local solo escucha en loopback del host (no 0.0.0.0 ni *)
sudo ss -tlnp | grep ':1080'
```

`ss -tlnp | grep ':1080'` debe mostrar únicamente `127.0.0.1:1080`; si aparece `0.0.0.0:1080` o
`*:1080`, revise las variables del sidecar y recréelo. Como el proxy SOCKS queda en loopback del
host, la API (en la red bridge) no puede usar `socks5h://netbird:1080`: para **Configuración →
NetBird (proxy de salida)** la API necesita un proxy alcanzable desde su red (por ejemplo, un
proxy NetBird en el host publicado en la IP LAN o en la red `interna`); si no lo hay, deje la
integración inactiva.

Los accesos por IP LAN, IP NetBird y hostname usan TLS con la CA interna cuando se configura
`Caddyfile.interno-lan`; ver
[TLS con CA interna de Caddy](#tls-con-ca-interna-de-caddy-lan--netbird-caddyfileinterno-lan).

Para desactivar NetBird, deje `NB_SETUP_KEY=` vacío y ejecute `./preparar-vps.sh`; el script
quita `COMPOSE_PROFILES` y elimina el contenedor `netbird`
(`docker compose --profile netbird rm -sf netbird`). En Portainer elimine `NB_SETUP_KEY` y
`COMPOSE_PROFILES` del stack y actualícelo.

## Coexistencia con Portainer

Portainer usa por omisión **9443** (interfaz), **8000** (Edge) y opcionalmente **9000**; este
stack solo necesita **80** y **443**. Compruebe quién tiene los puertos:

```bash
sudo ss -tlnp | grep -E ':80|:443|:8000|:9443'
docker ps --format 'table {{.Names}}\t{{.Ports}}'
```

Si Portainer está publicado en 443, cámbielo a `127.0.0.1:9443:9443` y acceda por túnel SSH; así
Caddy puede quedarse con 80/443.

**Los puertos publicados por Docker no pasan por las reglas de UFW.** Docker crea sus propias
cadenas de iptables, así que `ufw deny 8000` no cierra un puerto publicado con `-p`. Para los
puertos de administración:

- **9443 (UI de Portainer):** publíquelo solo en `127.0.0.1` en el Compose de Portainer
  (`127.0.0.1:9443:9443`) y acceda por túnel SSH:
  `ssh -L 9443:127.0.0.1:9443 deploy@VPS`, luego `https://127.0.0.1:9443`.
- **8000 (Edge):** elimínelo del Compose de Portainer si no usa Edge. Si lo usa, restrínjalo en el
  firewall del proveedor o en la cadena `DOCKER-USER`.
- **80/443:** deben ser alcanzables para Let's Encrypt y los clientes. Si la instalación es solo
  LAN/VPN, fije `BIND_IP` a la IP institucional del servidor; así Docker no los publica en todas
  las interfaces.

No abra 3000 ni 5432: la API y PostgreSQL no se publican y no deben hacerlo.

### Preparar imagen y variables

Los stacks Git de Portainer clonan el repositorio dentro de su contenedor. Por eso **no son
fiables** los montajes relativos (`./Caddyfile`, `./certs`) ni la compilación de la imagen desde
`../server`. Este proyecto usa un stack específico con:

- imagen de API ya construida en el host;
- rutas **absolutas** para el Caddyfile y los certificados.

```bash
cd /opt/expedientes/almacen/infra     # ajuste la ruta de su clon
git pull
docker compose -f docker-compose.yml build --pull --no-cache api
chmod +x preparar-vps.sh verificar-tls.sh
./preparar-vps.sh --portainer --sitio 129-121-117-177.sslip.io
```

El script crea `infra/portainer.env` con permisos `600`, sin levantar contenedores. Incluye
`API_IMAGE`, `CADDYFILE` y `CERTS_DIR` con rutas absolutas, además de secretos y `SITIO`. No lo
versione ni lo deje en el servidor después de cargarlo en Portainer.

### Crear o actualizar el stack

1. *Stacks* → *Add stack* → **Repository**.
2. Repositorio y rama; **Compose path**: `infra/docker-compose.portainer.yml`.
3. **Nombre del stack**: `expedientes` (así coincide con el proyecto de `docker compose`).
4. *Environment variables* → cargue `portainer.env` o copie sus claves.
5. *Deploy the stack*.

Portainer no compila la API en este flujo: usa la imagen local construida en el paso anterior. Si
la imagen no existe en el host, el servicio `api` no arranca; construya y etiquete la imagen antes
de desplegar. Este flujo supone que Portainer administra el Docker del **mismo VPS**; con un
entorno remoto, publique `API_IMAGE` en un registro accesible desde ese host.

### Error `GLIBC_2.39 not found`

Si al iniciar la API aparece:

```text
/usr/local/bin/expedientes-api: /lib/x86_64-linux-gnu/libc.so.6:
version `GLIBC_2.39' not found
```

el binario se compiló con una glibc más nueva que la de la imagen final. El `Dockerfile` fija el
builder a `rust:1.90-slim-bookworm` para que coincida con `debian:bookworm-slim`. Reconstruya la
imagen sin caché y sin copiar binarios compilados en el host:

```bash
cd /opt/expedientes/almacen/infra
git pull
docker compose build --pull --no-cache api
docker compose up -d api
docker compose logs --tail=50 api
```

La API debe aplicar las migraciones pendientes al iniciar. Verifique que la ruta nueva responda
401 (y no 404):

```bash
curl -k -o /dev/null -w "%{http_code}\n" \
  -X POST https://129-121-117-177.sslip.io/api/v1/admin/backup
```

Mantenga actualizado el clon del host (`git pull`) antes de *Update the stack*: las rutas absolutas
de Caddy apuntan a ese clon. Un cambio de `CADDYFILE` o `CERTS_DIR` no se aplica hasta recrear
Caddy. Este flujo está pendiente de verificación en el VPS.

### Verificar TLS

Desde el VPS, en `infra`:

```bash
bash ./verificar-tls.sh
```

El diagnóstico lee el `SITIO` efectivo del contenedor, revisa el archivo montado, la configuración
efectiva, el puerto 443, el saludo TLS y el certificado. Usa Docker directamente, sin exigir el
plugin `docker compose`.

Salidas: `0` TLS correcto; `1` configuración o TLS local; `2` acceso externo; `3` modo HTTP sin
cifrado. Si informa `auto_https off` o un sitio `:80`, el contenedor conserva una configuración
anterior (por ejemplo, `Caddyfile.http`). Corrija el valor en Portainer y use *Update the stack*;
como alternativa temporal desde el host:

```bash
docker compose up -d --force-recreate caddy
```

Use `--sin-externo` si el proveedor no permite hairpin NAT desde el VPS hacia su IP pública.
Si el stack no se llama `expedientes`, agregue `--proyecto NOMBRE`.

### Operación con Portainer

- Los comandos `docker compose` de `infra` operan sobre el mismo stack si se llama `expedientes`.
  Si usó otro nombre, agregue `-p NOMBRE` o exporte `COMPOSE_PROJECT_NAME`.
- Cuando Portainer administra el stack, las variables efectivas son las de la UI, no las de
  `infra/.env`. Un comando por SSH puede corregir el contenedor de forma temporal, pero la
  siguiente actualización desde Portainer puede revertirlo.
- Programe los respaldos por SSH y cron (`backup/backup.sh`); no dependa del contenedor de
  Portainer para conservar copias. Además, el administrador puede generar un respaldo bajo demanda
  desde **Administración → Respaldo de la base de datos**: la API ejecuta
  `pg_dump --format=custom` y entrega un archivo `.dump` que se guarda en el equipo del usuario.
  La imagen de la API incluye `postgresql-client-17`; restaure con `pg_restore`.
- Además del script, el administrador puede restaurar un `.dump` desde **Administración → Restaurar
  base de datos**: selecciona el archivo (cabecera `PGDMP`, máximo 512 MiB), escribe `RESTAURAR`
  para confirmar y el escritorio envía el binario a `POST /api/v1/admin/restaurar`
  (`application/octet-stream`). Reemplaza toda la base operativa (incluidas sesiones y bitácora),
  no toca la base FUD externa ni RustFS, puede tardar varios minutos y requiere ventana de
  mantenimiento y un respaldo previo; si la sesión se invalida, vuelva a iniciar sesión. Si la API
  no está disponible, use `restore/restore.sh` por SSH como alternativa.
- Antes de *Update the stack*, ejecute un respaldo. Las migraciones se aplican al iniciar la API y
  `restore/restore.sh` permite volver al respaldo previo si una falla.

## Arranque

```bash
cd /opt/expedientes/infra
docker compose up -d --build
docker compose ps
curl --cacert certs/raiz-institucional.crt "https://$(grep '^SITIO=' .env | cut -d= -f2)/health"
```

Solo Caddy publica puertos. PostgreSQL y la API quedan en la red interna de contenedores.

## Cuentas iniciales

```bash
# Solo para la puesta en marcha; crea cuentas y expedientes ficticios.
docker compose exec api /usr/local/bin/seed_demo
```

Las cuentas de demostración usan una contraseña conocida y `debe_cambiar_password = true`.
Cámbielas desde la aplicación en el primer acceso y elimine los expedientes `DEMO-*` si no los
necesita. Para una instalación real, cree el administrador con el rol `ADMINISTRADOR` y asigne
los demás usuarios desde el panel de administración.

## Clientes

1. Instale el paquete `Custodia CradSystem` (NSIS) generado con `npm run tauri build`.
2. Instale la CA institucional en el almacén de certificados de Windows.
3. En la pantalla de acceso, la dirección viene precargada con `https://129-121-117-177.sslip.io`; cámbiela si su instalación usa otro nombre o HTTP.
4. Verifique el estado `En línea` y realice una búsqueda de expedientes.

La dirección del servidor se guarda en la base local del equipo, no en el instalador.

### Actualizaciones firmadas del escritorio

La versión `0.1.1` fue la primera con el updater de Tauri. Una instalación anterior requiere
**una instalación manual única**; a partir de `0.1.4` la aplicación revisa al iniciar y cada 6
horas.

La llave pública está en `desktop/src-tauri/tauri.conf.json`. La privada **no se versiona**:

```bash
cd desktop
npx tauri signer generate --ci -w ~/.tauri/custodia-updater.key
```

Compile y firme con la llave privada:

```bash
export TAURI_SIGNING_PRIVATE_KEY="$HOME/.tauri/custodia-updater.key"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
npm run tauri build
```

Genere el manifiesto y copie los artefactos:

```bash
powershell -ExecutionPolicy Bypass -File scripts/publicar-actualizacion.ps1 \
  -Version 0.1.34 \
  -Notas "Módulo FUD de escritorio (0.1.34)" \
  -BaseUrl https://129-121-117-177.sslip.io
```

La API sirve `infra/updates` en `/updates`; el Compose monta ese directorio como
`${UPDATES_DIR:-./updates}`. En Portainer, `preparar-vps.sh --portainer` genera la ruta absoluta.
Suba `latest.json`, el `.exe` y el `.exe.sig` al VPS.

No publique un manifiesto sin firma: el updater rechaza el artefacto. Si necesita detener una
actualización, retire `latest.json`; la aplicación seguirá funcionando y reintentará más tarde.

### Integración continua y release

`.github/workflows/ci.yml` ejecuta las pruebas del servidor con PostgreSQL 17 y las del escritorio
en Windows. `.github/workflows/release-escritorio.yml` se activa con un tag `desktop-vX.Y.Z` y
genera el NSIS firmado y `latest.json`.

Configure en GitHub los secretos `TAURI_SIGNING_PRIVATE_KEY` y
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, y la variable `UPDATE_BASE_URL`. El workflow deja el paquete
como artefacto descargable; cópielo a `infra/updates` en el VPS. No guarde la llave privada en el
repositorio.

## Actualización

```bash
cd /opt/expedientes
git pull
cd infra
chmod +x backup/backup.sh
./backup/backup.sh
docker compose up -d --build
```

Si el despliegue usa el sidecar NetBird y cambió el compose o sus variables, ejecute
`docker compose --profile netbird up -d --build` (o `./preparar-vps.sh`). Si cambió `CADDYFILE`,
`SITIO`, `IP_LAN` o `IP_NETBIRD`, recree Caddy con
`docker compose up -d --force-recreate caddy`.

### Contraseña de PostgreSQL desincronizada

Si cambió `POSTGRES_PASSWORD` en `infra/.env` sobre un volumen `pgdata` ya inicializado, el
volumen conserva la contraseña anterior y la API entra en bucle con
`password authentication failed for user "expedientes"`. Cambiar `.env` o recrear los
contenedores no actualiza el rol ya creado. Alinee la contraseña del rol con la de `.env`:

```bash
cd /opt/expedientes/infra
chmod +x sincronizar-password-db.sh
./sincronizar-password-db.sh
docker compose up -d --force-recreate api
```

El script lee `POSTGRES_USER`, `POSTGRES_PASSWORD` y `POSTGRES_DB` de `infra/.env`, ejecuta
`ALTER ROLE ... WITH PASSWORD` dentro del servicio `postgres` (SQL por STDIN; la contraseña no
aparece en argumentos ni en la salida) y no modifica el esquema ni las migraciones. En un stack
administrado por Portainer, las variables efectivas son las de la UI: alinee `infra/.env` con
esos valores (o ejecute el script en el host con el mismo `.env` del stack) antes de recrear la
API.

En la versión 0.1.34, reconstruya y recree la API para retirar las rutas FUD del servidor y aplicar las migraciones `0026_fud_permisos.sql` y `0027_fud_imprimir.sql` (el arranque de la API las ejecuta). Los usuarios deben cerrar sesión y volver a entrar para recibir los permisos FUD actualizados. El instalador 0.1.34 del escritorio se publica por separado con `scripts/publicar-actualizacion.ps1` y requiere en cada PC acceso directo a PostgreSQL FUD y RustFS (LAN/NetBird), configuración en **Configuración → Base FUD** y Edge o Chromium para generar el PDF.

Las migraciones se aplican al iniciar la API. Si una migración falla, la API no arranca y el
`restore/restore.sh` permite volver al respaldo previo.

## Operación sin internet

El servidor no requiere internet público. Los clientes solo necesitan alcanzar `SITIO` por LAN o
VPN. Si el servidor no está disponible, los clientes conservan su caché y el outbox; las
confirmaciones de custodia, entrega, devolución y permisos quedan bloqueadas hasta reconectar.

## Verificación posterior

- `GET /health` responde `{"ok":true}` a través de TLS.
- Un usuario sin permisos recibe 403.
- La bitácora `auditoria` registra el acceso.
- `./backup/backup.sh` produce un `.dump` y la restauración se prueba en un entorno separado.
