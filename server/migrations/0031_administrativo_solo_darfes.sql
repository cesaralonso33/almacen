-- El rol ADMINISTRATIVO solo accede al módulo DARFES.
-- Se retiran permisos de otros módulos y de sincronización operativa.
DELETE FROM rol_permisos rp
USING roles r, permisos p
WHERE rp.rol_id = r.id
  AND rp.permiso_id = p.id
  AND r.clave = 'ADMINISTRATIVO'
  AND p.clave NOT LIKE 'darfes:%';
