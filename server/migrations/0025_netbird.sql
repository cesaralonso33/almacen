-- Configuración del proxy NetBird para las integraciones privadas de la API.
INSERT INTO integraciones (clave) VALUES ('NETBIRD')
ON CONFLICT (clave) DO NOTHING;
