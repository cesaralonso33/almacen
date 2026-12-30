-- Acceso del módulo FUDs por rol:
--   FUDS      -> pestaña FUDs (incluye documentos, impresión y PDF del FUD)
--   REGISTRO  -> pestaña Registro
--   DAJ       -> pestañas Designaciones y Asesores
-- El rol ADMINISTRADOR conserva acceso total.

INSERT INTO roles (clave, nombre, descripcion)
VALUES ('DAJ', 'DAJ', 'Acceso a Designaciones y Asesores del módulo FUDs')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave IN (
    'asesores:leer', 'asesores:crear', 'asesores:editar', 'asesores:eliminar',
    'designaciones:leer', 'designaciones:crear', 'designaciones:editar', 'designaciones:eliminar'
)
WHERE r.clave = 'DAJ'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;

-- El rol FUDS solo conserva permisos de la pestaña FUDs.
DELETE FROM rol_permisos rp
USING roles r, permisos p
WHERE rp.rol_id = r.id
  AND rp.permiso_id = p.id
  AND r.clave = 'FUDS'
  AND p.clave NOT LIKE 'fud:%'
  AND p.clave NOT LIKE 'fud_documentos:%';

-- El rol REGISTRO solo conserva la pestaña Registro; fud:leer le permite abrir
-- el detalle del FUD vinculado desde el registro. No debe tener permisos de
-- Designaciones, Asesores ni documentos del FUD.
DELETE FROM rol_permisos rp
USING roles r, permisos p
WHERE rp.rol_id = r.id
  AND rp.permiso_id = p.id
  AND r.clave = 'REGISTRO'
  AND p.clave NOT IN ('registros:leer', 'registros:crear', 'registros:editar', 'fud:leer');
