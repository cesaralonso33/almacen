-- Perfil Ayudas: acceso a la pestaña Historial De Ayudas del módulo FUDs.
INSERT INTO roles (clave, nombre, descripcion)
VALUES ('AYUDAS', 'Ayudas', 'Acceso a Historial De Ayudas del módulo FUDs')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave IN (
    'fud:leer', 'fud:crear', 'fud:editar', 'fud:eliminar'
)
WHERE r.clave = 'AYUDAS'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;
