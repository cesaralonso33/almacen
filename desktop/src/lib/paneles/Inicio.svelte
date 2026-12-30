<script lang="ts">
    import { onMount } from 'svelte';
    import { api } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Insignia from '../Insignia.svelte';
    import DataTable from '../components/ui/data-table/data-table.svelte';
    import type { ColumnDef } from '@tanstack/svelte-table';
    import type { DataTableFeatures } from '../components/ui/data-table/features.js';
    import { allSettledConcurrent } from '../allSettledConcurrent.js';
    import { POR_PAGINA } from '../paginacion';

    let tablero = $state<Record<string, number> | null>(null);
    let pedidos = $state<any[]>([]);
    let cargando = $state(true);

    const columnas: ColumnDef<DataTableFeatures, any>[] = [
        { accessorKey: 'solicitante_nombre', header: 'Solicitante' },
        { accessorKey: 'estado', header: 'Estado' },
        { accessorKey: 'total', header: 'Renglones' },
        { accessorKey: 'creado_en', header: 'Creado' }
    ];

    const soloModuloFuds = $derived(app.esSoloModuloFuds());

    onMount(() => {
        if (!soloModuloFuds) void cargar();
    });

    async function cargar() {
        cargando = true;
        try {
            const [resultadoTablero, resultadoPedidos] = await allSettledConcurrent(
                () => api<Record<string, number>>('GET', '/api/v1/dashboard'),
                () => api<{ pedidos: any[] }>('GET', '/api/v1/pedidos')
            );

            if (resultadoTablero.status === 'fulfilled') {
                tablero = resultadoTablero.value;
            }
            if (resultadoPedidos.status === 'fulfilled') {
                pedidos = resultadoPedidos.value.pedidos;
            }

            const error = [resultadoTablero, resultadoPedidos].find(
                (resultado) => resultado.status === 'rejected'
            );
            if (error?.status === 'rejected') app.avisar(String(error.reason), 'error');
        } finally {
            cargando = false;
        }
    }

    const tarjetas = [
        { clave: 'pedidos_pendientes', titulo: 'Pedidos pendientes', punto: 'bg-amber-500' },
        { clave: 'pedidos_por_preparar', titulo: 'Por preparar', punto: 'bg-sky-500' },
        { clave: 'en_entrega', titulo: 'En entrega', punto: 'bg-purple-500' },
        { clave: 'custodias_activas', titulo: 'Custodias activas', punto: 'bg-institucional-500' },
        { clave: 'devoluciones_pendientes', titulo: 'Devoluciones por acusar', punto: 'bg-rose-500' },
        { clave: 'no_localizados', titulo: 'No localizados', punto: 'bg-rose-700' }
    ];
</script>

{#if !soloModuloFuds}
<div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
        <p class="text-sm text-slate-500">Resumen operativo del almacén y la cadena de custodia.</p>
        <BotonIcono
            nombre="actualizar"
            etiqueta="Actualizar resumen"
            onclick={cargar}
            disabled={cargando}
        />
    </div>

    <div class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3" aria-busy={cargando}>
        {#each tarjetas as tarjeta}
            <div class="tarjeta p-4 transition hover:border-slate-300">
                <p class="flex items-center gap-2 text-xs font-medium uppercase tracking-wide text-slate-500">
                    <span class="h-1.5 w-1.5 rounded-full {tarjeta.punto}" aria-hidden="true"></span>
                    {tarjeta.titulo}
                </p>
                <p class="mt-2 text-3xl font-semibold tabular-nums text-institucional-700">
                    {tablero?.[tarjeta.clave] ?? (cargando ? '…' : '—')}
                </p>
            </div>
        {/each}
    </div>

    <section class="tarjeta overflow-hidden" aria-busy={cargando}>
        <header class="border-b border-slate-100 px-4 py-2.5">
            <h2 class="text-sm font-semibold text-slate-700">Pedidos recientes</h2>
        </header>
        <div class="p-4">
            <DataTable
                data={pedidos}
                columns={columnas}
                vacio={cargando ? 'Cargando pedidos…' : 'Sin pedidos'}
                tamanoPagina={POR_PAGINA}
                mostrarColumnas
                claseTabla="min-w-[640px]"
            >
                {#snippet celda(cell)}
                    {#if cell.column.id === 'estado'}
                        <Insignia estado={cell.row.original.estado} />
                    {:else if cell.column.id === 'creado_en'}
                        <span class="text-slate-500">
                            {new Date(cell.row.original.creado_en).toLocaleString('es-MX')}
                        </span>
                    {:else}
                        {cell.getValue()}
                    {/if}
                {/snippet}
            </DataTable>
        </div>
    </section>
</div>
{/if}
