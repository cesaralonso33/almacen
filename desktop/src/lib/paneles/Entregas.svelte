<script lang="ts">
    import { onMount } from 'svelte';
    import { api } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import DataTable from '../components/ui/data-table/data-table.svelte';
    import type { ColumnDef } from '@tanstack/svelte-table';
    import type { DataTableFeatures } from '../components/ui/data-table/features.js';
    import { POR_PAGINA } from '../paginacion';

    let entregas = $state<any[]>([]);
    let cargando = $state(true);
    let confirmandoId = $state<string | null>(null);

    const columnas: ColumnDef<DataTableFeatures, any>[] = [
        { accessorKey: 'numero', header: 'Expediente' },
        { accessorKey: 'descripcion', header: 'Descripción' },
        { accessorKey: 'entregador', header: 'Entregó' },
        { accessorKey: 'creada_en', header: 'Despachada' },
        { id: 'acciones', header: '', enableSorting: false }
    ];

    onMount(cargar);

    async function cargar() {
        cargando = true;
        try {
            const respuesta = await api<{ entregas: any[] }>('GET', '/api/v1/entregas/pendientes');
            entregas = respuesta.entregas;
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
            await api('POST', `/api/v1/entregas/${id}/confirmar`, {});
            app.avisar('Recepción confirmada');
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
            <p class="text-sm font-medium text-slate-700">Pendientes de mi acuse</p>
            <p class="text-xs text-slate-500">
                {cargando ? 'Cargando entregas…' : `${entregas.length} entregas por confirmar`}
            </p>
        </div>
        <BotonIcono
            nombre="actualizar"
            etiqueta="Actualizar"
            onclick={cargar}
            disabled={cargando}
        />
    </div>

    <div class="tarjeta overflow-hidden p-4" aria-busy={cargando}>
        <DataTable
            data={entregas}
            columns={columnas}
            vacio={cargando ? 'Cargando entregas…' : 'No hay entregas pendientes de acuse'}
            tamanoPagina={POR_PAGINA}
            mostrarColumnas
            claseTabla="min-w-[640px]"
        >
            {#snippet celda(cell)}
                {#if cell.column.id === 'numero'}
                    <span class="font-medium">{cell.getValue()}</span>
                {:else if cell.column.id === 'descripcion'}
                    <span class="text-slate-600">{cell.getValue()}</span>
                {:else if cell.column.id === 'entregador'}
                    <span class="text-slate-500">{cell.getValue()}</span>
                {:else if cell.column.id === 'creada_en'}
                    <span class="text-slate-500">
                        {new Date(cell.row.original.creada_en).toLocaleString('es-MX')}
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
                                : 'Confirmar recepción'}
                        </button>
                    </div>
                {/if}
            {/snippet}
        </DataTable>
    </div>
</div>
