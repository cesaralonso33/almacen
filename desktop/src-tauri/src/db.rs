//! Base local SQLite del escritorio: proyecciones autorizadas, outbox y estado de sincronización.
//!
//! Todo el esquema se versiona con `PRAGMA user_version` para poder migrar instalaciones
//! existentes sin perder datos ni operaciones pendientes.

use std::fs;
use std::path::Path;

use rusqlite::Connection;

pub const VERSION_ESQUEMA: i64 = 6;

pub fn abrir(ruta: &Path) -> Result<Connection, String> {
    let clave = crate::seguridad::clave_sqlite()?;
    abrir_con_clave(ruta, &clave)
}

pub fn abrir_con_clave(ruta: &Path, clave: &str) -> Result<Connection, String> {
    if ruta.exists() && es_sqlite_plano(ruta)? {
        migrar_plano_a_cifrado(ruta, clave)?;
    }

    let mut conexion = Connection::open(ruta).map_err(|error| error.to_string())?;
    aplicar_clave(&conexion, clave)?;
    validar_clave(&conexion)?;
    migrar(&mut conexion).map_err(|error| error.to_string())?;
    Ok(conexion)
}

fn es_sqlite_plano(ruta: &Path) -> Result<bool, String> {
    let bytes = fs::read(ruta).map_err(|error| error.to_string())?;
    Ok(bytes.starts_with(b"SQLite format 3\0"))
}

fn aplicar_clave(conexion: &Connection, clave: &str) -> Result<(), String> {
    let escapada = clave.replace('\'', "''");
    conexion
        .execute_batch(&format!("PRAGMA key = '{escapada}';"))
        .map_err(|error| format!("No se pudo aplicar la clave local: {error}"))
}

fn validar_clave(conexion: &Connection) -> Result<(), String> {
    conexion
        .query_row("SELECT count(*) FROM sqlite_master", [], |fila| fila.get::<_, i64>(0))
        .map(|_| ())
        .map_err(|_| "La base local está cifrada con otra clave o está dañada".to_string())
}

/// Convierte una base SQLite antigua, sin cifrar, a SQLCipher.
/// La copia plana se elimina al verificar que la nueva base abre correctamente.
fn migrar_plano_a_cifrado(ruta: &Path, clave: &str) -> Result<(), String> {
    let temporal = ruta.with_extension("sqlite.tmp");
    let respaldo = ruta.with_extension("sqlite.plain.bak");
    let _ = fs::remove_file(&temporal);
    let _ = fs::remove_file(&respaldo);

    let plano = Connection::open(ruta).map_err(|error| error.to_string())?;
    let ruta_temporal = temporal.to_string_lossy().replace('\'', "''");
    let clave_sql = clave.replace('\'', "''");
    plano
        .execute_batch(&format!(
            "ATTACH DATABASE '{ruta_temporal}' AS cifrada KEY '{clave_sql}';"
        ))
        .map_err(|error| format!("No se pudo crear la base cifrada: {error}"))?;
    plano
        .execute_batch("SELECT sqlcipher_export('cifrada');")
        .map_err(|error| format!("No se pudo exportar la base local: {error}"))?;

    let version: i64 = plano
        .query_row("PRAGMA user_version", [], |fila| fila.get(0))
        .map_err(|error| error.to_string())?;
    plano
        .execute_batch(&format!("PRAGMA cifrada.user_version = {version};"))
        .map_err(|error| error.to_string())?;
    plano
        .execute_batch("DETACH DATABASE cifrada;")
        .map_err(|error| error.to_string())?;
    drop(plano);

    let verificacion = Connection::open(&temporal).map_err(|error| error.to_string())?;
    aplicar_clave(&verificacion, clave)?;
    validar_clave(&verificacion)?;
    drop(verificacion);

    fs::rename(ruta, &respaldo).map_err(|error| error.to_string())?;
    if let Err(error) = fs::rename(&temporal, ruta) {
        let _ = fs::rename(&respaldo, ruta);
        return Err(format!("No se pudo activar la base cifrada: {error}"));
    }
    let _ = fs::remove_file(&respaldo);
    Ok(())
}

