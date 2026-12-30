<script lang="ts">
    import { onMount } from 'svelte';
    import { invoke } from '@tauri-apps/api/core';
    import Login from './lib/Login.svelte';
    import Shell from './lib/Shell.svelte';
    import Actualizacion from './lib/Actualizacion.svelte';
    import Icono from './lib/Icono.svelte';
    import { app } from './lib/estado.svelte';

    const INACTIVIDAD_MS = 18 * 60 * 60 * 1000;
    const EVENTOS_ACTIVIDAD = ['mousemove', 'keydown', 'click', 'touchstart', 'scroll'] as const;

    let ultimaActividad = Date.now();

    onMount(() => {
        const marcarActividad = () => {
            ultimaActividad = Date.now();
        };
        for (const evento of EVENTOS_ACTIVIDAD) {
            window.addEventListener(evento, marcarActividad, { passive: true });
        }

        const sesionExpirada = () => {
            app.cerrarSesionLocal();
            app.avisar('La sesión expiró; vuelve a iniciar sesión', 'error');
        };
        window.addEventListener('sesion-expirada', sesionExpirada);

        let cerrando = false;
        const sincronizacion = window.setInterval(() => {
            if (app.usuario && !app.esSoloAdministrativo() && !app.esSoloModuloFuds()) {
                app.sincronizar(true);
            }
        }, 60_000);

        // Cierre por inactividad del puesto de trabajo. La sincronización periódica no
        // cuenta como actividad: solo el uso real del teclado o del ratón.
        const vigilante = window.setInterval(async () => {
            if (!app.usuario || cerrando) return;
            if (Date.now() - ultimaActividad < INACTIVIDAD_MS) return;

            cerrando = true;
            try {
                await invoke('logout');
            } catch {
                // La sesión ya pudo expirar en el servidor.
            }
            app.cerrarSesionLocal();
            app.avisar('Sesión cerrada por inactividad', 'error');
            ultimaActividad = Date.now();
            cerrando = false;
        }, 30_000);

        app.cargarServidor();
        app.refrescarSync();

        return () => {
            for (const evento of EVENTOS_ACTIVIDAD) {
                window.removeEventListener(evento, marcarActividad);
            }
            window.removeEventListener('sesion-expirada', sesionExpirada);
            window.clearInterval(sincronizacion);
            window.clearInterval(vigilante);
        };
    });
</script>

{#if app.usuario}
    <Shell />
{:else}
    <Login />
{/if}

<Actualizacion />

{#if app.mensaje}
    <div
        class="fixed bottom-5 right-5 z-50 flex max-w-sm items-start gap-3 rounded-xl border bg-white px-4 py-3 text-sm shadow-xl {app.mensaje
            .tipo === 'ok'
            ? 'border-emerald-200'
            : 'border-rose-200'}"
        role={app.mensaje.tipo === 'error' ? 'alert' : 'status'}
        aria-live="polite"
    >
        <span
            class="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full {app
                .mensaje.tipo === 'ok'
                ? 'bg-emerald-100 text-emerald-700'
                : 'bg-rose-100 text-rose-700'}"
            aria-hidden="true"
        >
            <Icono
                nombre={app.mensaje.tipo === 'ok' ? 'aceptar' : 'alerta'}
                clase="h-3.5 w-3.5"
            />
        </span>
        <p class="flex-1 text-slate-700">{app.mensaje.texto}</p>
        <button
            class="boton-icono -mr-1 -mt-1 h-6 w-6"
            type="button"
            aria-label="Cerrar aviso"
            onclick={() => (app.mensaje = null)}
        >
            <Icono nombre="cerrar" clase="h-3.5 w-3.5" />
        </button>
    </div>
{/if}
