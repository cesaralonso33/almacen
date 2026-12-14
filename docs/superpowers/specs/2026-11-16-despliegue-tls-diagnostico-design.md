# Diseño breve: despliegue y diagnóstico TLS

## Intención

Hacer que el modo TLS de `infra/preparar-vps.sh` sea explícito y verificable, evitando que el operador confunda un archivo HTTP activo, un fallo del contenedor, un bloqueo de puertos o un error de emisión del certificado.

## Objetivos y límites

- Configurar el dominio y `CADDYFILE=./Caddyfile.publico` en modo TLS.
- Recrear Caddy para aplicar los valores del `.env` actualizado.
- Verificar configuración montada, puertos locales 80/443, endpoint HTTPS local con resolución fijada y estado/certificado en logs.
- Ante fallo, imprimir hallazgos concretos e instrucciones para validar DNS y firewall externo; nunca degradar automáticamente a HTTP.
- No cambiar configuración ni reiniciar servicios en un VPS desde esta sesión; la aplicación de cambios en producción queda a cargo del operador.

## Alternativas

1. **Reconciliar y verificar desde `preparar-vps.sh` (elegida):** configura TLS, recrea Caddy y ejecuta verificaciones locales. Evita que pasos manuales de `.env` queden sin aplicar y centraliza la evidencia.
2. **Añadir solo un script de diagnóstico:** no altera servicios, pero deja al operador la aplicación manual de los cambios; menos riesgo de reinicio inesperado, menos automatización.

Se elige la primera porque el usuario autorizó expresamente mejorar el despliegue TLS; se mantendrá sin fallback HTTP y reportará cualquier reinicio/configuración aplicado.

## Verificación

Ejecutar `bash -n`, pruebas de shell para seleccionar variante/validaciones cuando sea viable y `git diff --check`. Docker no está disponible en el entorno local, así que la emisión TLS real y la conectividad pública deberán verificarse en el VPS con los comandos que imprimirá el script.