#[cfg(test)]
pub fn abrir_en_memoria() -> rusqlite::Result<Connection> {
    let mut conexion = Connection::open_in_memory()?;
    migrar(&mut conexion)?;
    Ok(conexion)
}

pub fn migrar(conexion: &mut Connection) -> rusqlite::Result<()> {
    // En bases en memoria WAL no aplica; se ignora el resultado.
    let _ = conexion.pragma_update(None, "journal_mode", "WAL");
    let _ = conexion.pragma_update(None, "foreign_keys", "ON");

    let version: i64 = conexion.query_row("PRAGMA user_version", [], |fila| fila.get(0))?;

    if version < 1 {
        aplicar_v1(conexion)?;
    }
    if version < 2 {
        aplicar_v2(conexion)?;
    }
    if version < 3 {
        aplicar_v3(conexion)?;
    }
    if version < 4 {
        aplicar_v4(conexion)?;
    }
    if version < 5 {
        aplicar_v5(conexion)?;
    }
    if version < 6 {
        aplicar_v6(conexion)?;
    }
    conexion.pragma_update(None, "user_version", VERSION_ESQUEMA)?;

    Ok(())
}

fn columna_existe(
    conexion: &Connection,
    tabla: &str,
    columna: &str,
) -> rusqlite::Result<bool> {
    let mut sentencia = conexion.prepare(&format!("PRAGMA table_info({})", ident_sql(tabla)))?;
    let filas = sentencia.query_map([], |fila| fila.get::<_, String>(1))?;
    for nombre in filas {
        if nombre? == columna {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ident_sql(nombre: &str) -> String {
    format!("\"{}\"", nombre.replace('"', "\"\""))
}

/// Migración v6: configuración de documentos en RustFS (S3 compatible).
/// Se usa `ALTER TABLE` sólo para las columnas ausentes, de modo que una base
/// v5 conserva íntegra la configuración PostgreSQL existente.
fn aplicar_v6(conexion: &mut Connection) -> rusqlite::Result<()> {
    let columnas: &[(&str, &str)] = &[
        ("s3_endpoint", "TEXT NOT NULL DEFAULT ''"),
        ("s3_bucket", "TEXT NOT NULL DEFAULT ''"),
        ("s3_access_key", "TEXT NOT NULL DEFAULT ''"),
        ("s3_secret_key", "TEXT NOT NULL DEFAULT ''"),
        ("s3_region", "TEXT NOT NULL DEFAULT 'us-east-1'"),
        (
            "s3_path_style",
            "INTEGER NOT NULL DEFAULT 1 CHECK (s3_path_style IN (0, 1))",
        ),
        (
            "s3_activo",
            "INTEGER NOT NULL DEFAULT 0 CHECK (s3_activo IN (0, 1))",
        ),
    ];
    for (columna, definicion) in columnas {
        if !columna_existe(conexion, "configuracion_fud", columna)? {
            conexion.execute_batch(&format!(
                "ALTER TABLE configuracion_fud ADD COLUMN {} {};",
                ident_sql(columna),
                definicion
            ))?;
        }
    }
    Ok(())
}

fn aplicar_v5(conexion: &mut Connection) -> rusqlite::Result<()> {
    conexion.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS fud_documento_archivo (
            documento_id   INTEGER PRIMARY KEY,
            fud_id         INTEGER NOT NULL,
            nombre         TEXT NOT NULL,
            mime           TEXT NOT NULL,
            tamano         INTEGER NOT NULL CHECK (tamano > 0),
            contenido      BLOB NOT NULL,
            creado_en      TEXT NOT NULL DEFAULT (datetime('now')),
            actualizado_en TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS fud_documento_archivo_fud
            ON fud_documento_archivo (fud_id);
        "#,
    )
}

fn aplicar_v4(conexion: &mut Connection) -> rusqlite::Result<()> {
    conexion.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS fud_cache (
            entidad        TEXT NOT NULL,
            id             INTEGER NOT NULL,
            padre_id       INTEGER,
            datos          TEXT NOT NULL,
            actualizado_en TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (entidad, id)
        );
        CREATE INDEX IF NOT EXISTS fud_cache_padre
            ON fud_cache (entidad, padre_id);

        CREATE TABLE IF NOT EXISTS fud_outbox (
            id             INTEGER PRIMARY KEY AUTOINCREMENT,
            operacion_id   TEXT NOT NULL UNIQUE,
            usuario_id     TEXT NOT NULL,
            correo         TEXT,
            nombre         TEXT,
            metodo         TEXT NOT NULL,
            ruta           TEXT NOT NULL,
            cuerpo         TEXT,
            entidad        TEXT NOT NULL,
            temp_id        INTEGER,
            estado         TEXT NOT NULL DEFAULT 'PENDIENTE'
                           CHECK (estado IN ('PENDIENTE', 'ENVIANDO', 'CONFLICTO')),
            intentos       INTEGER NOT NULL DEFAULT 0,
            ultimo_error   TEXT,
            creado_en      TEXT NOT NULL DEFAULT (datetime('now')),
            actualizado_en TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS fud_outbox_usuario_estado
            ON fud_outbox (usuario_id, estado, id);

        CREATE TABLE IF NOT EXISTS fud_id_map (
            entidad    TEXT NOT NULL,
            temp_id    INTEGER NOT NULL,
            temp_ref   INTEGER,
            real_id    INTEGER NOT NULL,
            real_ref   INTEGER,
            PRIMARY KEY (entidad, temp_id)
        );

        CREATE TABLE IF NOT EXISTS fud_sync_meta (
            clave TEXT PRIMARY KEY,
            valor TEXT NOT NULL
        );
        "#,
    )
}

fn aplicar_v3(conexion: &mut Connection) -> rusqlite::Result<()> {
    conexion.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS configuracion_fud (
            id              INTEGER PRIMARY KEY CHECK (id = 1),
            host            TEXT NOT NULL DEFAULT 'localhost',
            port            INTEGER NOT NULL DEFAULT 5432 CHECK (port BETWEEN 1 AND 65535),
            "database"      TEXT NOT NULL DEFAULT 'postgres',
            usuario         TEXT NOT NULL DEFAULT 'postgres',
            password        TEXT NOT NULL DEFAULT '',
            ssl_mode        TEXT NOT NULL DEFAULT 'prefer'
                            CHECK (ssl_mode IN ('disable', 'prefer', 'require', 'verify-ca', 'verify-full')),
            activo          INTEGER NOT NULL DEFAULT 0 CHECK (activo IN (0, 1)),
            actualizado_en  TEXT NOT NULL DEFAULT (datetime('now'))
        );
        INSERT OR IGNORE INTO configuracion_fud (id) VALUES (1);

        CREATE TABLE IF NOT EXISTS fud_auditoria (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            usuario_id   TEXT,
            correo       TEXT,
            accion       TEXT NOT NULL,
            entidad      TEXT NOT NULL,
            entidad_id   TEXT,
            detalle      TEXT,
            creado_en    TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS fud_auditoria_creado
            ON fud_auditoria (creado_en DESC);
        "#,
    )
}

fn aplicar_v2(conexion: &mut Connection) -> rusqlite::Result<()> {
    conexion.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS documentos (
            id                TEXT PRIMARY KEY,
            titulo            TEXT NOT NULL,
            descripcion       TEXT NOT NULL DEFAULT '',
            archivo_nombre    TEXT,
            archivo_mime      TEXT,
            archivo_tamano    INTEGER,
            archivo_contenido BLOB,
            archivo_version   INTEGER NOT NULL DEFAULT 0,
            microsoft_task_id TEXT,
            microsoft_list_id TEXT,
            sync_estado       TEXT NOT NULL DEFAULT 'PENDIENTE',
            sync_error        TEXT,
            sincronizado_en   TEXT,
            creado_en         TEXT NOT NULL DEFAULT (datetime('now')),
            actualizado_en    TEXT NOT NULL DEFAULT (datetime('now')),
            local_pendiente   INTEGER NOT NULL DEFAULT 0,
            pendiente_eliminar INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS documentos_actualizados
            ON documentos (actualizado_en DESC);
        "#,
    )
}

fn aplicar_v1(conexion: &mut Connection) -> rusqlite::Result<()> {
    conexion.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS expedientes (
            id                TEXT PRIMARY KEY,
            numero            TEXT NOT NULL,
            descripcion       TEXT NOT NULL DEFAULT '',
            estado            TEXT NOT NULL,
            ubicacion_id      TEXT,
            custodio_id       TEXT,
            version           INTEGER NOT NULL DEFAULT 0,
            actualizado_en    TEXT,
            sincronizado_en   TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS pedidos (
            id              TEXT PRIMARY KEY,
            solicitante_id  TEXT,
            estado          TEXT NOT NULL,
            cancelado_en    TEXT,
            version         INTEGER NOT NULL DEFAULT 0,
            sincronizado_en TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS pedido_items (
            id              TEXT PRIMARY KEY,
            pedido_id       TEXT NOT NULL,
            expediente_id   TEXT,
            estado          TEXT NOT NULL,
            version         INTEGER NOT NULL DEFAULT 0,
            sincronizado_en TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS pedido_items_por_pedido ON pedido_items (pedido_id);

        CREATE TABLE IF NOT EXISTS entregas (
            id              TEXT PRIMARY KEY,
            pedido_item_id  TEXT,
            estado          TEXT NOT NULL,
            sincronizado_en TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS outbox (
            id              TEXT PRIMARY KEY,
            clave           TEXT NOT NULL UNIQUE,
            tipo            TEXT NOT NULL,
            payload         TEXT NOT NULL,
            version_base    INTEGER,
            estado          TEXT NOT NULL DEFAULT 'PENDIENTE'
                            CHECK (estado IN ('PENDIENTE', 'ENVIANDO', 'COMPLETADA', 'RECHAZADA', 'CONFLICTO')),
            intentos        INTEGER NOT NULL DEFAULT 0,
            ultimo_error    TEXT,
            proximo_intento TEXT NOT NULL DEFAULT (datetime('now')),
            creado_en       TEXT NOT NULL DEFAULT (datetime('now')),
            completado_en   TEXT
        );
        CREATE INDEX IF NOT EXISTS outbox_pendientes ON outbox (estado, proximo_intento);

        CREATE TABLE IF NOT EXISTS sync_metadata (
            clave TEXT PRIMARY KEY,
            valor TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sync_conflicts (
            id           TEXT PRIMARY KEY,
            clave        TEXT,
            tipo         TEXT,
            motivo       TEXT NOT NULL,
            payload      TEXT,
            creado_en    TEXT NOT NULL DEFAULT (datetime('now')),
            resuelto_en  TEXT
        );

        CREATE TABLE IF NOT EXISTS sync_status (
            id           INTEGER PRIMARY KEY CHECK (id = 1),
            estado       TEXT NOT NULL,
            ultimo_error TEXT,
            ultima_sync  TEXT,
            pendientes   INTEGER NOT NULL DEFAULT 0
        );
        INSERT OR IGNORE INTO sync_status(id, estado) VALUES (1, 'SIN_CONEXION');
        "#,
    )
}

pub fn leer_meta(conexion: &Connection, clave: &str) -> Option<String> {
    conexion
        .query_row("SELECT valor FROM sync_metadata WHERE clave = ?1", [clave], |fila| {
            fila.get(0)
        })
        .ok()
}

pub fn escribir_meta(conexion: &Connection, clave: &str, valor: &str) -> rusqlite::Result<()> {
    conexion.execute(
        "INSERT INTO sync_metadata(clave, valor) VALUES (?1, ?2)
         ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
        rusqlite::params![clave, valor],
    )?;
    Ok(())
}

pub fn cursor(conexion: &Connection) -> i64 {
    leer_meta(conexion, "cursor")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::fs;

    const CLAVE: &str = "clave-de-pruebas-sqlcipher-con-mas-de-32-caracteres";

    #[test]
    fn crea_reabre_y_rechaza_clave_incorrecta() {
        let directorio = tempfile::tempdir().unwrap();
        let ruta = directorio.path().join("expedientes.sqlite");

        let conexion = abrir_con_clave(&ruta, CLAVE).unwrap();
        conexion
            .execute(
                "INSERT INTO sync_metadata(clave, valor) VALUES ('prueba', 'cifrada')",
                [],
            )
            .unwrap();
        drop(conexion);

        let bytes = fs::read(&ruta).unwrap();
        assert!(
            !bytes.starts_with(b"SQLite format 3\0"),
            "el archivo no debe conservar la cabecera SQLite plana"
        );

        let conexion = abrir_con_clave(&ruta, CLAVE).unwrap();
        let valor: String = conexion
            .query_row("SELECT valor FROM sync_metadata WHERE clave = 'prueba'", [], |fila| {
                fila.get(0)
            })
            .unwrap();
        assert_eq!(valor, "cifrada");

        assert!(abrir_con_clave(&ruta, "otra-clave-suficientemente-larga-para-sqlcipher").is_err());
    }

    #[test]
    fn migracion_v3_crea_configuracion_fud_por_omision() {
        let conexion = abrir_en_memoria().unwrap();
        let version: i64 = conexion
            .query_row("PRAGMA user_version", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(version, VERSION_ESQUEMA);

        let fila: (String, i32, String, String, String, String, i64) = conexion
            .query_row(
                "SELECT host, port, \"database\", usuario, password, ssl_mode, activo
                 FROM configuracion_fud WHERE id = 1",
                [],
                |fila| {
                    Ok((
                        fila.get(0)?,
                        fila.get(1)?,
                        fila.get(2)?,
                        fila.get(3)?,
                        fila.get(4)?,
                        fila.get(5)?,
                        fila.get(6)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(fila.0, "localhost");
        assert_eq!(fila.1, 5432);
        assert_eq!(fila.2, "postgres");
        assert_eq!(fila.3, "postgres");
        assert_eq!(fila.4, "");
        assert_eq!(fila.5, "prefer");
        assert_eq!(fila.6, 0);

        let auditoria: i64 = conexion
            .query_row("SELECT count(*) FROM fud_auditoria", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(auditoria, 0);
    }

    #[test]
    fn migracion_v4_crea_cache_outbox_y_mapas() {
        let conexion = abrir_en_memoria().unwrap();
        let version: i64 = conexion
            .query_row("PRAGMA user_version", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(version, VERSION_ESQUEMA);
        assert!(VERSION_ESQUEMA >= 4);

        for tabla in ["fud_cache", "fud_outbox", "fud_id_map", "fud_sync_meta"] {
            let existe: i64 = conexion
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [tabla],
                    |fila| fila.get(0),
                )
                .unwrap();
            assert_eq!(existe, 1, "falta la tabla {tabla}");
        }
        let indice: i64 = conexion
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'fud_cache_padre'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(indice, 1);

        conexion
            .execute(
                "INSERT INTO fud_cache(entidad, id, padre_id, datos) VALUES ('fud', -1, NULL, '{}')",
                [],
            )
            .unwrap();
        conexion
            .execute(
                "INSERT INTO fud_outbox(operacion_id, usuario_id, metodo, ruta, entidad)
                 VALUES ('op-1', 'u-1', 'POST', '/api/v1/fuds', 'fud')",
                [],
            )
            .unwrap();
        let rechazado = conexion.execute(
            "INSERT INTO fud_outbox(operacion_id, usuario_id, metodo, ruta, entidad, estado)
             VALUES ('op-2', 'u-1', 'POST', '/api/v1/fuds', 'fud', 'INVALIDO')",
            [],
        );
        assert!(rechazado.is_err());
        conexion
            .execute(
                "INSERT INTO fud_id_map(entidad, temp_id, temp_ref, real_id, real_ref)
                 VALUES ('asesor', -1, -1, 10, 5)",
                [],
            )
            .unwrap();
        conexion
            .execute(
                "INSERT INTO fud_sync_meta(clave, valor) VALUES ('fuera_de_linea', '1')",
                [],
            )
            .unwrap();
    }

    #[test]
    fn migracion_v4_actualiza_una_base_version_3() {
        let mut conexion = Connection::open_in_memory().unwrap();
        aplicar_v1(&mut conexion).unwrap();
        aplicar_v2(&mut conexion).unwrap();
        aplicar_v3(&mut conexion).unwrap();
        conexion.pragma_update(None, "user_version", 3).unwrap();

        migrar(&mut conexion).unwrap();
        let version: i64 = conexion
            .query_row("PRAGMA user_version", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(version, VERSION_ESQUEMA);
        let cache: i64 = conexion
            .query_row("SELECT count(*) FROM fud_cache", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(cache, 0);
    }

    #[test]
    fn migracion_v5_crea_tabla_archivos_desde_base_v4() {
        let mut conexion = Connection::open_in_memory().unwrap();
        aplicar_v1(&mut conexion).unwrap();
        aplicar_v2(&mut conexion).unwrap();
        aplicar_v3(&mut conexion).unwrap();
        aplicar_v4(&mut conexion).unwrap();
        conexion.pragma_update(None, "user_version", 4).unwrap();

        let existe_antes: i64 = conexion
            .query_row(
                "SELECT count(*) FROM sqlite_master
                 WHERE type = 'table' AND name = 'fud_documento_archivo'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(existe_antes, 0);

        migrar(&mut conexion).unwrap();
        let version: i64 = conexion
            .query_row("PRAGMA user_version", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(version, VERSION_ESQUEMA);
        assert_eq!(VERSION_ESQUEMA, 6);

        let existe: i64 = conexion
            .query_row(
                "SELECT count(*) FROM sqlite_master
                 WHERE type = 'table' AND name = 'fud_documento_archivo'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(existe, 1);
        let indice: i64 = conexion
            .query_row(
                "SELECT count(*) FROM sqlite_master
                 WHERE type = 'index' AND name = 'fud_documento_archivo_fud'",
                [],
                |fila| fila.get(0),
            )
            .unwrap();
        assert_eq!(indice, 1);

        conexion
            .execute(
                "INSERT INTO fud_documento_archivo
                    (documento_id, fud_id, nombre, mime, tamano, contenido)
                 VALUES (-1, -2, 'escrito.pdf', 'application/pdf', 4, X'25504446')",
                [],
            )
            .unwrap();
        let (nombre, tamano, contenido): (String, i64, Vec<u8>) = conexion
            .query_row(
                "SELECT nombre, tamano, contenido FROM fud_documento_archivo
                 WHERE documento_id = -1",
                [],
                |fila| Ok((fila.get(0)?, fila.get(1)?, fila.get(2)?)),
            )
            .unwrap();
        assert_eq!(nombre, "escrito.pdf");
        assert_eq!(tamano, 4);
        assert_eq!(contenido, b"%PDF");

        let rechazado = conexion.execute(
            "INSERT INTO fud_documento_archivo
                (documento_id, fud_id, nombre, mime, tamano, contenido)
             VALUES (-2, -2, 'vacio.pdf', 'application/pdf', 0, X'')",
            [],
        );
        assert!(rechazado.is_err(), "tamano debe ser mayor que cero");
    }

    #[test]
    fn migracion_v6_agrega_columnas_s3_y_conserva_configuracion_pg() {
        let mut conexion = Connection::open_in_memory().unwrap();
        aplicar_v1(&mut conexion).unwrap();
        aplicar_v2(&mut conexion).unwrap();
        aplicar_v3(&mut conexion).unwrap();
        aplicar_v4(&mut conexion).unwrap();
        aplicar_v5(&mut conexion).unwrap();
        conexion.pragma_update(None, "user_version", 5).unwrap();
        conexion
            .execute_batch(
                "UPDATE configuracion_fud
                 SET host = 'pg.institucional.local', port = 5433,
                     \"database\" = 'fud_prod', usuario = 'almacen',
                     password = 'secreto-pg', ssl_mode = 'require', activo = 1
                 WHERE id = 1;",
            )
            .unwrap();

        let s3_endpoint_antes = columna_existe(&conexion, "configuracion_fud", "s3_endpoint").unwrap();
        assert!(!s3_endpoint_antes);

        migrar(&mut conexion).unwrap();
        let version: i64 = conexion
            .query_row("PRAGMA user_version", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(version, 6);

        let fila: (String, i32, String, String, String, String, i64, String, String, String, String, String, i64, i64) =
            conexion
                .query_row(
                    "SELECT host, port, \"database\", usuario, password, ssl_mode, activo,
                            s3_endpoint, s3_bucket, s3_access_key, s3_secret_key, s3_region,
                            s3_path_style, s3_activo
                     FROM configuracion_fud WHERE id = 1",
                    [],
                    |fila| {
                        Ok((
                            fila.get(0)?,
                            fila.get(1)?,
                            fila.get(2)?,
                            fila.get(3)?,
                            fila.get(4)?,
                            fila.get(5)?,
                            fila.get(6)?,
                            fila.get(7)?,
                            fila.get(8)?,
                            fila.get(9)?,
                            fila.get(10)?,
                            fila.get(11)?,
                            fila.get(12)?,
                            fila.get(13)?,
                        ))
                    },
                )
                .unwrap();
        assert_eq!(fila.0, "pg.institucional.local");
        assert_eq!(fila.1, 5433);
        assert_eq!(fila.2, "fud_prod");
        assert_eq!(fila.3, "almacen");
        assert_eq!(fila.4, "secreto-pg");
        assert_eq!(fila.5, "require");
        assert_eq!(fila.6, 1);
        assert_eq!(fila.7, "");
        assert_eq!(fila.8, "");
        assert_eq!(fila.9, "");
        assert_eq!(fila.10, "");
        assert_eq!(fila.11, "us-east-1");
        assert_eq!(fila.12, 1);
        assert_eq!(fila.13, 0);

        let rechazado = conexion.execute(
            "UPDATE configuracion_fud SET s3_activo = 2 WHERE id = 1",
            [],
        );
        assert!(rechazado.is_err(), "s3_activo sólo acepta 0 o 1");
        let rechazado = conexion.execute(
            "UPDATE configuracion_fud SET s3_path_style = 5 WHERE id = 1",
            [],
        );
        assert!(rechazado.is_err(), "s3_path_style sólo acepta 0 o 1");
    }

    #[test]
    fn migra_una_base_plana_sin_perder_datos() {
        let directorio = tempfile::tempdir().unwrap();
        let ruta = directorio.path().join("expedientes.sqlite");

        let plana = Connection::open(&ruta).unwrap();
        plana
            .execute_batch(
                "CREATE TABLE legado(valor TEXT NOT NULL);
                 INSERT INTO legado(valor) VALUES ('conservado');
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        drop(plana);

        let conexion = abrir_con_clave(&ruta, CLAVE).unwrap();
        let valor: String = conexion
            .query_row("SELECT valor FROM legado", [], |fila| fila.get(0))
            .unwrap();
        assert_eq!(valor, "conservado");
        assert!(!ruta.with_extension("sqlite.plain.bak").exists());

        let bytes = fs::read(&ruta).unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3\0"));
    }
}

