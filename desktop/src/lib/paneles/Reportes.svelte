<script lang="ts">
    import { onMount } from 'svelte';
    import { api, type PedidoResumen } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Insignia from '../Insignia.svelte';
    import Paginacion from '../Paginacion.svelte';
    import { allSettledConcurrent } from '../allSettledConcurrent.js';
    import { POR_PAGINA, recortar, totalPaginas } from '../paginacion';

    let tablero = $state<Record<string, number> | null>(null);
    let pedidos = $state<PedidoResumen[]>([]);
    let altas = $state<any>(null);
    let agrupacion = $state<'por_dia' | 'por_mes' | 'por_anio'>('por_mes');
    let paginaAltas = $state(1);
    let pagina = $state(1);
    let cargando = $state(true);

    const etiquetasTablero: Record<string, string> = {
        pedidos_pendientes: 'Pedidos pendientes',
        pedidos_por_preparar: 'Pedidos por preparar',
        en_entrega: 'En entrega',
        custodias_activas: 'Custodias activas',
        devoluciones_pendientes: 'Devoluciones por acusar',
        no_localizados: 'No localizados'
    };

    function etiquetaTablero(clave: string): string {
        return (
            etiquetasTablero[clave] ??
            clave.replaceAll('_', ' ').replace(/^./, (letra) => letra.toUpperCase())
        );
    }

    const agrupaciones: Array<{ clave: 'por_dia' | 'por_mes' | 'por_anio'; etiqueta: string }> = [
        { clave: 'por_dia', etiqueta: 'Día' },
        { clave: 'por_mes', etiqueta: 'Mes' },
        { clave: 'por_anio', etiqueta: 'Año' }
    ];

    const paginas = $derived(totalPaginas(pedidos.length, POR_PAGINA));
    const visibles = $derived(recortar(pedidos, pagina, POR_PAGINA));

    const filasAltasTodas = $derived<any[]>(altas ? (altas[agrupacion] ?? []) : []);
    const paginasAltas = $derived(totalPaginas(filasAltasTodas.length, POR_PAGINA));
    const filasAltas = $derived(recortar(filasAltasTodas, paginaAltas, POR_PAGINA));

    function cambiarAgrupacion(clave: 'por_dia' | 'por_mes' | 'por_anio') {
        agrupacion = clave;
        paginaAltas = 1;
    }

    onMount(cargar);

    async function cargar() {
        cargando = true;
        try {
            const [resultadoTablero, resultadoPedidos, resultadoAltas] = await allSettledConcurrent(
                () => api<Record<string, number>>('GET', '/api/v1/dashboard'),
                () => api<{ pedidos: PedidoResumen[] }>('GET', '/api/v1/pedidos'),
                () => api('GET', '/api/v1/reportes/altas')
            );

            if (resultadoTablero.status === 'fulfilled') {
                tablero = resultadoTablero.value;
            }
            if (resultadoPedidos.status === 'fulfilled') {
                pedidos = resultadoPedidos.value.pedidos;
                pagina = 1;
            }
            paginaAltas = 1;

            if (resultadoAltas.status === 'fulfilled') {
                altas = resultadoAltas.value;
            } else {
                altas = null;
            }

            const error = [resultadoTablero, resultadoPedidos, resultadoAltas].find(
                (resultado) => resultado.status === 'rejected'
            );
            if (error?.status === 'rejected') app.avisar(String(error.reason), 'error');
        } finally {
            cargando = false;
        }
    }

    const porEstado = $derived(
        pedidos.reduce<Record<string, number>>((acumulado, pedido) => {
            acumulado[pedido.estado] = (acumulado[pedido.estado] ?? 0) + 1;
            return acumulado;
        }, {})
    );
</script>

