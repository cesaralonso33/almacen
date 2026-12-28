-- Perfil Registro: consulta, alta y edición del módulo Registro (tabla BD_).
INSERT INTO roles (clave, nombre, descripcion)
VALUES ('REGISTRO', 'Registro', 'Consulta, alta y edición del módulo Registro')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave IN (
    'registros:leer', 'registros:crear', 'registros:editar', 'fud:leer'
)
WHERE r.clave = 'REGISTRO'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;

-- El módulo Registro queda reservado al perfil Registro y al administrador.
DELETE FROM rol_permisos rp
USING roles r, permisos p
WHERE rp.rol_id = r.id
  AND rp.permiso_id = p.id
  AND p.clave IN ('registros:leer', 'registros:crear', 'registros:editar')
  AND r.clave NOT IN ('ADMINISTRADOR', 'REGISTRO');

-- La eliminación de registros sigue siendo exclusiva del administrador.
DELETE FROM rol_permisos rp
USING roles r, permisos p
WHERE rp.rol_id = r.id
  AND rp.permiso_id = p.id
  AND p.clave = 'registros:eliminar'
  AND r.clave <> 'ADMINISTRADOR';
