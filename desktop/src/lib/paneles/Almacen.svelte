<script lang="ts">
    import { onMount } from 'svelte';
    import { api, type PedidoResumen } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Icono from '../Icono.svelte';
    import Insignia from '../Insignia.svelte';
    import Modal from '../Modal.svelte';
    import Paginacion from '../Paginacion.svelte';
    import { POR_PAGINA, recortar, totalPaginas } from '../paginacion';

    let pedidos = $state<PedidoResumen[]>([]);
    let detalle = $state<any>(null);
    let descartando = $state<string | null>(null);
    let motivo = $state('NO_LOCALIZADO');
    let detalleMotivo = $state('');
    let pagina = $state(1);
    let cargando = $state(true);
    let procesandoId = $state<string | null>(null);
    let descartandoProcesando = $state(false);
    let despachando = $state(false);

    const paginas = $derived(totalPaginas(pedidos.length, POR_PAGINA));
    const visibles = $derived(recortar(pedidos, pagina, POR_PAGINA));
    const preparados = $derived(
        detalle ? detalle.items.filter((item: any) => item.estado === 'PREPARADO') : []
    );

    const motivos = [
        { clave: 'NO_LOCALIZADO', texto: 'No localizado' },
        { clave: 'NO_DISPONIBLE', texto: 'No disponible' },
        { clave: 'EN_CUSTODIA_OTRO', texto: 'En custodia de otro usuario' },
        { clave: 'REGISTRO_ERRONEO', texto: 'Registro erróneo' },
        { clave: 'OTRO', texto: 'Otro (requiere descripción)' }
    ];

    onMount(cargar);

    async function cargar() {
        cargando = true;
        try {
            const respuesta = await api<{ pedidos: PedidoResumen[] }>('GET', '/api/v1/pedidos');
            pedidos = respuesta.pedidos.filter(
                (pedido) => pedido.estado === 'PENDIENTE' || pedido.estado === 'EN_PROCESO' || pedido.estado === 'PARCIAL'
            );
            pagina = 1;
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cargando = false;
        }
    }

    async function abrir(id: string) {
        try {
            detalle = await api<any>('GET', `/api/v1/pedidos/${id}`);
        } catch (error) {
            app.avisar(String(error), 'error');
        }
    }

    async function preparar(itemId: string) {
        if (procesandoId) return;
        procesandoId = itemId;
        try {
            await api('POST', `/api/v1/items/${itemId}/preparar`, {});
            app.avisar('Renglón preparado');
            await abrir(detalle.id);
            await cargar();
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            procesandoId = null;
        }
    }

    async function confirmarDescarte() {
        if (!descartando || descartandoProcesando) return;
        if (motivo === 'OTRO' && !detalleMotivo.trim()) {
            app.avisar('Describe el motivo del descarte', 'error');
            return;
        }
        descartandoProcesando = true;
        try {
            await api('POST', `/api/v1/items/${descartando}/descartar`, {
                motivo_clave: motivo,
                detalle: detalleMotivo.trim() || null
            });
            app.avisar('Renglón descartado');
            descartando = null;
            detalleMotivo = '';
            motivo = 'NO_LOCALIZADO';
            await abrir(detalle.id);
            await cargar();
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            descartandoProcesando = false;
        }
    }

    async function despachar() {
        const items = preparados.map((item: any) => item.id);
        if (items.length === 0 || despachando) return;
        despachando = true;
        try {
            await api('POST', '/api/v1/entregas', { item_ids: items });
            app.avisar(`${items.length} renglón(es) despachados`);
            detalle = null;
            await cargar();
            await app.sincronizar(true);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            despachando = false;
        }
    }

    function cerrarDetalle() {
        if (procesandoId || descartandoProcesando || despachando) return;
        detalle = null;
    }
</script>