<div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
        <p class="text-sm text-slate-500">
            {cargando ? 'Cargando reportes…' : 'Indicadores de pedidos, altas y movimientos.'}
        </p>
        <BotonIcono
            nombre="actualizar"
            etiqueta="Actualizar reportes"
            onclick={cargar}
            disabled={cargando}
        />
    </div>

    <section class="grid gap-3 sm:grid-cols-3" aria-busy={cargando}>
        {#if tablero === null && cargando}
            <div class="tarjeta p-4 text-sm text-slate-500">Cargando indicadores…</div>
        {:else if Object.keys(tablero ?? {}).length === 0}
            <div class="tarjeta p-4 text-sm text-slate-500">Sin indicadores disponibles.</div>
        {:else}
            {#each Object.entries(tablero ?? {}) as [clave, valor]}
                <div class="tarjeta p-4">
                    <p class="text-xs font-medium text-slate-500">{etiquetaTablero(clave)}</p>
                    <p class="mt-2 text-2xl font-semibold tabular-nums tracking-tight text-institucional-700">
                        {valor}
                    </p>
                </div>
            {/each}
        {/if}
    </section>

    <section class="tarjeta p-5">
        <h2 class="mb-4 text-sm font-semibold text-slate-800">Pedidos por estado</h2>
        <div class="flex flex-wrap gap-2">
            {#each Object.entries(porEstado) as [estado, cantidad]}
                <div
                    class="flex items-center gap-2 rounded-lg border border-slate-200 bg-slate-50/50 px-3 py-1.5"
                >
                    <Insignia {estado} />
                    <span class="text-sm font-semibold tabular-nums text-slate-700">{cantidad}</span>
                </div>
            {/each}
            {#if Object.keys(porEstado).length === 0}
                <p class="text-sm text-slate-400">
                    {cargando ? 'Cargando pedidos…' : 'Sin pedidos registrados'}
                </p>
            {/if}
        </div>
    </section>

    <section class="tarjeta p-5">
        <div class="mb-4 flex flex-wrap items-center justify-between gap-2">
            <div>
                <h2 class="text-sm font-semibold text-slate-800">Expedientes nuevos por usuario</h2>
                <p class="mt-0.5 text-xs text-slate-500">
                    Altas con custodia inicial · {altas?.total ?? 0} en total
                </p>
            </div>
            <div class="segmentado">
                {#each agrupaciones as opcion}
                    <button
                        class={agrupacion === opcion.clave ? 'segmentado-activo' : ''}
                        type="button"
                        aria-pressed={agrupacion === opcion.clave}
                        onclick={() => cambiarAgrupacion(opcion.clave)}
                    >
                        {opcion.etiqueta}
                    </button>
                {/each}
            </div>
        </div>

        <div class="overflow-x-auto"><table class="tabla min-w-[560px]">
            <thead>
                <tr>
                    <th>Periodo</th>
                    <th>Usuario</th>
                    <th class="text-right">Expedientes</th>
                </tr>
            </thead>
            <tbody>
                {#each filasAltas as fila}
                    <tr>
                        <td class="font-mono text-xs text-slate-600">{fila.periodo}</td>
                        <td>{fila.usuario}</td>
                        <td class="text-right font-semibold">{fila.total}</td>
                    </tr>
                {/each}
                {#if filasAltasTodas.length === 0}
                    <tr>
                        <td colspan="3" class="py-6 text-center text-slate-400">
                            {cargando ? 'Cargando altas…' : 'Sin altas registradas'}
                        </td>
                    </tr>
                {/if}
            </tbody>
        </table></div>
        <Paginacion
            pagina={paginaAltas}
            paginas={paginasAltas}
            total={filasAltasTodas.length}
            onCambiar={(valor) => (paginaAltas = valor)}
        />
    </section>

    <section class="tarjeta overflow-hidden" aria-busy={cargando}>
        <header class="border-b border-slate-100 px-4 py-3">
            <h2 class="text-sm font-semibold text-slate-800">Detalle de pedidos</h2>
        </header>
        <div class="max-h-[50vh] overflow-auto">
            <table class="tabla">
                <thead>
                    <tr>
                        <th>Pedido</th>
                        <th>Solicitante</th>
                        <th>Estado</th>
                        <th>Total</th>
                        <th>Entregados</th>
                        <th>Descartados</th>
                    </tr>
                </thead>
                <tbody>
                    {#each visibles as pedido}
                        <tr>
                            <td class="font-mono text-xs text-slate-500">{pedido.id.slice(0, 8)}</td>
                            <td>{pedido.solicitante_nombre}</td>
                            <td><Insignia estado={pedido.estado} /></td>
                            <td>{pedido.total}</td>
                            <td>{pedido.entregados}</td>
                            <td>{pedido.descartados}</td>
                        </tr>
                    {/each}
                    {#if visibles.length === 0}
                        <tr>
                            <td colspan="6" class="py-6 text-center text-slate-400">
                                {cargando ? 'Cargando pedidos…' : 'Sin pedidos'}
                            </td>
                        </tr>
                    {/if}
                </tbody>
            </table>
        </div>
        <Paginacion {pagina} {paginas} total={pedidos.length} onCambiar={(valor) => (pagina = valor)} />
    </section>
</div>
