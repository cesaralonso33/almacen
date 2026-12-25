<script lang="ts">
    import { onMount } from 'svelte';
    import { invoke } from '@tauri-apps/api/core';
    import { api, type Expediente, type PedidoResumen } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Icono from '../Icono.svelte';
    import Insignia from '../Insignia.svelte';
    import Modal from '../Modal.svelte';
    import DataTable from '../components/ui/data-table/data-table.svelte';
    import type { ColumnDef } from '@tanstack/svelte-table';
    import type { DataTableFeatures } from '../components/ui/data-table/features.js';
    import { POR_PAGINA } from '../paginacion';

    let pedidos = $state<PedidoResumen[]>([]);
    let creando = $state(false);
    let busqueda = $state('');
    let resultados = $state<Expediente[]>([]);
    let seleccion = $state<string[]>([]);
    let detalle = $state<any>(null);
    let motivoCancelacion = $state('');
    let cargando = $state(true);
    let buscando = $state(false);
    let creandoEnvio = $state(false);
    let cancelando = $state(false);
    let haBuscado = $state(false);

    const POR_BUSQUEDA = 8;
    const columnasPedidos: ColumnDef<DataTableFeatures, PedidoResumen>[] = [
        { accessorKey: 'solicitante_nombre', header: 'Solicitante' },
        { accessorKey: 'estado', header: 'Estado' },
        { accessorKey: 'total', header: 'Total' },
        { accessorKey: 'entregados', header: 'Entregados' },
        { accessorKey: 'descartados', header: 'Descartados' },
        { accessorKey: 'creado_en', header: 'Creado' }
    ];
    const columnasBusqueda: ColumnDef<DataTableFeatures, Expediente>[] = [
        { id: 'seleccion', header: '', enableSorting: false },
        { accessorKey: 'numero', header: 'Número' },
        { accessorKey: 'descripcion', header: 'Descripción' },
        { accessorKey: 'estado', header: 'Estado' }
    ];

    onMount(cargar);

    async function cargar() {
        cargando = true;
        try {
            const respuesta = await api<{ pedidos: PedidoResumen[] }>('GET', '/api/v1/pedidos');
            pedidos = respuesta.pedidos;
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cargando = false;
        }
    }

    async function buscarExpedientes() {
        if (buscando) return;
        buscando = true;
        try {
            const respuesta = await api<{ expedientes: Expediente[] }>(
                'GET',
                `/api/v1/expedientes?buscar=${encodeURIComponent(busqueda)}`
            );
            resultados = respuesta.expedientes;
            haBuscado = true;
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            buscando = false;
        }
    }

    function abrirNuevoPedido() {
        busqueda = '';
        resultados = [];
        seleccion = [];
        haBuscado = false;
        creando = true;
    }

    function alternar(id: string) {
        seleccion = seleccion.includes(id)
            ? seleccion.filter((valor) => valor !== id)
            : [...seleccion, id];
    }

    async function crear() {
        if (seleccion.length === 0 || creandoEnvio) return;
        creandoEnvio = true;
        try {
            await api('POST', '/api/v1/pedidos', { expedientes: seleccion });
            app.avisar('Pedido creado');
            creando = false;
            seleccion = [];
            resultados = [];
            busqueda = '';
            haBuscado = false;
            await cargar();
            await app.sincronizar(true);
        } catch (error) {
            const mensaje = String(error);
            if (mensaje.toLowerCase().includes('sin conexión')) {
                try {
                    await invoke('crear_pedido_local', { expedientes: seleccion });
                    app.avisar(
                        'Sin conexión: pedido guardado localmente y pendiente de sincronizar',
                        'error'
                    );
                    creando = false;
                    seleccion = [];
                    resultados = [];
                    busqueda = '';
                    haBuscado = false;
                    await app.refrescarSync();
                } catch (localError) {
                    app.avisar(String(localError), 'error');
                }
            } else {
                app.avisar(mensaje, 'error');
            }
        } finally {
            creandoEnvio = false;
        }
    }

    async function ver(id: string) {
        try {
            detalle = await api<any>('GET', `/api/v1/pedidos/${id}`);
        } catch (error) {
            app.avisar(String(error), 'error');
        }
    }

    async function cancelar() {
        if (!detalle || cancelando) return;
        if (!motivoCancelacion.trim()) {
            app.avisar('Escribe el motivo de cancelación', 'error');
            return;
        }
        cancelando = true;
        try {
            await api('POST', `/api/v1/pedidos/${detalle.id}/cancelar`, {
                motivo: motivoCancelacion.trim()
            });
            app.avisar('Pedido cancelado');
            detalle = null;
            motivoCancelacion = '';
            await cargar();
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cancelando = false;
        }
    }
</script>