<div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
        <p class="text-sm text-slate-500">
            {cargando ? 'Cargando pedidos…' : `${pedidos.length} pedidos por atender`}
        </p>
        <BotonIcono
            nombre="actualizar"
            etiqueta="Actualizar"
            onclick={cargar}
            disabled={cargando}
        />
    </div>

    <div class="tarjeta overflow-hidden" aria-busy={cargando}>
        <div class="overflow-x-auto"><table class="tabla min-w-[640px]">
            <thead>
                <tr>
                    <th>Solicitante</th>
                    <th>Estado</th>
                    <th>Renglones</th>
                    <th>Creado</th>
                </tr>
            </thead>
            <tbody>
                {#each visibles as pedido}
                    <tr
                        class="cursor-pointer transition focus-visible:bg-institucional-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-institucional-500"
                        tabindex="0"
                        onclick={() => abrir(pedido.id)}
                        onkeydown={(evento) => {
                            if (evento.key === 'Enter' || evento.key === ' ') {
                                evento.preventDefault();
                                abrir(pedido.id);
                            }
                        }}
                    >
                        <td>{pedido.solicitante_nombre}</td>
                        <td><Insignia estado={pedido.estado} /></td>
                        <td>{pedido.total}</td>
                        <td class="text-slate-500">{new Date(pedido.creado_en).toLocaleString('es-MX')}</td>
                    </tr>
                {/each}
                {#if pedidos.length === 0}
                    <tr>
                        <td colspan="4" class="py-8 text-center text-slate-400">
                            {cargando ? 'Cargando pedidos…' : 'Sin pedidos por atender'}
                        </td>
                    </tr>
                {/if}
            </tbody>
        </table></div>
        <Paginacion {pagina} {paginas} total={pedidos.length} onCambiar={(valor) => (pagina = valor)} />
    </div>
</div>

{#if detalle}
    <Modal titulo="Preparar pedido" oncerrar={cerrarDetalle}>
        <ul class="divide-y divide-slate-100 rounded-lg border border-slate-200">
            {#each detalle.items as item}
                <li class="px-3 py-3">
                    <div class="flex items-center justify-between gap-3">
                        <div>
                            <p class="font-medium text-slate-700">{item.numero}</p>
                            <p class="text-xs text-slate-500">{item.descripcion}</p>
                        </div>
                        <div class="flex items-center gap-2">
                            <Insignia estado={item.estado} />
                            {#if item.estado === 'PENDIENTE'}
                                <button
                                    class="btn-secundario px-2.5 py-1 text-xs"
                                    disabled={procesandoId !== null}
                                    onclick={() => preparar(item.id)}
                                >
                                    {procesandoId === item.id ? 'Preparando…' : 'Preparar'}
                                </button>
                                <button
                                    class="btn-secundario px-2.5 py-1 text-xs"
                                    disabled={procesandoId !== null || descartandoProcesando}
                                    onclick={() => (descartando = item.id)}
                                >
                                    Descartar
                                </button>
                            {/if}
                        </div>
                    </div>

                    {#if descartando === item.id}
                        <div class="mt-3 space-y-2 rounded-lg border border-slate-200 bg-slate-50 p-3">
                            <label class="block">
                                <span class="mb-1 block text-xs font-medium text-slate-500">Motivo</span>
                                <select
                                    class="campo py-1.5 text-sm"
                                    bind:value={motivo}
                                    disabled={descartandoProcesando}
                                >
                                    {#each motivos as opcion}
                                        <option value={opcion.clave}>{opcion.texto}</option>
                                    {/each}
                                </select>
                            </label>
                            {#if motivo === 'OTRO'}
                                <label class="block">
                                    <span class="mb-1 block text-xs font-medium text-slate-500">
                                        Descripción
                                    </span>
                                    <input
                                        class="campo py-1.5 text-sm"
                                        placeholder="Descripción obligatoria"
                                        bind:value={detalleMotivo}
                                        disabled={descartandoProcesando}
                                    />
                                </label>
                            {/if}
                            <div class="flex gap-2">
                                <button
                                    class="btn-peligro"
                                    disabled={descartandoProcesando}
                                    onclick={confirmarDescarte}
                                >
                                    {descartandoProcesando ? 'Descartando…' : 'Confirmar descarte'}
                                </button>
                                <button
                                    class="btn-secundario"
                                    disabled={descartandoProcesando}
                                    onclick={() => (descartando = null)}
                                >
                                    Volver
                                </button>
                            </div>
                        </div>
                    {/if}
                </li>
            {/each}
        </ul>

        <div class="mt-4 flex items-center justify-between gap-3 border-t border-slate-100 pt-4">
            <p class="text-xs text-slate-500">
                {preparados.length} renglón(es) listos para despacho
            </p>
            <button
                class="btn-primario"
                disabled={preparados.length === 0 || despachando}
                onclick={despachar}
            >
                {despachando
                    ? 'Despachando…'
                    : preparados.length > 0
                      ? `Despachar preparados (${preparados.length})`
                      : 'Despachar preparados'}
            </button>
        </div>
    </Modal>
{/if}
