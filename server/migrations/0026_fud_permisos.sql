-- Permisos del módulo FUD (FUDs, designaciones, asesores y documentos FUD).
INSERT INTO permisos (clave, descripcion) VALUES
    ('fud:leer', 'Consultar FUDs'),
    ('fud:crear', 'Crear FUDs'),
    ('fud:editar', 'Editar FUDs'),
    ('fud:eliminar', 'Desactivar FUDs'),
    ('asesores:leer', 'Consultar asesores'),
    ('asesores:crear', 'Crear asesores'),
    ('asesores:editar', 'Editar asesores'),
    ('asesores:eliminar', 'Desactivar asesores'),
    ('designaciones:leer', 'Consultar designaciones'),
    ('designaciones:crear', 'Crear designaciones'),
    ('designaciones:editar', 'Editar designaciones'),
    ('designaciones:eliminar', 'Desactivar designaciones'),
    ('fud_documentos:leer', 'Consultar documentos de FUDs'),
    ('fud_documentos:crear', 'Agregar documentos a FUDs'),
    ('fud_documentos:eliminar', 'Eliminar documentos de FUDs')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave IN (
    'fud:leer', 'fud:crear', 'fud:editar', 'fud:eliminar',
    'asesores:leer', 'asesores:crear', 'asesores:editar', 'asesores:eliminar',
    'designaciones:leer', 'designaciones:crear', 'designaciones:editar', 'designaciones:eliminar',
    'fud_documentos:leer', 'fud_documentos:crear', 'fud_documentos:eliminar'
)
WHERE r.clave = 'ADMINISTRADOR'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;
