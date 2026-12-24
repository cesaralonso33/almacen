<script lang="ts">
    import { onMount } from 'svelte';
    import { invoke } from '@tauri-apps/api/core';
    import { api } from '../api';
    import { app } from '../estado.svelte';
    import BotonIcono from '../BotonIcono.svelte';
    import Icono from '../Icono.svelte';
    import Modal from '../Modal.svelte';
    import Paginacion from '../Paginacion.svelte';
    import { POR_PAGINA, recortar, totalPaginas } from '../paginacion';

    let usuarios = $state<any[]>([]);
    let roles = $state<any[]>([]);
    let creando = $state(false);
    let nombre = $state('');
    let correo = $state('');
    let password = $state('');
    let seleccionRoles = $state<string[]>([]);
    let pagina = $state(1);
    let cargando = $state(true);
    let creandoEnviando = $state(false);
    let cambiandoEstadoId = $state<string | null>(null);

    const paginas = $derived(totalPaginas(usuarios.length, POR_PAGINA));
    const visibles = $derived(recortar(usuarios, pagina, POR_PAGINA));

    let editando = $state<any>(null);
    let nombreEdicion = $state('');
    let correoEdicion = $state('');
    let passwordEdicion = $state('');
    let guardandoEdicion = $state(false);
    let errorEdicion = $state('');
    let generandoRespaldo = $state(false);
    let respaldoRuta = $state('');

    const MAX_RESTAURACION_BYTES = 512 * 1024 * 1024;
    let restaurando = $state(false);
    let archivoRestauracion = $state<File | null>(null);
    let nombreArchivoRestauracion = $state('');
    let tamanoArchivoRestauracion = $state(0);
    let fechaSeleccionArchivo = $state('');
    let errorRestauracion = $state('');
    let exitoRestauracion = $state('');
    let confirmandoRestauracion = $state(false);
    let textoConfirmacion = $state('');
    let entradaArchivo = $state<HTMLInputElement | undefined>(undefined);

    function formatearTamano(bytes: number): string {
        if (bytes < 1024) return `${bytes} B`;
        if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
        return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    }

    function limpiarSeleccionRestauracion() {
        archivoRestauracion = null;
        nombreArchivoRestauracion = '';
        tamanoArchivoRestauracion = 0;
        fechaSeleccionArchivo = '';
        if (entradaArchivo) entradaArchivo.value = '';
    }

    async function seleccionarArchivoRestauracion(evento: Event) {
        const entrada = evento.currentTarget as HTMLInputElement;
        const archivo = entrada.files?.[0];
        if (!archivo) return;

        errorRestauracion = '';
        exitoRestauracion = '';

        if (archivo.size <= 0) {
            limpiarSeleccionRestauracion();
            errorRestauracion = 'El archivo seleccionado está vacío.';
            app.avisar(errorRestauracion, 'error');
            return;
        }
        if (archivo.size > MAX_RESTAURACION_BYTES) {
            limpiarSeleccionRestauracion();
            errorRestauracion = `El archivo supera el máximo de 512 MiB (${formatearTamano(archivo.size)}).`;
            app.avisar(errorRestauracion, 'error');
            return;
        }

        try {
            const cabecera = await archivo.slice(0, 5).text();
            if (cabecera !== 'PGDMP') {
                limpiarSeleccionRestauracion();
                errorRestauracion =
                    'El archivo no parece un respaldo .dump de PostgreSQL (falta la cabecera PGDMP).';
                app.avisar(errorRestauracion, 'error');
                return;
            }
        } catch {
            limpiarSeleccionRestauracion();
            errorRestauracion = 'No se pudo leer el archivo seleccionado.';
            app.avisar(errorRestauracion, 'error');
            return;
        }

        archivoRestauracion = archivo;
        nombreArchivoRestauracion = archivo.name;
        tamanoArchivoRestauracion = archivo.size;
        fechaSeleccionArchivo = new Date().toLocaleString('es-MX', {
            dateStyle: 'short',
            timeStyle: 'short'
        });
    }

    function quitarArchivoRestauracion() {
        if (restaurando) return;
        limpiarSeleccionRestauracion();
        errorRestauracion = '';
    }

    function abrirConfirmacionRestauracion() {
        if (!archivoRestauracion || restaurando) return;
        textoConfirmacion = '';
        errorRestauracion = '';
        confirmandoRestauracion = true;
    }

    function cerrarConfirmacionRestauracion() {
        if (restaurando) return;
        confirmandoRestauracion = false;
        textoConfirmacion = '';
    }

    function leerArchivoComoBase64(archivo: File): Promise<string> {
        return new Promise((resolve, reject) => {
            const lector = new FileReader();
            lector.onerror = () => reject(new Error('No se pudo leer el archivo seleccionado'));
            lector.onabort = () => reject(new Error('La lectura del archivo fue cancelada'));
            lector.onload = () => {
                const resultado = lector.result;
                if (typeof resultado !== 'string' || !resultado) {
                    reject(new Error('No se pudo leer el archivo seleccionado'));
                    return;
                }
                const coma = resultado.indexOf(',');
                const datos = coma >= 0 ? resultado.slice(coma + 1) : resultado;
                if (!datos) {
                    reject(new Error('No se pudo leer el archivo seleccionado'));
                    return;
                }
                resolve(datos);
            };
            lector.readAsDataURL(archivo);
        });
    }

    async function restaurarBaseDatos() {
        if (restaurando || !archivoRestauracion) return;
        if (textoConfirmacion.trim() !== 'RESTAURAR') return;

        const archivo = archivoRestauracion;
        restaurando = true;
        errorRestauracion = '';
        exitoRestauracion = '';

        try {
            const archivoBase64 = await leerArchivoComoBase64(archivo);
            const respuesta = await invoke<{ ok?: boolean; mensaje?: string }>(
                'restaurar_base_datos',
                { archivoBase64, nombre: archivo.name }
            );
            const mensaje =
                typeof respuesta?.mensaje === 'string' && respuesta.mensaje.trim()
                    ? respuesta.mensaje.trim()
                    : 'Base de datos restaurada correctamente.';
            confirmandoRestauracion = false;
            textoConfirmacion = '';
            limpiarSeleccionRestauracion();
            exitoRestauracion = /sesi[oó]n/i.test(mensaje)
                ? mensaje
                : `${mensaje} Vuelve a iniciar sesión si la sesión actual deja de ser válida.`;
            app.avisar(mensaje, 'ok');
        } catch (error) {
            const texto = String(error);
            errorRestauracion = texto || 'No se pudo restaurar la base de datos.';
            app.avisar(errorRestauracion, 'error');
        } finally {
            restaurando = false;
        }
    }

    async function generarRespaldo() {
        generandoRespaldo = true;
        respaldoRuta = '';
        try {
            const ruta = await invoke<string>('guardar_respaldo_base');
            respaldoRuta = ruta;
            app.avisar('Respaldo de la base de datos generado');
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            generandoRespaldo = false;
        }
    }

    function abrirEdicion(usuario: any) {
        editando = usuario;
        nombreEdicion = usuario.nombre ?? '';
        correoEdicion = usuario.correo ?? '';
        passwordEdicion = '';
        errorEdicion = '';
    }

    function cerrarEdicion() {
        if (guardandoEdicion) return;
        editando = null;
    }

    async function guardarEdicion() {
        if (!editando || guardandoEdicion) return;
        guardandoEdicion = true;
        errorEdicion = '';
        try {
            const cuerpo: Record<string, unknown> = { nombre: nombreEdicion };
            if (correoEdicion.trim()) cuerpo.correo = correoEdicion.trim();
            if (passwordEdicion) cuerpo.password = passwordEdicion;

            await api('POST', `/api/v1/admin/usuarios/${editando.id}`, cuerpo);
            app.avisar('Usuario actualizado');
            editando = null;
            await cargar();
        } catch (error) {
            errorEdicion = String(error);
        } finally {
            guardandoEdicion = false;
        }
    }

    onMount(cargar);

    async function cargar() {
        cargando = true;
        try {
            const lista = await api<{ usuarios: any[] }>('GET', '/api/v1/admin/usuarios');
            usuarios = lista.usuarios;
            const catalogo = await api<{ roles: any[] }>('GET', '/api/v1/admin/roles');
            roles = catalogo.roles;
            pagina = 1;
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cargando = false;
        }
    }

    function alternarRol(clave: string) {
        seleccionRoles = seleccionRoles.includes(clave)
            ? seleccionRoles.filter((valor) => valor !== clave)
            : [...seleccionRoles, clave];
    }

    function alternarCreando() {
        if (creandoEnviando) return;
        creando = !creando;
    }

    async function crear() {
        if (creandoEnviando) return;
        creandoEnviando = true;
        try {
            await api('POST', '/api/v1/admin/usuarios', {
                nombre,
                correo,
                password,
                roles: seleccionRoles
            });
            app.avisar('Usuario creado; deberá cambiar la contraseña al entrar');
            creando = false;
            nombre = correo = password = '';
            seleccionRoles = [];
            await cargar();
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            creandoEnviando = false;
        }
    }

    async function cambiarEstado(usuario: any) {
        if (cambiandoEstadoId) return;
        cambiandoEstadoId = usuario.id;
        const accion = usuario.activo ? 'desactivar' : 'activar';
        try {
            await api('POST', `/api/v1/admin/usuarios/${usuario.id}/${accion}`, {});
            app.avisar(`Usuario ${accion === 'activar' ? 'activado' : 'desactivado'}`);
            await cargar();
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cambiandoEstadoId = null;
        }
    }
