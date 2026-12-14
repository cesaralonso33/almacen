<script lang="ts">
    import { onMount } from 'svelte';
    import { api } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Icono from '../Icono.svelte';
    import Paginacion from '../Paginacion.svelte';
    import { POR_PAGINA, recortar, totalPaginas } from '../paginacion';

    let devoluciones = $state<any[]>([]);
    let pagina = $state(1);
    let buscar = $state('');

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
    const paginas = $derived(totalPaginas(devolucionesFiltradas.length, POR_PAGINA));
    const visibles = $derived(recortar(devolucionesFiltradas, pagina, POR_PAGINA));

    onMount(cargar);

    async function cargar() {
        try {
            const respuesta = await api<{ devoluciones: any[] }>('GET', '/api/v1/devoluciones');
            devoluciones = respuesta.devoluciones;
            pagina = 1;
        } catch (error) {
            app.avisar(String(error), 'error');
        }
    }

    async function confirmar(id: string) {
        try {
            await api('POST', `/api/v1/devoluciones/${id}/confirmar`, {});
            app.avisar('Recepción confirmada; la custodia queda cerrada');
            await cargar();
            await app.sincronizar(true);
        } catch (error) {
            app.avisar(String(error), 'error');
        }
    }
</script>

<div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
            <p class="text-sm font-medium text-slate-700">Pendientes de acuse en almacén</p>
            <p class="text-xs text-slate-500">{devoluciones.length} devoluciones por confirmar</p>
        </div>
        <BotonIcono nombre="actualizar" etiqueta="Actualizar" onclick={cargar} />
    </div>

    <div class="tarjeta overflow-hidden">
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
                    oninput={() => (pagina = 1)}
                />
            </div>
        </div>
        <div class="overflow-x-auto"><table class="tabla min-w-[640px]">
            <thead>
                <tr>
                    <th>Expediente</th>
                    <th>Custodio</th>
                    <th>Solicitada</th>
                    <th>Observaciones</th>
                    <th></th>
                </tr>
            </thead>
            <tbody>
                {#each visibles as devolucion}
                    <tr>
                        <td class="font-medium">{devolucion.numero}</td>
                        <td class="text-slate-600">{devolucion.custodio}</td>
                        <td class="text-slate-500">
                            {new Date(devolucion.solicitada_en).toLocaleString('es-MX')}
                        </td>
                        <td class="text-slate-500">{devolucion.observaciones ?? '—'}</td>
                        <td class="text-right">
                            <button
                                class="btn-primario px-2.5 py-1 text-xs"
                                onclick={() => confirmar(devolucion.id)}
                            >
                                Acusar recepción
                            </button>
                        </td>
                    </tr>
                {/each}
                {#if devolucionesFiltradas.length === 0}
                    <tr><td colspan="5" class="py-6 text-center text-slate-400">
                        {devoluciones.length === 0
                            ? 'No hay devoluciones pendientes'
                            : 'Sin resultados para la búsqueda'}
                    </td></tr>
                {/if}
            </tbody>
        </table></div>
        <Paginacion {pagina} {paginas} total={devolucionesFiltradas.length} onCambiar={(valor) => (pagina = valor)} />
    </div>
</div>