<div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
        <p class="text-sm text-slate-500">
            {cargando ? 'Cargando pedidos…' : `${pedidos.length} pedidos`}
        </p>
        <div class="flex items-center gap-1">
            <BotonIcono
                nombre="actualizar"
                etiqueta="Actualizar"
                onclick={cargar}
                disabled={cargando}
            />
            {#if app.permiso('pedidos:crear')}
                <button class="btn-primario ml-1 px-3 py-1.5 text-xs" onclick={abrirNuevoPedido}>
                    <Icono nombre="mas" clase="h-3.5 w-3.5" />
                    Nuevo pedido
                </button>
            {/if}
        </div>
    </div>

    <div class="tarjeta overflow-hidden p-4" aria-busy={cargando}>
        <DataTable
            data={pedidos}
            columns={columnasPedidos}
            vacio={cargando ? 'Cargando pedidos…' : 'Sin pedidos'}
            tamanoPagina={POR_PAGINA}
            mostrarColumnas
            onRowClick={(pedido) => ver(pedido.id)}
            filaClase={() =>
                'focus-visible:bg-institucional-50 focus-visible:ring-institucional-500'}
            claseTabla="min-w-[800px]"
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
</div>

{#if creando}
    <Modal
        titulo="Nuevo pedido"
        oncerrar={() => {
            if (!creandoEnvio) creando = false;
        }}
    >
        <div class="space-y-4">
            <div class="flex gap-2">
                <input
                    class="campo"
                    placeholder="Buscar expediente…"
                    aria-label="Buscar expedientes"
                    bind:value={busqueda}
                    onkeydown={(e) => e.key === 'Enter' && buscarExpedientes()}
                />
                <button
                    class="btn-secundario"
                    disabled={buscando}
                    onclick={buscarExpedientes}
                >
                    {buscando ? 'Buscando…' : 'Buscar'}
                </button>
            </div>

            <div class="rounded-lg border border-slate-200 p-2">
                <DataTable
                    data={buscando ? [] : resultados}
                    columns={columnasBusqueda}
                    vacio={buscando
                        ? 'Buscando…'
                        : haBuscado
                          ? 'Sin resultados'
                          : 'Escribe para buscar expedientes'}
                    tamanoPagina={POR_BUSQUEDA}
                    ordenar={false}
                    claseTabla="min-w-[720px]"
                >
                    {#snippet celda(cell)}
                        {#if cell.column.id === 'seleccion'}
                            <input
                                class="accent-primary"
                                type="checkbox"
                                aria-label={`Seleccionar expediente ${cell.row.original.numero}`}
                                checked={seleccion.includes(cell.row.original.id)}
                                onchange={() => alternar(cell.row.original.id)}
                            />
                        {:else if cell.column.id === 'numero'}
                            <span class="font-medium">{cell.getValue()}</span>
                        {:else if cell.column.id === 'descripcion'}
                            <span class="text-slate-600">{cell.getValue()}</span>
                        {:else if cell.column.id === 'estado'}
                            <Insignia estado={cell.row.original.estado} />
                        {/if}
                    {/snippet}
                </DataTable>
            </div>

            <div class="flex items-center justify-between">
                <p class="text-sm text-slate-500">{seleccion.length} seleccionados</p>
                <button
                    class="btn-primario"
                    disabled={seleccion.length === 0 || creandoEnvio}
                    onclick={crear}
                >
                    {creandoEnvio ? 'Creando…' : 'Crear pedido'}
                </button>
            </div>
        </div>
    </Modal>
{/if}

{#if detalle}
    <Modal
        titulo="Detalle del pedido"
        oncerrar={() => {
            if (!cancelando) detalle = null;
        }}
    >
        <div class="mb-3 flex items-center gap-3">
            <Insignia estado={detalle.estado} />
            <span class="text-sm text-slate-500">
                {detalle.entregados} entregados · {detalle.descartados} descartados ·
                {detalle.items.length} renglones
            </span>
        </div>

        <ul class="divide-y divide-slate-100 rounded-lg border border-slate-200">
            {#each detalle.items as item}
                <li class="flex items-center justify-between px-3 py-2 text-sm">
                    <div>
                        <p class="font-medium text-slate-700">{item.numero}</p>
                        <p class="text-xs text-slate-500">{item.descripcion}</p>
                    </div>
                    <Insignia estado={item.estado} />
                </li>
            {/each}
        </ul>

        {#if detalle.cancelado_motivo}
            <p class="mt-3 text-sm text-rose-600">Cancelado: {detalle.cancelado_motivo}</p>
        {/if}

        {#if detalle.estado === 'PENDIENTE' || detalle.estado === 'EN_PROCESO'}
            <div class="mt-5 space-y-2 border-t border-slate-100 pt-4">
                <label class="block text-sm font-medium text-slate-600" for="motivo-cancelar">
                    Motivo de cancelación
                </label>
                <input
                    id="motivo-cancelar"
                    class="campo"
                    bind:value={motivoCancelacion}
                    disabled={cancelando}
                />
                <button class="btn-peligro" disabled={cancelando} onclick={cancelar}>
                    {cancelando ? 'Cancelando…' : 'Cancelar pedido'}
                </button>
            </div>
        {/if}
    </Modal>
{/if}