</script>

<div class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
        <p class="text-sm text-slate-500">
            {cargando ? 'Cargando usuarios…' : `${usuarios.length} usuarios`}
        </p>
        <div class="flex items-center gap-1">
            <BotonIcono
                nombre="actualizar"
                etiqueta="Actualizar"
                onclick={cargar}
                disabled={cargando}
            />
            <button
                class="btn-primario px-3 py-1.5 text-xs"
                onclick={alternarCreando}
                disabled={creandoEnviando}
            >
                <Icono nombre={creando ? 'cerrar' : 'mas'} clase="h-3.5 w-3.5" />
                {creando ? 'Cancelar' : 'Nuevo usuario'}
            </button>
        </div>
    </div>

    {#if creando}
        <section class="tarjeta space-y-3 p-4">
            <div class="grid gap-3 sm:grid-cols-3">
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Nombre</span>
                    <input class="campo" bind:value={nombre} />
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Correo</span>
                    <input class="campo" type="email" bind:value={correo} />
                </label>
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Contraseña inicial</span>
                    <input class="campo" type="password" bind:value={password} />
                </label>
            </div>
            <div class="flex flex-wrap gap-3">
                {#each roles as rol}
                    <label class="flex items-center gap-2 rounded-lg border border-slate-200 px-3 py-2 text-sm">
                        <input
                            type="checkbox"
                            checked={seleccionRoles.includes(rol.clave)}
                            onchange={() => alternarRol(rol.clave)}
                        />
                        {rol.clave}
                    </label>
                {/each}
            </div>
            <button class="btn-primario" onclick={crear} disabled={creandoEnviando}>
                {creandoEnviando ? 'Creando…' : 'Crear usuario'}
            </button>
        </section>
    {/if}

    <section class="tarjeta overflow-hidden" aria-busy={cargando}>
        <div class="overflow-x-auto"><table class="tabla min-w-[640px]">
            <thead>
                <tr>
                    <th>Nombre</th>
                    <th>Correo</th>
                    <th>Roles</th>
                    <th>Estado</th>
                    <th></th>
                </tr>
            </thead>
            <tbody>
                {#each visibles as usuario}
                    <tr>
                        <td class="font-medium">{usuario.nombre}</td>
                        <td class="text-slate-600">{usuario.correo}</td>
                        <td class="text-slate-500">{usuario.roles.join(', ')}</td>
                        <td>
                            <span class="insignia {usuario.activo ? 'bg-emerald-100 text-emerald-700' : 'bg-rose-100 text-rose-700'}">
                                {usuario.activo ? 'Activo' : 'Inactivo'}
                            </span>
                        </td>
                        <td class="text-right">
                            <div class="flex justify-end gap-1">
                                <BotonIcono
                                    nombre="editar"
                                    etiqueta={`Editar ${usuario.nombre}`}
                                    chico
                                    disabled={cambiandoEstadoId !== null}
                                    onclick={() => abrirEdicion(usuario)}
                                />
                                <BotonIcono
                                    nombre={usuario.activo ? 'rechazar' : 'aceptar'}
                                    etiqueta={`${usuario.activo ? 'Desactivar' : 'Activar'} ${usuario.nombre}`}
                                    chico
                                    peligro={usuario.activo}
                                    disabled={cambiandoEstadoId !== null}
                                    onclick={() => cambiarEstado(usuario)}
                                />
                            </div>
                        </td>
                    </tr>
                {:else}
                    <tr>
                        <td colspan="5" class="py-8 text-center text-sm text-slate-500">
                            {cargando ? 'Cargando usuarios…' : 'Sin usuarios'}
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table></div>
        <Paginacion
            {pagina}
            {paginas}
            total={usuarios.length}
            onCambiar={(valor) => {
                if (cargando) return;
                pagina = valor;
            }}
        />
    </section>

    <section class="tarjeta p-4">
        <h2 class="mb-3 text-sm font-semibold text-slate-700">Roles y permisos</h2>
        <div class="grid gap-3 md:grid-cols-2">
            {#each roles as rol}
                <div class="rounded-lg border border-slate-200 p-3">
                    <p class="text-sm font-semibold text-slate-700">{rol.clave}</p>
                    <p class="text-xs text-slate-500">{rol.nombre}</p>
                    <p class="mt-2 text-xs text-slate-500">
                        {rol.permisos.length}
                        {rol.permisos.length === 1 ? 'permiso' : 'permisos'}
                    </p>
                </div>
            {/each}
        </div>
    </section>

    {#if app.permiso('admin:backup')}
        <section class="tarjeta space-y-3 p-4">
            <div>
                <h2 class="text-sm font-semibold text-slate-700">Respaldo de la base de datos</h2>
                <p class="mt-1 text-sm text-slate-500">
                    Genera una copia completa en formato <code>.dump</code>, restaurable con
                    <code>pg_restore</code>. El archivo se guarda en la carpeta de descargas del
                    equipo.
                </p>
            </div>
            <div class="flex flex-wrap items-center gap-3">
                <button
                    class="btn-primario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={generarRespaldo}
                    disabled={generandoRespaldo}
                >
                    <Icono nombre="respaldo" clase="h-3.5 w-3.5" />
                    {generandoRespaldo ? 'Generando respaldo…' : 'Generar y descargar respaldo'}
                </button>
                {#if respaldoRuta}
                    <span class="text-xs text-slate-500">Guardado en {respaldoRuta}</span>
                {/if}
            </div>
        </section>

        <section class="tarjeta space-y-3 p-4">
            <div>
                <h2 class="text-sm font-semibold text-slate-700">Restaurar base de datos</h2>
                <p class="mt-1 text-sm text-slate-500">
                    Reemplaza <strong class="text-slate-700">toda la base operativa actual</strong>
                    (expedientes, pedidos, usuarios, sesiones y bitácora) por el contenido del archivo
                    <code>.dump</code>. No incluye la base FUD externa ni los archivos de RustFS. Los
                    usuarios deben volver a iniciar sesión si su sesión se invalida. Úsela en una
                    ventana de mantenimiento y genere un respaldo previo.
                </p>
            </div>
            <div class="flex flex-wrap items-center gap-3">
                <input
                    bind:this={entradaArchivo}
                    id="archivo-restauracion"
                    class="peer sr-only"
                    type="file"
                    accept=".dump,application/octet-stream"
                    onchange={seleccionarArchivoRestauracion}
                    disabled={restaurando}
                />
                <label
                    for="archivo-restauracion"
                    class="btn-secundario cursor-pointer peer-focus-visible:ring-2 peer-focus-visible:ring-institucional-500 peer-focus-visible:ring-offset-2 px-3 py-1.5 text-xs"
                    class:pointer-events-none={restaurando}
                    class:opacity-50={restaurando}
                    aria-disabled={restaurando}
                >
                    Seleccionar archivo .dump
                </label>
                {#if archivoRestauracion}
                    <button
                        class="btn-secundario px-2.5 py-1.5 text-xs"
                        type="button"
                        onclick={quitarArchivoRestauracion}
                        disabled={restaurando}
                    >
                        Quitar
                    </button>
                {/if}
                <button
                    class="btn-peligro px-3 py-1.5 text-xs"
                    type="button"
                    onclick={abrirConfirmacionRestauracion}
                    disabled={!archivoRestauracion || restaurando}
                >
                    <Icono nombre="respaldo" clase="h-3.5 w-3.5" />
                    Restaurar base de datos
                </button>
            </div>
            {#if archivoRestauracion}
                <p class="text-xs text-slate-500" aria-live="polite">
                    Archivo seleccionado:
                    <span class="font-medium text-slate-700">{nombreArchivoRestauracion}</span>
                    ({formatearTamano(tamanoArchivoRestauracion)}) — {fechaSeleccionArchivo}
                </p>
            {/if}
            {#if errorRestauracion && !confirmandoRestauracion}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                    {errorRestauracion}
                </p>
            {/if}
            {#if exitoRestauracion}
                <p class="rounded-lg bg-emerald-50 px-3 py-2 text-sm text-emerald-800" role="status">
                    {exitoRestauracion}
                </p>
            {/if}
        </section>
    {/if}
</div>

{#if editando}
    <Modal titulo="Editar usuario" oncerrar={cerrarEdicion}>
        <form
            class="space-y-4"
            onsubmit={(evento) => {
                evento.preventDefault();
                guardarEdicion();
            }}
        >
            <label class="block text-sm">
                <span class="mb-1 block font-medium text-slate-600">Nombre</span>
                <input class="campo" bind:value={nombreEdicion} required />
            </label>

            <label class="block text-sm">
                <span class="mb-1 block font-medium text-slate-600">Correo</span>
                <input class="campo" type="email" bind:value={correoEdicion} required />
            </label>

            <label class="block text-sm">
                <span class="mb-1 block font-medium text-slate-600">Nueva contraseña</span>
                <input class="campo" type="password" bind:value={passwordEdicion} autocomplete="new-password" />
                <span class="mt-1 block text-xs text-slate-500">
                    Déjala vacía para conservar la actual. Mínimo 12 caracteres; al cambiarla se
                    cierran todas las sesiones del usuario.
                </span>
            </label>

            {#if errorEdicion}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                    {errorEdicion}
                </p>
            {/if}

            <button class="btn-primario" type="submit" disabled={guardandoEdicion}>
                {guardandoEdicion ? 'Guardando…' : 'Guardar cambios'}
            </button>
        </form>
    </Modal>
{/if}

{#if confirmandoRestauracion}
    <Modal titulo="Restaurar base de datos" oncerrar={cerrarConfirmacionRestauracion}>
        <div class="space-y-4">
            <p class="text-sm text-slate-600">
                Esta acción reemplazará
                <strong class="text-slate-800">toda la base operativa actual</strong> por el contenido
                del respaldo. No incluye la base FUD externa ni los archivos de RustFS. Genere un
                respaldo previo y realícela en una ventana de mantenimiento; los usuarios deben volver a
                iniciar sesión si su sesión se invalida.
            </p>

            {#if archivoRestauracion}
                <dl class="grid gap-2 rounded-lg border border-slate-200 bg-slate-50 p-3 text-sm sm:grid-cols-3">
                    <div>
                        <dt class="text-xs text-slate-500">Archivo</dt>
                        <dd class="break-all font-medium text-slate-700">{nombreArchivoRestauracion}</dd>
                    </div>
                    <div>
                        <dt class="text-xs text-slate-500">Tamaño</dt>
                        <dd class="font-medium text-slate-700">{formatearTamano(tamanoArchivoRestauracion)}</dd>
                    </div>
                    <div>
                        <dt class="text-xs text-slate-500">Seleccionado</dt>
                        <dd class="font-medium text-slate-700">{fechaSeleccionArchivo}</dd>
                    </div>
                </dl>
            {/if}

            {#if restaurando}
                <p class="rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-800" role="status" aria-live="polite">
                    Restaurando base de datos… esto puede tardar varios minutos; no cierre la aplicación.
                </p>
            {/if}

            {#if errorRestauracion}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                    {errorRestauracion}
                </p>
            {/if}

            <label class="block text-sm">
                <span class="mb-1 block font-medium text-slate-600">
                    Escribe <code class="rounded bg-slate-100 px-1 py-0.5 font-semibold">RESTAURAR</code>
                    para confirmar
                </span>
                <input
                    class="campo"
                    bind:value={textoConfirmacion}
                    type="text"
                    autocomplete="off"
                    spellcheck="false"
                    disabled={restaurando}
                    aria-label="Confirmación para restaurar la base de datos"
                />
            </label>

            <div class="flex flex-wrap justify-end gap-2">
                <button
                    class="btn-secundario"
                    type="button"
                    onclick={cerrarConfirmacionRestauracion}
                    disabled={restaurando}
                >
                    Cancelar
                </button>
                <button
                    class="btn-peligro"
                    type="button"
                    onclick={restaurarBaseDatos}
                    disabled={restaurando || textoConfirmacion.trim() !== 'RESTAURAR'}
                >
                    {restaurando ? 'Restaurando…' : 'Restaurar base de datos'}
                </button>
            </div>
        </div>
    </Modal>
{/if}
