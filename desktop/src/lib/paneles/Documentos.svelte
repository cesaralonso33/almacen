<script lang="ts">
    import { onMount } from 'svelte';
    import { invoke } from '@tauri-apps/api/core';
    import { api } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Icono from '../Icono.svelte';
    import Modal from '../Modal.svelte';
    import Paginacion from '../Paginacion.svelte';
    import DataTable from '../components/ui/data-table/data-table.svelte';
    import type { ColumnDef } from '@tanstack/svelte-table';
    import type { DataTableFeatures } from '../components/ui/data-table/features.js';
    import { totalPaginas } from '../paginacion';

    const TAMANO = 20;
    const LIMITE_ARCHIVO = 8 * 1024 * 1024;
    const ESTADOS_SYNC = [
        { clave: 'PENDIENTE', etiqueta: 'Pendiente' },
        { clave: 'SINCRONIZADO', etiqueta: 'Sincronizado' },
        { clave: 'ERROR', etiqueta: 'Error' }
    ];

    type ArchivoSeleccionado = {
        nombre: string;
        mime: string;
        base64: string;
        tamano: number;
    };

    let registros = $state<any[]>([]);
    let total = $state(0);
    let pagina = $state(1);
    let cargando = $state(false);
    let sincronizando = $state(false);
    let modal = $state(false);
    let editandoId = $state<string | null>(null);
    let guardando = $state(false);
    let errorFormulario = $state('');
    let filtros = $state({ buscar: '', sync_estado: '' });
    let form = $state({ titulo: '', descripcion: '' });
    let archivoSeleccionado = $state<ArchivoSeleccionado | null>(null);
    let archivoActual = $state<{ nombre: string; tamano: number | null } | null>(null);
    let arrastrando = $state(false);
    let archivoInput = $state<HTMLInputElement>();
    let modoOffline = $state(false);

    const paginas = $derived(totalPaginas(total, TAMANO));
    const columnas: ColumnDef<DataTableFeatures, any>[] = [
        { accessorKey: 'titulo', header: 'Documento' },
        { accessorKey: 'archivo_nombre', header: 'Archivo' },
        { accessorKey: 'sync_estado', header: 'Microsoft To Do' },
        { accessorKey: 'actualizado_en', header: 'Actualizado' },
        { id: 'acciones', header: '', enableSorting: false }
    ];
    const filtrosActivos = $derived([filtros.buscar, filtros.sync_estado].filter(Boolean).length);

    onMount(cargar);

    function esErrorDeConexion(fallo: unknown): boolean {
        const texto = String(fallo).toLowerCase();
        return (
            texto.includes('sin conexión') ||
            texto.includes('sin conexion') ||
            texto.includes('conexión') ||
            texto.includes('conexion') ||
            texto.includes('network') ||
            texto.includes('failed to fetch') ||
            texto.includes('error sending request')
        );
    }

    async function cargarLocales() {
        const todos = await invoke<any[]>('listar_documentos_locales', {
            filtro: filtros.buscar.trim() || null,
            sincronizacion: filtros.sync_estado || null,
        });
        const buscado = filtros.buscar.trim().toLowerCase();
        const filtrados = todos.filter((registro) => {
            if (filtros.sync_estado && registro.sync_estado !== filtros.sync_estado) {
                return false;
            }
            if (!buscado) return true;
            return `${registro.titulo ?? ''} ${registro.descripcion ?? ''}`
                .toLowerCase()
                .includes(buscado);
        });
        total = filtrados.length;
        const inicio = (pagina - 1) * TAMANO;
        registros = filtrados.slice(inicio, inicio + TAMANO);
        modoOffline = true;
    }

    async function cargar() {
        cargando = true;
        const parametros = new URLSearchParams();
        if (filtros.buscar.trim()) parametros.set('buscar', filtros.buscar.trim());
        if (filtros.sync_estado) parametros.set('sync_estado', filtros.sync_estado);
        parametros.set('pagina', String(pagina));
        parametros.set('tamano', String(TAMANO));
        try {
            const respuesta = await api<{ registros: any[]; total: number }>(
                'GET',
                `/api/v1/documentos?${parametros.toString()}`
            );
            let listado = respuesta.registros;
            let conteo = respuesta.total;
            if (pagina === 1) {
                try {
                    const pendientes = (
                        await invoke<any[]>('listar_documentos_locales', {
                            filtro: null,
                            sincronizacion: null,
                        })
                    ).filter(
                        (registro) =>
                            registro.local_pendiente &&
                            !listado.some((actual) => actual.id === registro.id)
                    );
                    if (pendientes.length > 0) {
                        listado = [...pendientes, ...listado];
                        conteo += pendientes.length;
                    }
                } catch {
                    // La caché local es opcional cuando el servidor responde.
                }
            }
            registros = listado;
            total = conteo;
            modoOffline = false;
        } catch (fallo) {
            if (esErrorDeConexion(fallo)) {
                try {
                    await cargarLocales();
                    app.avisar('Sin conexión: mostrando documentos guardados localmente.');
                } catch (errorLocal) {
                    app.avisar(String(errorLocal), 'error');
                }
            } else {
                app.avisar(String(fallo), 'error');
            }
        } finally {
            cargando = false;
        }
    }

    function buscar() {
        pagina = 1;
        cargar();
    }

    function limpiarFiltros() {
        filtros = { buscar: '', sync_estado: '' };
        pagina = 1;
        cargar();
    }

    function abrirNuevo() {
        editandoId = null;
        form = { titulo: '', descripcion: '' };
        archivoSeleccionado = null;
        archivoActual = null;
        errorFormulario = '';
        modal = true;
    }

    function abrirEdicion(registro: any) {
        editandoId = registro.id;
        form = { titulo: registro.titulo ?? '', descripcion: registro.descripcion ?? '' };
        archivoSeleccionado = null;
        archivoActual = registro.tiene_archivo
            ? { nombre: registro.archivo_nombre ?? 'Archivo', tamano: registro.archivo_tamano ?? null }
            : null;
        errorFormulario = '';
        modal = true;
    }

    function leerBase64(archivo: File): Promise<string> {
        return new Promise((resolver, rechazar) => {
            const lector = new FileReader();
            lector.onload = () => {
                const resultado = typeof lector.result === 'string' ? lector.result : '';
                resolver(resultado.split(',')[1] ?? '');
            };
            lector.onerror = () => rechazar(new Error('No se pudo leer el archivo seleccionado'));
            lector.readAsDataURL(archivo);
        });
    }

    async function prepararArchivo(archivo: File | null) {
        errorFormulario = '';
        if (!archivo) {
            archivoSeleccionado = null;
            return;
        }
        if (archivo.size === 0) {
            errorFormulario = 'El archivo seleccionado está vacío.';
            archivoSeleccionado = null;
            return;
        }
        if (archivo.size > LIMITE_ARCHIVO) {
            errorFormulario = 'El archivo supera el límite de 8 MiB.';
            archivoSeleccionado = null;
            return;
        }
        try {
            archivoSeleccionado = {
                nombre: archivo.name,
                mime: archivo.type || 'application/octet-stream',
                base64: await leerBase64(archivo),
                tamano: archivo.size
            };
        } catch (fallo) {
            archivoSeleccionado = null;
            errorFormulario = String(fallo);
        }
    }

    async function seleccionarArchivo(evento: Event) {
        const entrada = evento.currentTarget as HTMLInputElement;
        await prepararArchivo(entrada.files?.[0] ?? null);
    }

    async function soltarArchivo(evento: DragEvent) {
        evento.preventDefault();
        arrastrando = false;
        const archivo = evento.dataTransfer?.files?.[0] ?? null;
        if (archivo) await prepararArchivo(archivo);
    }

    function quitarArchivo() {
        archivoSeleccionado = null;
        if (archivoInput) archivoInput.value = '';
    }

    async function guardar() {
        errorFormulario = '';
        const titulo = form.titulo.trim();
        const descripcion = form.descripcion.trim();
        if (!titulo) {
            errorFormulario = 'Capture un título para el documento.';
            return;
        }
        if (titulo.length > 200) {
            errorFormulario = 'El título no puede exceder 200 caracteres.';
            return;
        }
        if (descripcion.length > 4000) {
            errorFormulario = 'La descripción no puede exceder 4000 caracteres.';
            return;
        }
        guardando = true;
        try {
            const cuerpo: Record<string, unknown> = { titulo, descripcion };
            if (archivoSeleccionado) {
                cuerpo.archivo = {
                    nombre: archivoSeleccionado.nombre,
                    mime: archivoSeleccionado.mime,
                    contenido_base64: archivoSeleccionado.base64
                };
            }
            const guardado = await api<any>(
                editandoId ? 'PUT' : 'POST',
                editandoId ? `/api/v1/documentos/${editandoId}` : '/api/v1/documentos',
                cuerpo
            );
            modal = false;
            if (guardado?.sync_estado === 'ERROR') {
                app.avisar(
                    `Documento guardado, pero falló la sincronización con Microsoft To Do: ${guardado.sync_error ?? 'error desconocido'}`,
                    'error'
                );
            } else if (guardado?.sync_estado === 'SINCRONIZADO') {
                app.avisar('Documento guardado y sincronizado con Microsoft To Do');
            } else {
                app.avisar('Documento guardado');
            }
            await cargar();
        } catch (fallo) {
            if (!esErrorDeConexion(fallo)) {
                errorFormulario = String(fallo);
                return;
            }
            const input = {
                titulo,
                descripcion,
                archivo_nombre: archivoSeleccionado?.nombre ?? null,
                archivo_mime: archivoSeleccionado?.mime ?? null,
                archivo_base64: archivoSeleccionado?.base64 ?? null
            };
            try {
                if (editandoId) {
                    await invoke('actualizar_documento_local', { id: editandoId, input });
                } else {
                    await invoke('crear_documento_local', { input });
                }
                modal = false;
                app.avisar('Documento guardado localmente y pendiente de sincronizar');
                app.refrescarSync();
                await cargar();
            } catch (errorLocal) {
                errorFormulario = String(errorLocal);
            }
        } finally {
            guardando = false;
        }
    }

    async function eliminar(registro: any) {
        if (!confirm(`¿Eliminar el documento “${registro.titulo}”?`)) return;
        try {
            await api('DELETE', `/api/v1/documentos/${registro.id}`);
            app.avisar('Documento eliminado');
            if (registros.length === 1 && pagina > 1) pagina -= 1;
            await cargar();
        } catch (fallo) {
            if (esErrorDeConexion(fallo)) {
                try {
                    await invoke('eliminar_documento_local', { id: registro.id });
                    app.avisar(
                        'Documento eliminado localmente; se eliminará del servidor al sincronizar'
                    );
                    app.refrescarSync();
                    if (registros.length === 1 && pagina > 1) pagina -= 1;
                    await cargar();
                } catch (errorLocal) {
                    app.avisar(String(errorLocal), 'error');
                }
                return;
            }
            app.avisar(String(fallo), 'error');
        }
    }

    async function descargar(registro: any) {
        try {
            const ruta = await invoke<string>('guardar_archivo_documento', { id: registro.id });
            app.avisar(`Archivo guardado en ${ruta}`);
        } catch (fallo) {
            app.avisar(String(fallo), 'error');
        }
    }

    async function sincronizar() {
        sincronizando = true;
        try {
            const resultado = await api<any>('POST', '/api/v1/documentos/sincronizar', {});
            if (!resultado.configurada) {
                app.avisar(
                    'Microsoft To Do no está configurado o no tiene una cuenta conectada.',
                    'error'
                );
            } else if (resultado.errores > 0) {
                app.avisar(
                    `Sincronizados: ${resultado.sincronizados}; con error: ${resultado.errores}`,
                    'error'
                );
            } else {
                app.avisar(`Sincronizados ${resultado.sincronizados} documentos`);
            }
            await cargar();
        } catch (fallo) {
            app.avisar(String(fallo), 'error');
        } finally {
            sincronizando = false;
        }
    }

    function etiquetaSync(estado: string): string {
        return ESTADOS_SYNC.find((item) => item.clave === estado)?.etiqueta ?? estado ?? 'Pendiente';
    }

    function claseSync(estado: string): string {
        if (estado === 'SINCRONIZADO') return 'bg-emerald-100 text-emerald-700';
        if (estado === 'ERROR') return 'bg-rose-100 text-rose-700';
        return 'bg-amber-100 text-amber-800';
    }

    function formatearTamano(valor: number | null | undefined): string {
        if (!valor) return '—';
        if (valor < 1024) return `${valor} B`;
        if (valor < 1024 * 1024) return `${(valor / 1024).toFixed(1)} KB`;
        return `${(valor / (1024 * 1024)).toFixed(2)} MB`;
    }

    function formatearFecha(valor: string | null | undefined): string {
        if (!valor) return '—';
        const fecha = new Date(valor);
        if (Number.isNaN(fecha.getTime())) return valor;
        return fecha.toLocaleString('es-MX', { dateStyle: 'short', timeStyle: 'short' });
    }
