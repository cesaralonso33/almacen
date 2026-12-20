# Configurador de proxy NetBird para la API

## Intención
Que el administrador pueda indicar desde **Configuración** el proxy SOCKS5/HTTP de una conexión NetBird ya instalada en el servidor, para que la API dirija sus llamadas a servicios privados (Paperless-ngx y la API de consulta de expedientes) a través de ella. La aplicación no instala ni administra el cliente NetBird.

## Alcance
- Nueva tarjeta **NetBird (proxy de salida)** en `Configuracion.svelte`.
- Nueva clave `NETBIRD` en la tabla `integraciones` (migración `0025_netbird.sql`) con `url` (proxy) y `activo`.
- Validación del proxy: esquemas `socks5`, `socks5h`, `http` y `https`; host y puerto obligatorios; sin usuario/contraseña incrustados en la URL.
- Si NetBird está activo, la API crea sus clientes HTTP de Paperless-ngx y de consulta de expedientes con ese proxy. Microsoft To Do no lo usa.
- Botón **Probar conexión**: guarda la configuración, verifica el proxy y comprueba que alcanza la URL de Paperless-ngx configurada (cualquier respuesta HTTP demuestra conectividad; se informa el código).
- Permiso existente `admin:integraciones`, solo administrador. Se audita el guardado.
- Pruebas unitarias de validación de URL, compilación del backend y chequeo del frontend.

## Fuera de alcance
- Instalar NetBird, levantar el túnel o administrar peers desde la aplicación.
- Credenciales de proxy (el proxy NetBird en modo netstack es local y sin autenticación).
- Enrutar Microsoft To Do u otras llamadas públicas por el proxy.

## Decisiones
- El proxy es global para las integraciones privadas de la API; activarlo sin configurar no afecta a las integraciones hasta que esté activo y con URL válida.
- Se habilita la característica `socks` de `reqwest` para soportar `socks5`/`socks5h`.
- La prueba de conexión usa la URL base de Paperless-ngx; si Paperless no está configurado, se pide configurarlo primero.
