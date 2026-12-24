-- Permiso para generar e imprimir el PDF del Formato Unico de Declaracion (FUD).
INSERT INTO permisos (clave, descripcion) VALUES
    ('fud:imprimir', 'Generar e imprimir el PDF del FUD')
ON CONFLICT (clave) DO NOTHING;

INSERT INTO rol_permisos (rol_id, permiso_id)
SELECT r.id, p.id
FROM roles r
JOIN permisos p ON p.clave = 'fud:imprimir'
WHERE r.clave = 'ADMINISTRADOR'
ON CONFLICT (rol_id, permiso_id) DO NOTHING;
