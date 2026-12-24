-- Permisos del módulo Registro (tabla BD_ de la base FUD).
INSERT INTO permisos (clave, descripcion) VALUES
    ('registros:leer', 'Consultar registros'),
    ('registros:crear', 'Crear registros'),
    ('registros:editar', 'Editar registros'),
    ('registros:eliminar', 'Eliminar registros')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave IN (
    'registros:leer', 'registros:crear', 'registros:editar', 'registros:eliminar'
)
WHERE r.clave = 'ADMINISTRADOR'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;
