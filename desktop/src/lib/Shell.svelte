<script lang="ts">
    import { invoke } from '@tauri-apps/api/core';
    import { app } from './estado.svelte';
    import Modal from './Modal.svelte';
    import Icono from './Icono.svelte';
    import { Badge } from '$lib/components/ui/badge/index.js';
    import { Button } from '$lib/components/ui/button/index.js';
    import * as Sidebar from '$lib/components/ui/sidebar/index.js';
    import { cn } from '$lib/utils.js';
    import CambiarPassword from './CambiarPassword.svelte';
    import AppSidebar from './AppSidebar.svelte';
    import { items } from './navegacion.js';
    import Inicio from './paneles/Inicio.svelte';
    import Expedientes from './paneles/Expedientes.svelte';
    import Pa from './paneles/Pa.svelte';
    import Darfes from './paneles/Darfes.svelte';
    import Fuds from './paneles/Fuds.svelte';
    import Pedidos from './paneles/Pedidos.svelte';
    import Asignaciones from './paneles/Asignaciones.svelte';
    import Almacen from './paneles/Almacen.svelte';
    import Entregas from './paneles/Entregas.svelte';
    import Custodias from './paneles/Custodias.svelte';
    import Devoluciones from './paneles/Devoluciones.svelte';
    import Reportes from './paneles/Reportes.svelte';
    import Admin from './paneles/Admin.svelte';
    import Configuracion from './paneles/Configuracion.svelte';

    let conflictos = $state<any[]>([]);
    let verConflictos = $state(false);
    let verPassword = $state(false);
    let sidebarAbierto = $state(leerPreferenciaSidebar());

    function leerPreferenciaSidebar(): boolean {
        try {
            return window.localStorage.getItem('custodia.menu.contraido') !== '1';
        } catch {
            return true;
        }
    }

    function guardarPreferenciaSidebar(abierto: boolean) {
        try {
            window.localStorage.setItem('custodia.menu.contraido', abierto ? '0' : '1');
        } catch {
            // Sin almacenamiento local: la preferencia solo dura la sesión actual.
        }
    }

    const titulo = $derived(
        app.esSoloAdministrativo()
            ? 'DARFES'
            : app.esSoloModuloFuds()
              ? 'FUDs'
              : (items.find((item) => item.id === app.panel)?.etiqueta ?? 'Inicio')
    );
    const estadoSync = $derived(app.sync?.estado ?? 'SIN_CONEXION');
    const claseSync = $derived(
        estadoSync === 'EN_LINEA'
            ? 'bg-emerald-100 text-emerald-700'
            : estadoSync === 'ERROR'
              ? 'bg-rose-100 text-rose-700'
              : 'bg-slate-200 text-slate-600'
    );
    const puntoSync = $derived(
        estadoSync === 'EN_LINEA'
            ? 'bg-emerald-500'
            : estadoSync === 'ERROR'
              ? 'bg-rose-500'
              : 'bg-slate-400'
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

<Sidebar.Provider
    bind:open={sidebarAbierto}
    onOpenChange={guardarPreferenciaSidebar}
    class="h-screen overflow-hidden"
>
    <AppSidebar
        onCambiarPassword={() => (verPassword = true)}
        onCerrarSesion={() => app.salir()}
    />

    <div class="flex min-w-0 flex-1 flex-col">
        <header
            class="flex flex-wrap items-center justify-between gap-2 border-b border-slate-200/80 bg-white/90 px-3 py-2.5 shadow-sm backdrop-blur sm:px-6"
        >
            <div class="flex min-w-0 items-center gap-2">
                <Sidebar.Trigger class="h-8 w-8" />
                <h2 class="truncate text-base font-semibold text-slate-800 sm:text-lg">{titulo}</h2>
            </div>

            <div class="flex flex-wrap items-center gap-2 sm:gap-3">
                {#if app.inseguro}
                    <Badge
                        variant="outline"
                        class="border-0 bg-amber-100 text-amber-800"
                        title="La conexión no está cifrada. Use solo en red cerrada o VPN."
                    >
                        Sin cifrado
                    </Badge>
                {/if}
                {#if !app.esSoloAdministrativo() && !app.esSoloModuloFuds()}
                    <Badge
                        variant="outline"
                        class={cn('insignia inline-flex items-center gap-1.5 border-0', claseSync)}
                    >
                        <span class="h-1.5 w-1.5 rounded-full {puntoSync}" aria-hidden="true"></span>
                        {estadoSync === 'EN_LINEA'
                            ? 'En línea'
                            : estadoSync === 'ERROR'
                              ? 'Error de sincronización'
                              : 'Sin conexión'}
                    </Badge>

                    {#if app.sync && app.sync.pendientes > 0}
                        <span class="text-xs text-slate-500">{app.sync.pendientes} pendientes</span>
                    {/if}

                    {#if app.sync && app.sync.conflictos > 0}
                        <Button variant="outline" size="sm" onclick={abrirConflictos}>
                            <Icono nombre="alerta" clase="h-3.5 w-3.5" />
                            {app.sync.conflictos} conflictos
                        </Button>
                    {/if}

                    <Button size="sm" disabled={app.ocupado} onclick={() => app.sincronizar()}>
                        <Icono
                            nombre="sincronizar"
                            clase="h-3.5 w-3.5 {app.ocupado ? 'animate-spin' : ''}"
                        />
                        {app.ocupado ? 'Sincronizando…' : 'Sincronizar'}
                    </Button>
                {/if}
            </div>
        </header>

        <main class="flex-1 overflow-y-auto p-3 sm:p-6">
            {#if app.esSoloAdministrativo()}
                <Darfes />
            {:else if app.esSoloModuloFuds()}
                <Fuds />
            {:else}
                {#if app.panel === 'inicio'}<Inicio />{/if}
                {#if app.panel === 'expedientes'}<Expedientes />{/if}
                {#if app.panel === 'pa'}<Pa />{/if}
                {#if app.panel === 'darfes'}<Darfes />{/if}
                {#if app.panel === 'fuds'}<Fuds />{/if}
                {#if app.panel === 'pedidos'}<Pedidos />{/if}
                {#if app.panel === 'asignaciones'}<Asignaciones />{/if}
                {#if app.panel === 'almacen'}<Almacen />{/if}
                {#if app.panel === 'entregas'}<Entregas />{/if}
                {#if app.panel === 'custodias'}<Custodias />{/if}
                {#if app.panel === 'devoluciones'}<Devoluciones />{/if}
                {#if app.panel === 'reportes'}<Reportes />{/if}
                {#if app.panel === 'admin'}<Admin />{/if}
                {#if app.panel === 'configuracion' && app.esAdministrador()}<Configuracion />{/if}
            {/if}
        </main>
    </div>
</Sidebar.Provider>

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
