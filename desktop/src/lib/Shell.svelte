<script lang="ts">
    import { invoke } from '@tauri-apps/api/core';
    import { app } from './estado.svelte';
    import Modal from './Modal.svelte';
    import BotonIcono from './BotonIcono.svelte';
    import Icono from './Icono.svelte';
    import CambiarPassword from './CambiarPassword.svelte';
    import Inicio from './paneles/Inicio.svelte';
    import Expedientes from './paneles/Expedientes.svelte';
    import Pa from './paneles/Pa.svelte';
    import Darfes from './paneles/Darfes.svelte';
    import Documentos from './paneles/Documentos.svelte';
    import Pedidos from './paneles/Pedidos.svelte';
    import Asignaciones from './paneles/Asignaciones.svelte';
    import Almacen from './paneles/Almacen.svelte';
    import Entregas from './paneles/Entregas.svelte';
    import Custodias from './paneles/Custodias.svelte';
    import Devoluciones from './paneles/Devoluciones.svelte';
    import Reportes from './paneles/Reportes.svelte';
    import Admin from './paneles/Admin.svelte';
    import Configuracion from './paneles/Configuracion.svelte';

    const items = [
        { id: 'inicio', etiqueta: 'Inicio', permiso: null, grupo: 'General', icono: 'inicio' },
        { id: 'expedientes', etiqueta: 'Expedientes', permiso: 'expedientes:leer', grupo: 'General', icono: 'carpeta' },
        { id: 'pa', etiqueta: 'P.A.', permiso: 'pa:leer', grupo: 'General', icono: 'persona' },
        { id: 'darfes', etiqueta: 'DARFES', permiso: 'darfes:leer', grupo: 'General', icono: 'documento' },
        { id: 'documentos', etiqueta: 'Documentos', permiso: 'documentos:leer', grupo: 'General', icono: 'documento' },
        { id: 'pedidos', etiqueta: 'Mis pedidos', permiso: 'pedidos:leer', grupo: 'Operación', icono: 'lista' },
        { id: 'asignaciones', etiqueta: 'Asignaciones', permiso: 'pedidos:asignar', grupo: 'Operación', icono: 'transferir' },
        { id: 'almacen', etiqueta: 'Almacén', permiso: 'pedidos:preparar', grupo: 'Operación', icono: 'caja' },
        { id: 'entregas', etiqueta: 'Entregas', permiso: 'entregas:confirmar', grupo: 'Operación', icono: 'entrega' },
        { id: 'custodias', etiqueta: 'Mis custodias', permiso: 'expedientes:leer', grupo: 'Operación', icono: 'candado' },
        { id: 'devoluciones', etiqueta: 'Devoluciones', permiso: 'devoluciones:confirmar', grupo: 'Operación', icono: 'devolver' },
        { id: 'reportes', etiqueta: 'Reportes', permiso: 'reportes:leer', grupo: 'Análisis', icono: 'reportes' },
        { id: 'admin', etiqueta: 'Administración', permiso: 'admin:usuarios', grupo: 'Sistema', icono: 'usuarios' },
        { id: 'configuracion', etiqueta: 'Configuración', permiso: 'admin:integraciones', grupo: 'Sistema', icono: 'ajustes' }
    ];
    const grupos = ['General', 'Operación', 'Análisis', 'Sistema'];

    let conflictos = $state<any[]>([]);
    let verConflictos = $state(false);
    let verPassword = $state(false);
    let menuAbierto = $state(false);

    const titulo = $derived(items.find((item) => item.id === app.panel)?.etiqueta ?? 'Inicio');
    const estadoSync = $derived(app.sync?.estado ?? 'SIN_CONEXION');
    const claseSync = $derived(
        estadoSync === 'EN_LINEA'
            ? 'bg-emerald-100 text-emerald-700'
            : estadoSync === 'ERROR'
              ? 'bg-rose-100 text-rose-700'
              : 'bg-slate-200 text-slate-600'
    );

    async function abrirConflictos() {
        try {
            conflictos = await invoke<any[]>('listar_conflictos');
            verConflictos = true;
        } catch (error) {
            app.avisar(String(error), 'error');
        }
    }
</script>

<svelte:window
    onkeydown={(evento) => {
        if (evento.key === 'Escape') menuAbierto = false;
    }}
/>

