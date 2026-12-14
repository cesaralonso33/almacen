# Diseño: optimización de rendimiento de Custodia CradSystem

## Intención

Mejorar la rapidez percibida en la búsqueda de expedientes, el inicio/reportes y la sincronización del escritorio, sin cambiar contratos visibles, permisos ni reglas de custodia.

## Alcance

- Establecer una línea base repetible con las herramientas disponibles y distinguir tiempos de UI, API y base de datos.
- Reducir consultas seriales redundantes en dashboard, reportes y búsqueda cuando sea seguro.
- Revisar índices/planes para búsqueda por número y descripción; agregar una migración aditiva únicamente si el plan de consulta y compatibilidad PostgreSQL respaldan el índice elegido.
- Evitar sincronizaciones simultáneas innecesarias sin perder operaciones del outbox ni confirmaciones oficiales.
- Mantener los cambios TLS pendientes separados y no tocar el VPS ni generar tráfico de carga contra producción.

## Fuera de alcance

- Reescritura general, cambios de interfaz/contrato, caché que pueda exponer datos revocados, alterar permisos o reducir controles de seguridad.
- Afirmar mejoras de producción sin benchmark contra el servidor y volumen de datos reales.

## Enfoques considerados

1. **Medir y optimizar los tres caminos acordados (elegido):** pequeños cambios verificables en consultas y sincronización; mejor balance entre beneficio y riesgo.
2. **Refactor general del API/escritorio:** más amplio y costoso, sin evidencia de que todos esos módulos sean cuellos de botella.
3. **Solo informe sin cambios:** riesgo mínimo, pero no responde a la solicitud de acelerar el sistema.

## Restricciones y decisiones

- La aplicación sirve aproximadamente a 20 usuarios; priorizar latencia y consultas razonables antes que complejidad de escalado.
- Las operaciones offline siguen siendo no oficiales hasta aceptación del servidor; idempotencia y cursor transaccional no se debilitan.
- El entorno local carece de Docker; las pruebas funcionales están disponibles, pero el benchmark PostgreSQL real y TLS deben ejecutarse en el VPS bajo autorización operativa.
- En el checkout hay cambios locales anteriores de TLS/documentación; conservarlos intactos y reportarlos por separado.

## Aceptación

- `cargo test`, `cargo check`, `npm run check` y `npm run build` pasan después de los cambios.
- Añadir pruebas o mediciones reproducibles para cada optimización relevante.
- Documentar consultas/mediciones antes y después cuando el entorno lo permita, indicando los límites de los datos locales.
- No cambiar contratos, autorizaciones, reglas de custodia ni semántica de sincronización.
