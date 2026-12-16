-- Módulo Documentos: elementos con título, descripción y archivo opcional,
-- sincronizados con Microsoft To Do mediante Microsoft Graph.

ALTER TABLE integraciones
    ADD COLUMN IF NOT EXISTS credenciales jsonb NOT NULL DEFAULT '{}'::jsonb;

INSERT INTO integraciones (clave) VALUES ('MICROSOFT_TODO')
ON CONFLICT (clave) DO NOTHING;

CREATE TABLE documentos (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    titulo text NOT NULL,
    descripcion text NOT NULL DEFAULT '',
    archivo_nombre text,
    archivo_mime text,
    archivo_tamano integer,
    archivo_contenido bytea,
    archivo_version integer NOT NULL DEFAULT 0,
    microsoft_task_id text,
    microsoft_list_id text,
    microsoft_attachment_id text,
    microsoft_attachment_version integer,
    sync_estado text NOT NULL DEFAULT 'PENDIENTE'
        CHECK (sync_estado IN ('PENDIENTE', 'SINCRONIZADO', 'ERROR')),
    sync_error text,
    sincronizado_en timestamptz,
    creado_por uuid REFERENCES usuarios(id),
    actualizado_por uuid REFERENCES usuarios(id),
    creado_en timestamptz NOT NULL DEFAULT now(),
    actualizado_en timestamptz NOT NULL DEFAULT now(),
    eliminado_en timestamptz,
    CHECK (archivo_contenido IS NULL OR archivo_tamano IS NOT NULL)
);

CREATE INDEX documentos_por_creacion ON documentos (creado_en DESC)
    WHERE eliminado_en IS NULL;
CREATE INDEX documentos_por_sync ON documentos (sync_estado)
    WHERE eliminado_en IS NULL;
CREATE INDEX documentos_titulo ON documentos (lower(titulo))
    WHERE eliminado_en IS NULL;

INSERT INTO permisos (clave, descripcion) VALUES
    ('documentos:leer', 'Consultar documentos'),
    ('documentos:crear', 'Crear documentos'),
    ('documentos:editar', 'Editar y sincronizar documentos'),
    ('documentos:eliminar', 'Eliminar documentos')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave IN (
    'documentos:leer', 'documentos:crear', 'documentos:editar', 'documentos:eliminar'
)
WHERE r.clave IN ('ADMINISTRADOR', 'ADMINISTRATIVO', 'ALMACEN', 'USUARIO')
ON CONFLICT (rol_id, permiso_id) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave = 'documentos:leer'
WHERE r.clave = 'CONSULTA'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;
