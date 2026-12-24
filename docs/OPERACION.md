# Operación y contingencia

## Rutina diaria

| Actividad | Comando / lugar |
|---|---|
| Estado de servicios | `docker compose ps` |
| Salud de la API | `set -a; . ./.env; set +a; curl -fsS "https://$SITIO/health"` |
| Diagnóstico TLS | `bash ./verificar-tls.sh` (lee el `SITIO` del contenedor; no depende de `.env`) |
| Logs de la API | `docker compose logs -f api` |
| Logs del proxy | `infra/caddy_data` → `access.log` (rotación 10 MiB, 10 archivos) |
| Pedidos y entregas | Panel «Inicio» de la aplicación |
| Conflictos de sincronización | Botón «conflictos» en la barra superior |

En un stack administrado por Portainer, las variables efectivas están en la UI del stack, no
necesariamente en `infra/.env`. El diagnóstico TLS consulta el contenedor en ejecución.

## Respaldos

```bash
cd /opt/expedientes/infra
chmod +x backup/backup.sh restore/restore.sh
./backup/backup.sh
```
- Salida: `infra/backup/salidas/expedientes_<UTC>.dump` (formato custom de PostgreSQL).
- Retención: `RETENCION_DIAS` (30 por omisión).
- Programe con cron, por ejemplo a las 02:00 y 14:00:

```cron
0 2,14 * * * cd /opt/expedientes/infra && bash ./backup/backup.sh >> backup/registro.log 2>&1
```

Copie los respaldos fuera del servidor (almacenamiento institucional). Un respaldo que solo vive
en el mismo disco no protege contra fallo de hardware.

## Limpieza de inventario (mantenimiento)

Para empezar de cero antes de cargar el inventario real:

```bash
cd /opt/expedientes/infra
chmod +x backup/backup.sh mantenimiento/limpiar-expedientes.sh
./mantenimiento/limpiar-expedientes.sh
```

Pide escribir `BORRAR`, crea un respaldo previo y luego vacía:

- expedientes, pedidos, renglones, reservas, entregas, acuses, custodias
- movimientos, descartes, devoluciones, transferencias e incidencias
- eventos de sincronización y claves de idempotencia (para que los clientes
  reciban un snapshot vacío)

**Conserva** usuarios, roles, permisos, ubicaciones y la bitácora de auditoría.

Después de la limpieza, cada cliente debe pulsar **Sincronizar**; al detectar un
cursor inválido pedirá el snapshot y borrará su caché local de expedientes.

## Restauración (probada)

### Desde Administración (aplicación de escritorio)

1. Genere antes un respaldo actual y trabaje en una ventana de mantenimiento.
2. En **Administración → Restaurar base de datos** (permiso `admin:backup`) pulse **Seleccionar
   archivo .dump** y elija el archivo (cabecera `PGDMP`, máximo 512 MiB). La interfaz muestra
   nombre, tamaño y fecha de selección; **Quitar** limpia la selección.
3. Pulse **Restaurar base de datos**, revise la advertencia en el modal y escriba `RESTAURAR` para
   habilitar la confirmación. La operación reemplaza **toda la base operativa actual** (incluidas
   sesiones y bitácora); no incluye la base FUD externa ni los archivos de RustFS. Puede tardar
   varios minutos: no cierre la aplicación mientras muestra «Restaurando base de datos…».
4. Al terminar, verifique `/health`, el inicio de sesión y la bitácora. Si la sesión se invalida,
   cierre sesión y vuelva a iniciar sesión.

### Por SSH (`restore/restore.sh`, alternativa)

```bash
cd /opt/expedientes/infra
./restore/restore.sh backup/salidas/expedientes_20260101T030000Z.dump
```

El script pide confirmación, crea un respaldo previo, detiene la API, recrea la base y restaura.
Después verifique `/health`, el inicio de sesión y la bitácora.

## Contingencia sin servidor

1. La aplicación muestra `Sin conexión` y cuenta los pendientes.
2. Se pueden consultar expedientes ya sincronizados y crear pedidos que quedan en el outbox.
3. **No** se puede confirmar custodia, entrega, devolución ni permiso sin servidor.
4. Al volver la conexión, pulse «Sincronizar»; el push es idempotente y no duplica pedidos.
5. Si el servidor rechaza una operación, aparecerá como conflicto; requiere revisión humana.

## Incidentes

| Síntoma | Revisión |
|---|---|
| 401 generalizado | Reloj del servidor, expiración de sesión, `JWT_SECRET` cambiado |
| 403 en un rol | Permisos del rol en `/admin/roles` |
| 429 al iniciar sesión | Bloqueo por intentos fallidos (15 min) |
| 500 al preparar | Revisar logs de la API y restricciones de custodia/reserva |
| La API no arranca | Migración fallida; restaurar respaldo y revisar `docker compose logs api` |

## Rotación de secretos

- `POSTGRES_PASSWORD`: cambiar `.env` no actualiza la contraseña de un volumen PostgreSQL ya
  inicializado; si no se alinea, la API entra en bucle con
  `password authentication failed for user "expedientes"`. Actualizar `infra/.env` y ejecutar
  `./sincronizar-password-db.sh` (lee la contraseña de `.env`, la envía a psql por STDIN y no la
  imprime), luego recrear la API con `docker compose up -d --force-recreate api`. No modifica
  esquema ni migraciones. En Portainer, use el mismo valor que el stack tenga en la UI.
- `JWT_SECRET`: invalida todos los accesos; los usuarios deben volver a iniciar sesión (el refresh
  también deja de servir). Programar en ventana de mantenimiento.

## Capacidad

El sistema está dimensionado para ~20 usuarios y decenas de miles de expedientes. Los índices
cubren búsqueda por número, pedidos por solicitante, movimientos y eventos de sincronización.
Si el volumen crece, revisar `pg_stat_statements` antes de añadir índices.
