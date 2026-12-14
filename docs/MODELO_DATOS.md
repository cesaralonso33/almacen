# Modelo de datos

Migraciones en `server/migrations` (SQLx, aplicadas al iniciar la API).

## Tablas principales

| Tabla | Propósito | Restricciones clave |
|---|---|---|
| `usuarios` | Cuentas | correo único sin distinguir mayúsculas |
| `roles`, `permisos`, `rol_permisos`, `usuario_roles` | RBAC | una asignación activa por usuario y rol |
| `dispositivos`, `sesiones` | Equipos y refresh tokens | hash de refresh único; revocación |
| `ubicaciones` | EDIFICIO → AREA → ESTANTE → CAJA | trigger de jerarquía; código único por padre |
| `expedientes` | Inventario físico | número único global; versión |
| `pa_folios`, `pa_registros` | Módulo P.A. | folio anual, datos personales y PDF; borrado lógico |
| `darfes`, `darfe_documentos` | Módulo DARFES | CRUD, documentos por campo, depósito validado, canastas y campos libres |
| `integraciones` | API de expedientes y Paperless-ngx | configuración solo del Administrador; los tokens no se devuelven |
| `pedidos`, `pedido_items` | Solicitudes | un expediente por pedido |
| `reservas` | Bloqueo temporal de preparación | una activa por expediente; vencimiento |
| `entregas`, `acuses` | Despacho y acuse | un acuse por entrega |
| `custodias` | Custodia oficial | **una activa por expediente** (índice parcial) |
| `descartes`, `motivos_descarte` | No atención de renglones | motivo catalogado; `OTRO` exige detalle |
| `devoluciones` | Devolución en dos pasos | una solicitud activa por expediente |
| `transferencias` | Cambio directo de custodio | una solicitud activa por expediente |
| `movimientos` | Historial operativo por expediente | — |
| `auditoria` | Bitácora | append-only por reglas |
| `sync_events`, `sync_devices` | Sincronización | secuencia monotónica; inmutables |
| `operaciones_idempotentes` | Reintentos seguros | PK (clave, dispositivo) |

### DARFES

- `darfes` guarda número, fecha, nombre, expediente, registro, banco, CURP, RFC, teléfono, correo,
  descripción, monto, número de cuenta, tipo (`CANASTA` o `REEMBOLSO`), estatus, campos adicionales
  JSONB y borrado lógico. Los antiguos textos `estado_cuenta` e `identificacion` se conservan en la
  tabla por historial, pero ya no se capturan ni se exponen.
- `folio_formato` y `folio_anio` guardan el folio del recibo asignado una sola vez por DARFE.
  `darfe_folios` lleva el consecutivo por año y reinicia en 557 al comenzar un año nuevo.
  `formato_fecha` conserva el mes y año con los que se emitió el recibo. El administrador puede
  reasignar el folio de un DARFE; la base impide repetirlo dentro del mismo año. También puede
  quitarlo: se limpian `folio_formato`, `folio_anio` y `formato_fecha`, el consecutivo no se
  reutiliza y la siguiente descarga asigna un folio nuevo.
- `tipo` admite `CANASTA`, `REEMBOLSO`, `APOYO PARA VIÁTICOS`, `MEDICAMENTO`, `OTRAS AYUDAS`,
  `VIATICOS`, `AYUDAS EN MATERIA DE SALUD`, `GASTOS DE TRASLADO, HOSPEDAJE (VIATICOS)` y
  `GASTOS FUNERARIOS`. El número de DARFE es único para todos los tipos salvo `CANASTA`, cuyos tres
  registros lo comparten.
- El número de DARFE es único entre los reembolsos activos. Los tres registros de una canasta
  comparten número y se agrupan por `grupo_canasta` + `item_canasta` (índice único parcial).
- `darfe_documentos` almacena un archivo por campo (`CURP`, `RFC`, `REGISTRO`, `IDENTIFICACION`,
  `ESTADO_CUENTA`, `DEPOSITO`, `ESCRITO_LIBRE`) como `bytea` (máximo 8 MiB). Para `DEPOSITO` guarda
  `datos_extraidos` y `coincide`, resultado de comparar cuenta, monto y nombre del PDF contra lo
  capturado.
- El listado se ordena por `creado_en` descendente; el índice parcial `darfes_creado_en`
  (`0014`) sostiene ese orden.
- Cada edición de un DARFE registra en `auditoria` (entidad `darfes`) el detalle `campos` con el
  valor anterior y nuevo de cada campo modificado, además del actor, fecha, dispositivo e IP. El
  índice `auditoria_entidad_fecha_idx` (`0022`) sostiene la consulta del historial por DARFE; el
  permiso `darfes:auditoria` es exclusivo del administrador.

## Estados

- **Pedido** (derivado): `PENDIENTE`, `EN_PROCESO`, `PARCIAL`, `COMPLETADO`, `CANCELADO`.
- **Renglón**: `PENDIENTE`, `RESERVADO`, `PREPARADO`, `EN_ENTREGA`, `ENTREGADO`, `DESCARTADO`,
  `CANCELADO`.
- **Entrega**: `PREPARADA`, `DESPACHADA`, `RECIBIDA`, `CANCELADA`, `INCIDENCIA`.
- **Expediente**: `ALMACEN`, `EN_CUSTODIA`, `NO_LOCALIZADO`.
- **Devolución**: `SOLICITADA`, `CONFIRMADA`, `CANCELADA`.
- **Transferencia**: `SOLICITADA`, `ACEPTADA`, `RECHAZADA`, `CANCELADA`.

## Invariantes

1. Una sola custodia activa por expediente.
2. Una sola reserva activa por expediente y una sola devolución o transferencia en curso.
3. La custodia cambia solo con acuse autenticado (recepción, devolución o transferencia aceptada).
4. Un descarte no borra el expediente ni el historial.
5. La auditoría y los eventos de sincronización no se modifican ni se borran.
6. El pedido no puede cancelarse con renglones entregados o en tránsito.
7. Una transferencia exige origen y destino distintos.
8. Al registrar un expediente, el creador queda como custodio inicial; solo lo pierde con una
   devolución confirmada por el almacén o una transferencia aceptada.
9. El número se normaliza a 8 caracteres antes de la primera barra, rellenando con ceros a la
   izquierda; la unicidad es global y se evalúa sobre el valor normalizado.
