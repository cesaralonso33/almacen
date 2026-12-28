-- Perfil FUDs: acceso al módulo FUDs (expedientes, designaciones, asesores y documentos).
INSERT INTO roles (clave, nombre, descripcion)
VALUES ('FUDS', 'FUDs', 'Acceso al módulo FUDs')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave IN (
    'fud:leer', 'fud:crear', 'fud:editar', 'fud:imprimir',
    'fud_documentos:leer', 'fud_documentos:crear', 'fud_documentos:eliminar',
    'asesores:leer', 'asesores:crear', 'asesores:editar', 'asesores:eliminar',
    'designaciones:leer', 'designaciones:crear', 'designaciones:editar', 'designaciones:eliminar'
)
WHERE r.clave = 'FUDS'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;