</script>

<div class="space-y-4">
    <div class="flex flex-wrap items-start justify-between gap-3">
        <div>
            <h2 class="text-lg font-semibold text-slate-800">Documentos</h2>
            <p class="text-sm text-slate-500">
                Cree documentos con título, descripción y un archivo opcional. Se sincronizan con
                Microsoft To Do como tareas.
            </p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
            {#if app.permiso('documentos:editar')}
                <button
                    class="btn-secundario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={sincronizar}
                    disabled={sincronizando}
                    title="Reintentar la sincronización de los documentos pendientes o con error"
                >
                    <Icono
                        nombre="sincronizar"
                        clase="h-3.5 w-3.5 {sincronizando ? 'animate-spin' : ''}"
                    />
                    {sincronizando ? 'Sincronizando…' : 'Sincronizar pendientes'}
                </button>
            {/if}
            {#if app.permiso('documentos:crear')}
                <button class="btn-primario px-3 py-1.5 text-xs" type="button" onclick={abrirNuevo}>
                    <Icono nombre="mas" clase="h-3.5 w-3.5" />
                    Nuevo documento
                </button>
            {/if}
        </div>
    </div>

    <section class="tarjeta overflow-hidden">
        <div class="barra-herramientas">
            <form
                class="flex min-w-0 flex-1 flex-wrap items-center gap-2"
                onsubmit={(evento) => {
                    evento.preventDefault();
                    buscar();
                }}
            >
                <div class="relative min-w-0 flex-1 sm:min-w-64">
                    <Icono
                        nombre="buscar"
                        clase="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400"
                    />
                    <input
                        class="campo border-transparent bg-slate-50 pl-9 focus:bg-white"
                        placeholder="Buscar por título o descripción"
                        aria-label="Buscar documentos"
                        bind:value={filtros.buscar}
                    />
                </div>
                <select
                    class="campo w-auto bg-white py-1.5 text-xs"
                    aria-label="Estado de sincronización"
                    bind:value={filtros.sync_estado}
                >
                    <option value="">Todos los estados</option>
                    {#each ESTADOS_SYNC as estado}
                        <option value={estado.clave}>{estado.etiqueta}</option>
                    {/each}
                </select>
                <BotonIcono
                    nombre="buscar"
                    etiqueta="Buscar"
                    disabled={cargando}
                    onclick={buscar}
                />
                {#if filtrosActivos > 0}
                    <button
                        class="rounded-md px-2 py-1 text-xs font-medium text-institucional-600 hover:bg-institucional-50"
                        type="button"
                        onclick={limpiarFiltros}
                    >
                        Limpiar
                    </button>
                {/if}
            </form>
            <BotonIcono nombre="actualizar" etiqueta="Actualizar" onclick={cargar} />
        </div>

        {#if modoOffline}
            <p class="border-b border-amber-200 bg-amber-50 px-3 py-2 text-xs text-amber-800" role="status">
                Sin conexión: mostrando la copia local de documentos. Los cambios se sincronizarán al recuperar la conexión.
            </p>
        {/if}
        <div class="max-h-[62vh] overflow-auto">
            <div class="hidden p-4 md:block">
                <DataTable
                    data={registros}
                    columns={columnas}
                    vacio={cargando
                        ? 'Cargando documentos…'
                        : 'No hay documentos con esos filtros.'}
                    paginar={false}
                    ordenar={false}
                    mostrarColumnas
                    claseTabla="min-w-[900px]"
                >
                    {#snippet celda(cell)}
                        {#if cell.column.id === 'titulo'}
                            <div class="max-w-md">
                                <p class="font-medium text-slate-800">
                                    {cell.row.original.titulo}
                                </p>
                                {#if cell.row.original.descripcion}
                                    <p class="mt-0.5 line-clamp-2 text-xs text-slate-500">
                                        {cell.row.original.descripcion}
                                    </p>
                                {/if}
                            </div>
                        {:else if cell.column.id === 'archivo_nombre'}
                            {#if cell.row.original.tiene_archivo}
                                <div class="flex items-center gap-2">
                                    <span class="max-w-44 truncate text-xs text-slate-600">
                                        {cell.row.original.archivo_nombre}
                                    </span>
                                    <span class="text-[11px] text-slate-400">
                                        {formatearTamano(cell.row.original.archivo_tamano)}
                                    </span>
                                </div>
                            {:else}
                                <span class="text-xs text-slate-400">Sin archivo</span>
                            {/if}
                        {:else if cell.column.id === 'sync_estado'}
                            {#if cell.row.original.local_pendiente}
                                <span
                                    class="insignia bg-amber-100 text-amber-800"
                                    title="Guardado en este equipo; se enviará al servidor cuando haya conexión"
                                >
                                    Pendiente de sincronizar
                                </span>
                            {:else}
                                <span
                                    class="insignia {claseSync(cell.row.original.sync_estado)}"
                                >
                                    {etiquetaSync(cell.row.original.sync_estado)}
                                </span>
                            {/if}
                            {#if cell.row.original.sync_error}
                                <p
                                    class="mt-1 max-w-56 truncate text-[11px] text-rose-600"
                                    title={cell.row.original.sync_error}
                                >
                                    {cell.row.original.sync_error}
                                </p>
                            {/if}
                        {:else if cell.column.id === 'actualizado_en'}
                            <span class="whitespace-nowrap text-xs text-slate-500">
                                {formatearFecha(cell.row.original.actualizado_en)}
                            </span>
                        {:else if cell.column.id === 'acciones'}
                            <div class="flex justify-end gap-1">
                                {#if cell.row.original.tiene_archivo}
                                    <BotonIcono
                                        nombre="descargar"
                                        etiqueta={`Descargar archivo de ${cell.row.original.titulo}`}
                                        chico
                                        onclick={() => descargar(cell.row.original)}
                                    />
                                {/if}
                                {#if app.permiso('documentos:editar')}
                                    <BotonIcono
                                        nombre="editar"
                                        etiqueta={`Editar ${cell.row.original.titulo}`}
                                        chico
                                        onclick={() => abrirEdicion(cell.row.original)}
                                    />
                                {/if}
                                {#if app.permiso('documentos:eliminar')}
                                    <BotonIcono
                                        nombre="eliminar"
                                        etiqueta={`Eliminar ${cell.row.original.titulo}`}
                                        chico
                                        peligro
                                        onclick={() => eliminar(cell.row.original)}
                                    />
                                {/if}
                            </div>
                        {/if}
                    {/snippet}
                </DataTable>
            </div>

            <ul class="divide-y divide-slate-100 md:hidden">
                {#each registros as registro (registro.id)}
                    <li class="space-y-2 p-3">
                        <div class="flex items-start justify-between gap-2">
                            <div class="min-w-0">
                                <p class="truncate font-medium text-slate-800">{registro.titulo}</p>
                                {#if registro.descripcion}
                                    <p class="mt-0.5 line-clamp-2 text-xs text-slate-500">
                                        {registro.descripcion}
                                    </p>
                                {/if}
                            </div>
                            {#if registro.local_pendiente}
                                <span class="insignia shrink-0 bg-amber-100 text-amber-800">Pendiente de sincronizar</span>
                            {:else}
                                <span class="insignia shrink-0 {claseSync(registro.sync_estado)}">
                                    {etiquetaSync(registro.sync_estado)}
                                </span>
                            {/if}
                        </div>
                        {#if registro.sync_error}
                            <p class="rounded-md bg-rose-50 px-2 py-1 text-[11px] text-rose-700">
                                {registro.sync_error}
                            </p>
                        {/if}
                        <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-slate-500">
                            <span>
                                {registro.tiene_archivo
                                    ? `${registro.archivo_nombre} · ${formatearTamano(registro.archivo_tamano)}`
                                    : 'Sin archivo'}
                            </span>
                            <span>{formatearFecha(registro.actualizado_en)}</span>
                        </div>
                        <div class="flex justify-end gap-1">
                            {#if registro.tiene_archivo}
                                <BotonIcono
                                    nombre="descargar"
                                    etiqueta={`Descargar archivo de ${registro.titulo}`}
                                    chico
                                    onclick={() => descargar(registro)}
                                />
                            {/if}
                            {#if app.permiso('documentos:editar')}
                                <BotonIcono
                                    nombre="editar"
                                    etiqueta={`Editar ${registro.titulo}`}
                                    chico
                                    onclick={() => abrirEdicion(registro)}
                                />
                            {/if}
                            {#if app.permiso('documentos:eliminar')}
                                <BotonIcono
                                    nombre="eliminar"
                                    etiqueta={`Eliminar ${registro.titulo}`}
                                    chico
                                    peligro
                                    onclick={() => eliminar(registro)}
                                />
                            {/if}
                        </div>
                    </li>
                {:else}
                    <li class="py-10 text-center text-sm text-slate-500">
                        {cargando ? 'Cargando documentos…' : 'No hay documentos con esos filtros.'}
                    </li>
                {/each}
            </ul>
        </div>
        <Paginacion
            {pagina}
            {paginas}
            total={total}
            onCambiar={(valor) => {
                pagina = valor;
                cargar();
            }}
        />
    </section>
</div>

{#if modal}
    <Modal
        titulo={editandoId ? 'Editar documento' : 'Nuevo documento'}
        ancho={65}
        oncerrar={() => (modal = false)}
    >
        <form
            class="space-y-4"
            onsubmit={(evento) => {
                evento.preventDefault();
                guardar();
            }}
        >
            <label class="block text-sm">
                <span class="mb-1 block font-medium text-slate-600">Título</span>
                <input
                    class="campo"
                    maxlength="200"
                    required
                    bind:value={form.titulo}
                    placeholder="Título del documento"
                />
            </label>

            <label class="block text-sm">
                <span class="mb-1 block font-medium text-slate-600">Descripción</span>
                <textarea
                    class="campo h-28 resize-y"
                    maxlength="4000"
                    bind:value={form.descripcion}
                    placeholder="Descripción del documento"
                ></textarea>
            </label>

            <div class="rounded-xl border border-slate-200 bg-slate-50/60 p-4">
                <p class="text-sm font-medium text-slate-700">Archivo adjunto (opcional)</p>
                <p class="mt-1 text-xs text-slate-500">
                    Arrastre el archivo aquí o selecciónelo. PDF, imagen, Word, Excel, PowerPoint,
                    texto o ZIP; máximo 8 MiB.
                </p>

                {#if archivoSeleccionado}
                    <div class="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-200 bg-emerald-50 px-3 py-2">
                        <div class="min-w-0">
                            <p class="truncate text-sm font-medium text-emerald-800">
                                {archivoSeleccionado.nombre}
                            </p>
                            <p class="text-xs text-emerald-700">
                                {formatearTamano(archivoSeleccionado.tamano)}
                            </p>
                        </div>
                        <button class="btn-secundario px-2 py-1 text-xs" type="button" onclick={quitarArchivo}>
                            Quitar
                        </button>
                    </div>
                {:else if archivoActual}
                    <div class="mt-3 rounded-lg border border-slate-200 bg-white px-3 py-2">
                        <p class="text-xs text-slate-500">Archivo actual</p>
                        <p class="truncate text-sm font-medium text-slate-700">
                            {archivoActual.nombre}
                            {#if archivoActual.tamano}
                                · {formatearTamano(archivoActual.tamano)}
                            {/if}
                        </p>
                        <p class="mt-1 text-xs text-slate-500">
                            Seleccione otro archivo para reemplazarlo.
                        </p>
                    </div>
                {/if}

                <div
                    class="mt-3 rounded-lg border border-dashed px-3 py-4 text-center transition {arrastrando
                        ? 'border-institucional-500 bg-institucional-50'
                        : 'border-slate-300 bg-white'}"
                    role="group"
                    ondragover={(evento) => {
                        evento.preventDefault();
                        arrastrando = true;
                    }}
                    ondragleave={() => (arrastrando = false)}
                    ondrop={soltarArchivo}
                >
                    <label
                        class="btn-secundario cursor-pointer text-xs focus-within:ring-2 focus-within:ring-institucional-500 focus-within:ring-offset-2"
                    >
                        <Icono nombre="documento" clase="h-3.5 w-3.5" />
                        <span>{archivoSeleccionado ? 'Cambiar archivo' : 'Seleccionar archivo'}</span>
                        <input
                            class="sr-only"
                            type="file"
                            bind:this={archivoInput}
                            accept=".pdf,image/*,.txt,.csv,.doc,.docx,.xls,.xlsx,.ppt,.pptx,.zip,application/pdf"
                            onchange={seleccionarArchivo}
                        />
                    </label>
                </div>
            </div>

            {#if errorFormulario}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                    {errorFormulario}
                </p>
            {/if}

            <p class="text-xs text-slate-500">
                Si Microsoft To Do está conectado, al guardar se crea o actualiza la tarea y se
                adjunta el archivo seleccionado.
            </p>

            <div class="flex flex-col-reverse gap-2 border-t border-slate-100 pt-4 sm:flex-row sm:justify-end">
                <button
                    class="btn-secundario"
                    type="button"
                    onclick={() => (modal = false)}
                    disabled={guardando}
                >
                    Cancelar
                </button>
                <button class="btn-primario" type="submit" disabled={guardando}>
                    {guardando ? 'Guardando…' : 'Guardar'}
                </button>
            </div>
        </form>
    </Modal>
{/if}
