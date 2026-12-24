#!/usr/bin/env bash
# Sincroniza la contraseña del rol de PostgreSQL con POSTGRES_PASSWORD de infra/.env.
#
# Cuándo usarlo:
#   Si cambió POSTGRES_PASSWORD en infra/.env sobre un volumen pgdata ya
#   inicializado, PostgreSQL conserva la contraseña anterior y la API entra en
#   bucle con: password authentication failed for user "expedientes".
#   Este script ejecuta ALTER ROLE dentro del servicio postgres para alinear la
#   contraseña del rol con la de .env. No modifica el esquema ni las migraciones.
#
# Uso:
#   ./sincronizar-password-db.sh
#   docker compose up -d --force-recreate api
#
# La contraseña se envía a psql por STDIN (nunca como argumento de proceso) y
# no se imprime en la salida.
set -euo pipefail

cd "$(dirname "$0")"

if [ ! -f .env ]; then
    echo "ERROR: no existe infra/.env. Copie .env.example a .env y configure" >&2
    echo "POSTGRES_USER, POSTGRES_PASSWORD y POSTGRES_DB antes de ejecutar este script." >&2
    exit 1
fi

if ! command -v docker >/dev/null 2>&1; then
    echo "ERROR: no se encontró docker en el sistema." >&2
    exit 1
fi

if ! docker compose version >/dev/null 2>&1; then
    echo "ERROR: falta el plugin 'docker compose'." >&2
    exit 1
fi

# Lee una variable de .env sin ejecutar el archivo y sin imprimir su valor.
valor() {
    sed -n "s/^$1=//p" .env | tail -1 | tr -d '\r'
}

usuario="$(valor POSTGRES_USER)"
password="$(valor POSTGRES_PASSWORD)"
base="$(valor POSTGRES_DB)"

falta=0
if [ -z "$usuario" ]; then
    echo "ERROR: POSTGRES_USER está vacío en infra/.env" >&2
    falta=1
fi
if [ -z "$password" ]; then
    echo "ERROR: POSTGRES_PASSWORD está vacío en infra/.env" >&2
    falta=1
fi
if [ -z "$base" ]; then
    echo "ERROR: POSTGRES_DB está vacío en infra/.env" >&2
    falta=1
fi
if [ "$falta" -ne 0 ]; then
    exit 1
fi

if [ -z "$(docker compose ps -q postgres 2>/dev/null || true)" ]; then
    echo "ERROR: el servicio postgres no está corriendo en este stack." >&2
    echo "Inícielo primero con: docker compose up -d postgres" >&2
    exit 1
fi

# Escape de identificador (comillas dobles duplicadas) y de literal SQL
# (comillas simples duplicadas). El SQL viaja por STDIN, no por argv.
comilla_doble='"'
comilla_simple="'"
usuario_sql="${usuario//$comilla_doble/$comilla_doble$comilla_doble}"
password_sql="${password//$comilla_simple/$comilla_simple$comilla_simple}"

sql="ALTER ROLE \"${usuario_sql}\" WITH PASSWORD '${password_sql}';"

echo "Sincronizando la contraseña del rol '$usuario' en la base '$base'..."
echo "(La contraseña y el SQL no se muestran en la salida.)"

resultado=0
set +e
printf '%s\n' "$sql" | docker compose exec -T postgres \
    psql -U "$usuario" -d "$base" -v ON_ERROR_STOP=1 -q >/dev/null 2>&1
resultado=$?
set -e

if [ "$resultado" -ne 0 ]; then
    echo "ERROR: psql no pudo actualizar la contraseña del rol '$usuario' en la base '$base'" >&2
    echo "(código de salida $resultado; salida omitida para no exponer la contraseña)." >&2
    echo "Revise 'docker compose ps' y 'docker compose logs --tail=50 postgres'." >&2
    exit 1
fi

echo "Contraseña del rol '$usuario' en la base '$base' actualizada correctamente."
echo "El esquema y las migraciones no se modificaron."
echo "Recrea la API para que use la nueva cadena de conexión de .env:"
echo "  docker compose up -d --force-recreate api"