<div class="flex h-screen overflow-hidden">
    {#if menuAbierto}
        <button
            class="fixed inset-0 z-30 bg-slate-900/50 lg:hidden"
            type="button"
            aria-label="Cerrar menú"
            onclick={() => (menuAbierto = false)}
        ></button>
    {/if}

    <aside
        class="fixed inset-y-0 left-0 z-40 flex w-60 shrink-0 flex-col bg-institucional-900 text-slate-200 transition-transform lg:static lg:translate-x-0 {menuAbierto
            ? 'translate-x-0'
            : '-translate-x-full'}"
        aria-label="Menú lateral"
    >
        <div class="px-5 py-5">
            <p class="text-[10px] font-semibold uppercase tracking-[0.2em] text-institucional-100/70">
                Institución
            </p>
            <h1 class="mt-1 text-base font-semibold text-white">Custodia CradSystem</h1>
        </div>

        <nav class="flex-1 space-y-0.5 overflow-y-auto px-3 pb-4" aria-label="Navegación principal">
            {#each grupos as grupo}
                {@const visibles = items.filter(
                    (item) =>
                        item.grupo === grupo &&
                        (!item.permiso || app.permiso(item.permiso)) &&
                        (item.id !== 'configuracion' || app.esAdministrador())
                )}
                {#if visibles.length > 0}
                    <p class="px-3 pb-1 pt-3 text-[10px] font-semibold uppercase tracking-[0.16em] text-slate-500">
                        {grupo}
                    </p>
                    {#each visibles as item}
                        <button
                            class="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm transition {app.panel ===
                            item.id
                                ? 'bg-white/10 font-semibold text-white'
                                : 'text-slate-300 hover:bg-white/5'}"
                            onclick={() => {
                                app.panel = item.id;
                                menuAbierto = false;
                            }}
                            aria-current={app.panel === item.id ? 'page' : undefined}
                        >
                            <Icono
                                nombre={item.icono}
                                clase="h-4 w-4 shrink-0 {app.panel === item.id
                                    ? 'text-white'
                                    : 'text-slate-400'}"
                            />
                            <span class="truncate">{item.etiqueta}</span>
                        </button>
                    {/each}
                {/if}
            {/each}
        </nav>

        <div class="border-t border-white/10 px-4 py-4 text-sm">
            <p class="truncate font-medium text-white">{app.usuario?.nombre}</p>
            <div class="mt-2 flex flex-wrap gap-3 text-xs text-slate-300">
                <button class="underline" onclick={() => (verPassword = true)}>Contraseña</button>
                <button class="underline" onclick={() => app.salir()}>Cerrar sesión</button>
            </div>
        </div>
    </aside>

    <div class="flex min-w-0 flex-1 flex-col">
        <header
            class="flex flex-wrap items-center justify-between gap-2 border-b border-slate-200 bg-white px-3 py-2 sm:px-6 sm:py-3"
        >
            <div class="flex min-w-0 items-center gap-2">
                <BotonIcono
                    nombre="menu"
                    etiqueta="Abrir menú"
                    extra="lg:hidden"
                    onclick={() => (menuAbierto = true)}
                />
                <h2 class="truncate text-base font-semibold text-slate-800 sm:text-lg">{titulo}</h2>
            </div>

            <div class="flex flex-wrap items-center gap-2 sm:gap-3">
                {#if app.inseguro}
                    <span
                        class="insignia bg-amber-100 text-amber-800"
                        title="La conexión no está cifrada. Use solo en red cerrada o VPN."
                    >
                        Sin cifrado
                    </span>
                {/if}
                <span class="insignia {claseSync}">
                    {estadoSync === 'EN_LINEA' ? 'En línea' : estadoSync === 'ERROR' ? 'Error de sincronización' : 'Sin conexión'}
                </span>

                {#if app.sync && app.sync.pendientes > 0}
                    <span class="text-xs text-slate-500">{app.sync.pendientes} pendientes</span>
                {/if}

                {#if app.sync && app.sync.conflictos > 0}
                    <button class="btn-secundario px-2.5 py-1.5 text-xs" onclick={abrirConflictos}>
                        <Icono nombre="alerta" clase="h-3.5 w-3.5" />
                        {app.sync.conflictos} conflictos
                    </button>
                {/if}

                <button
                    class="btn-primario px-3 py-1.5 text-xs"
                    disabled={app.ocupado}
                    onclick={() => app.sincronizar()}
                >
                    <Icono nombre="sincronizar" clase="h-3.5 w-3.5 {app.ocupado ? 'animate-spin' : ''}" />
                    {app.ocupado ? 'Sincronizando…' : 'Sincronizar'}
                </button>
            </div>
        </header>

        <main class="flex-1 overflow-y-auto p-3 sm:p-6">
            {#if app.panel === 'inicio'}<Inicio />{/if}
            {#if app.panel === 'expedientes'}<Expedientes />{/if}
            {#if app.panel === 'pa'}<Pa />{/if}
            {#if app.panel === 'darfes'}<Darfes />{/if}
            {#if app.panel === 'documentos'}<Documentos />{/if}
            {#if app.panel === 'pedidos'}<Pedidos />{/if}
            {#if app.panel === 'asignaciones'}<Asignaciones />{/if}
            {#if app.panel === 'almacen'}<Almacen />{/if}
            {#if app.panel === 'entregas'}<Entregas />{/if}
            {#if app.panel === 'custodias'}<Custodias />{/if}
            {#if app.panel === 'devoluciones'}<Devoluciones />{/if}
            {#if app.panel === 'reportes'}<Reportes />{/if}
            {#if app.panel === 'admin'}<Admin />{/if}
            {#if app.panel === 'configuracion' && app.esAdministrador()}<Configuracion />{/if}
        </main>
    </div>
</div>

{#if verPassword}
    <CambiarPassword oncerrar={() => (verPassword = false)} />
{/if}

{#if verConflictos}
    <Modal titulo="Conflictos de sincronización" oncerrar={() => (verConflictos = false)}>
        {#if conflictos.length === 0}
            <p class="text-sm text-slate-500">No hay conflictos pendientes.</p>
        {:else}
            <ul class="space-y-2">
                {#each conflictos as conflicto}
                    <li class="rounded-lg border border-rose-100 bg-rose-50 px-3 py-2 text-sm">
                        <p class="font-medium text-rose-700">{conflicto.tipo ?? 'Operación'}</p>
                        <p class="text-xs text-rose-600">{conflicto.motivo}</p>
                        <p class="mt-1 text-[11px] text-slate-500">{conflicto.creado_en}</p>
                    </li>
                {/each}
            </ul>
            <p class="mt-4 text-xs text-slate-500">
                Un conflicto significa que el servidor rechazó la operación local; requiere revisión
                humana. No se reenvía automáticamente.
            </p>
        {/if}
    </Modal>
{/if}
