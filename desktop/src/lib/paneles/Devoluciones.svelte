<script lang="ts">
    import { onMount } from 'svelte';
    import { api } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Icono from '../Icono.svelte';
    import DataTable from '../components/ui/data-table/data-table.svelte';
    import type { ColumnDef } from '@tanstack/svelte-table';
    import type { DataTableFeatures } from '../components/ui/data-table/features.js';
    import { POR_PAGINA } from '../paginacion';

    let devoluciones = $state<any[]>([]);
    let buscar = $state('');
    let cargando = $state(true);
    let confirmandoId = $state<string | null>(null);

    const columnas: ColumnDef<DataTableFeatures, any>[] = [
        { accessorKey: 'numero', header: 'Expediente' },
        { accessorKey: 'custodio', header: 'Custodio' },
        { accessorKey: 'solicitada_en', header: 'Solicitada' },
        { accessorKey: 'observaciones', header: 'Observaciones' },
        { id: 'acciones', header: '', enableSorting: false }
    ];

    function normalizar(valor: unknown): string {
        return String(valor ?? '')
            .toLocaleLowerCase('es-MX')
            .normalize('NFD')
            .replace(/[\u0300-\u036f]/g, '');
    }

    const devolucionesFiltradas = $derived.by(() => {
        const termino = normalizar(buscar).trim();
        if (!termino) return devoluciones;
        return devoluciones.filter((devolucion) =>
            [devolucion.numero, devolucion.custodio, devolucion.observaciones]
                .map((valor) => normalizar(valor))
                .some((valor) => valor.includes(termino))
        );
    });
    onMount(cargar);

    async function cargar() {
        cargando = true;
        try {
            const respuesta = await api<{ devoluciones: any[] }>('GET', '/api/v1/devoluciones');
            devoluciones = respuesta.devoluciones;
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cargando = false;
        }
    }

    async function confirmar(id: string) {
        if (confirmandoId) return;
        confirmandoId = id;
        try {
            await api('POST', `/api/v1/devoluciones/${id}/confirmar`, {});
            app.avisar('Recepción confirmada; la custodia queda cerrada');
            await cargar();
            await app.sincronizar(true);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            confirmandoId = null;
        }
    }
</script>

<div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
            <p class="text-sm font-medium text-slate-700">Pendientes de acuse en almacén</p>
            <p class="text-xs text-slate-500">
                {cargando
                    ? 'Cargando devoluciones…'
                    : `${devoluciones.length} devoluciones por confirmar`}
            </p>
        </div>
        <BotonIcono
            nombre="actualizar"
            etiqueta="Actualizar"
            onclick={cargar}
            disabled={cargando}
        />
    </div>

    <div class="tarjeta overflow-hidden" aria-busy={cargando}>
        <div class="barra-herramientas">
            <div class="relative min-w-0 flex-1 sm:max-w-sm">
                <Icono
                    nombre="buscar"
                    clase="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                />
                <input
                    class="campo border-transparent bg-slate-50 pl-9 focus:bg-white"
                    type="search"
                    placeholder="Buscar por expediente, custodio u observaciones…"
                    aria-label="Buscar devoluciones"
                    bind:value={buscar}
                />
            </div>
        </div>
        <div class="p-4">
            <DataTable
                data={devolucionesFiltradas}
                columns={columnas}
                vacio={cargando
                    ? 'Cargando devoluciones…'
                    : devoluciones.length === 0
                      ? 'No hay devoluciones pendientes'
                      : 'Sin resultados para la búsqueda'}
                tamanoPagina={POR_PAGINA}
                mostrarColumnas
                claseTabla="min-w-[640px]"
            >
                {#snippet celda(cell)}
                    {#if cell.column.id === 'numero'}
                        <span class="font-medium">{cell.getValue()}</span>
                    {:else if cell.column.id === 'custodio'}
                        <span class="text-slate-600">{cell.getValue()}</span>
                    {:else if cell.column.id === 'solicitada_en'}
                        <span class="text-slate-500">
                            {new Date(cell.row.original.solicitada_en).toLocaleString('es-MX')}
                        </span>
                    {:else if cell.column.id === 'observaciones'}
                        <span class="text-slate-500">
                            {cell.row.original.observaciones ?? '—'}
                        </span>
                    {:else if cell.column.id === 'acciones'}
                        <div class="text-right">
                            <button
                                class="btn-primario px-2.5 py-1 text-xs"
                                disabled={confirmandoId !== null}
                                onclick={() => confirmar(cell.row.original.id)}
                            >
                                {confirmandoId === cell.row.original.id
                                    ? 'Confirmando…'
                                    : 'Acusar recepción'}
                            </button>
                        </div>
                    {/if}
                {/snippet}
            </DataTable>
        </div>
    </div>
</div>
