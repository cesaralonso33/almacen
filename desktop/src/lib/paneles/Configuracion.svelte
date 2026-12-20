<script lang="ts">
    import { onDestroy, onMount } from 'svelte';
    import { api } from '../api';
    import { app } from '../estado.svelte';

    type Integracion = {
        clave: string;
        url: string;
        token_configurado: boolean;
        activo: boolean;
    };

    type ConfigTodo = {
        tenant: string;
        client_id: string;
        client_secret_configurado: boolean;
        list_id: string;
        graph_url: string;
        oauth_url: string;
        activo: boolean;
        conectado: boolean;
        cuenta: string | null;
    };

    type ListaTodo = {
        id: string;
        nombre: string;
        predeterminada: boolean;
    };

    let cargando = $state(true);
    let guardando = $state<string | null>(null);

    let urlExpediente = $state('');
    let tokenExpediente = $state('');
    let tokenExpedienteConfigurado = $state(false);
    let activoExpediente = $state(false);
    let pruebaExpediente = $state('');
    let probandoExpediente = $state(false);
    let resultadoExpediente = $state<any>(null);

    let urlPaperless = $state('');
    let tokenPaperless = $state('');
    let tokenPaperlessConfigurado = $state(false);
    let activoPaperless = $state(false);
    let probandoPaperless = $state(false);

    let urlNetbird = $state('');
    let activoNetbird = $state(false);
    let probandoNetbird = $state(false);

    let todoTenant = $state('common');
    let todoClientId = $state('');
    let todoClientSecret = $state('');
    let todoClientSecretConfigurado = $state(false);
    let todoListId = $state('');
    let todoGraphUrl = $state('');
    let todoOauthUrl = $state('');
    let todoActivo = $state(false);
    let todoConectado = $state(false);
    let todoCuenta = $state<string | null>(null);
    let todoGuardando = $state(false);
    let todoIniciando = $state(false);
    let todoDesconectando = $state(false);
    let todoProbando = $state(false);
    let todoEsperando = $state(false);
    let todoDispositivo = $state<{
        user_code: string;
        verification_uri: string;
        message?: string;
        expires_in?: number;
        interval?: number;
    } | null>(null);
    let todoEstadoDispositivo = $state('');
    let todoError = $state('');
    let todoListas = $state<ListaTodo[]>([]);
    let todoTemporizador: ReturnType<typeof setTimeout> | null = null;

    onMount(cargar);
    onDestroy(detenerEsperaTodo);

    function aplicar(integracion: Integracion) {
        if (integracion.clave === 'EXPEDIENTE') {
            urlExpediente = integracion.url;
            tokenExpedienteConfigurado = integracion.token_configurado;
            activoExpediente = integracion.activo;
        } else if (integracion.clave === 'PAPERLESS') {
            urlPaperless = integracion.url;
            tokenPaperlessConfigurado = integracion.token_configurado;
            activoPaperless = integracion.activo;
        } else if (integracion.clave === 'NETBIRD') {
            urlNetbird = integracion.url;
            activoNetbird = integracion.activo;
        }
    }

    function aplicarTodo(config: ConfigTodo) {
        todoTenant = config.tenant || 'common';
        todoClientId = config.client_id || '';
        todoClientSecret = '';
        todoClientSecretConfigurado = config.client_secret_configurado;
        todoListId = config.list_id || '';
        todoGraphUrl = config.graph_url || '';
        todoOauthUrl = config.oauth_url || '';
        todoActivo = config.activo;
        todoConectado = config.conectado;
        todoCuenta = config.cuenta;
    }

    async function cargar() {
        cargando = true;
        try {
            const respuesta = await api<{ integraciones: Integracion[] }>(
                'GET',
                '/api/v1/integraciones'
            );
            for (const integracion of respuesta.integraciones) aplicar(integracion);
            const todo = await api<ConfigTodo>('GET', '/api/v1/microsoft-todo');
            aplicarTodo(todo);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cargando = false;
        }
    }

    async function guardarIntegracion(
        clave: 'EXPEDIENTE' | 'PAPERLESS'
    ): Promise<Integracion | null> {
        const esExpediente = clave === 'EXPEDIENTE';
        const url = esExpediente ? urlExpediente : urlPaperless;
        const token = esExpediente ? tokenExpediente : tokenPaperless;
        const activo = esExpediente ? activoExpediente : activoPaperless;

        guardando = clave;
        try {
            const actualizada = await api<Integracion>(
                'PUT',
                `/api/v1/integraciones/${clave}`,
                {
                    url: url.trim(),
                    token: token.trim() ? token.trim() : null,
                    activo
                }
            );
            aplicar(actualizada);
            if (esExpediente) tokenExpediente = '';
            else tokenPaperless = '';
            return actualizada;
        } catch (error) {
            app.avisar(String(error), 'error');
            return null;
        } finally {
            guardando = null;
        }
    }

    async function guardar(clave: 'EXPEDIENTE' | 'PAPERLESS') {
        const actualizada = await guardarIntegracion(clave);
        if (actualizada) app.avisar('Configuración guardada');
    }

    async function probarExpediente() {
        const numero = pruebaExpediente.trim();
        if (!numero) {
            app.avisar('Capture un número de expediente para probar', 'error');
            return;
        }
        probandoExpediente = true;
        resultadoExpediente = null;
        try {
            resultadoExpediente = await api<any>(
                'POST',
                '/api/v1/integraciones/expediente/consultar',
                { expediente: numero }
            );
            app.avisar('Consulta realizada');
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            probandoExpediente = false;
        }
    }

    async function probarPaperless() {
        probandoPaperless = true;
        try {
            const guardada = await guardarIntegracion('PAPERLESS');
            if (!guardada) return;
            if (!guardada.activo) {
                app.avisar('Active la integración Paperless-ngx antes de probar', 'error');
                return;
            }
            await api('POST', '/api/v1/integraciones/paperless/probar', {});
            app.avisar('Conexión con Paperless-ngx correcta');
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            probandoPaperless = false;
        }
    }

    async function guardarNetbird(): Promise<Integracion | null> {
        guardando = 'NETBIRD';
        try {
            const actualizada = await api<Integracion>(
                'PUT',
                '/api/v1/integraciones/NETBIRD',
                {
                    url: urlNetbird.trim(),
                    token: null,
                    activo: activoNetbird
                }
            );
            aplicar(actualizada);
            return actualizada;
        } catch (error) {
            app.avisar(String(error), 'error');
            return null;
        } finally {
            guardando = null;
        }
    }

    async function guardarNetbirdConfig() {
        const actualizada = await guardarNetbird();
        if (actualizada) app.avisar('Configuración de NetBird guardada');
    }

    async function probarNetbird() {
        probandoNetbird = true;
        try {
            const guardada = await guardarNetbird();
            if (!guardada) return;
            if (!guardada.activo) {
                app.avisar('Active la integración NetBird antes de probar', 'error');
                return;
            }
            const resultado = await api<{ ok: boolean; mensaje: string }>(
                'POST',
                '/api/v1/integraciones/netbird/probar',
                {}
            );
            app.avisar(resultado.mensaje || 'Conexión a través de NetBird correcta');
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            probandoNetbird = false;
        }
    }

    function detenerEsperaTodo() {
        if (todoTemporizador !== null) {
            clearTimeout(todoTemporizador);
            todoTemporizador = null;
        }
        todoEsperando = false;
    }

    async function guardarTodo(mostrarError = true): Promise<ConfigTodo | null> {
        todoGuardando = true;
        todoError = '';
        try {
            const actualizada = await api<ConfigTodo>('PUT', '/api/v1/microsoft-todo', {
                tenant: todoTenant.trim() || 'common',
                client_id: todoClientId.trim(),
                client_secret: todoClientSecret.trim() ? todoClientSecret.trim() : null,
                list_id: todoListId.trim(),
                activo: todoActivo,
                graph_url: todoGraphUrl.trim() || null,
                oauth_url: todoOauthUrl.trim() || null
            });
            aplicarTodo(actualizada);
            return actualizada;
        } catch (error) {
            todoError = String(error);
            if (mostrarError) app.avisar(todoError, 'error');
            return null;
        } finally {
            todoGuardando = false;
        }
    }

    async function guardarMicrosoftTodo() {
        detenerEsperaTodo();
        todoDispositivo = null;
        todoEstadoDispositivo = '';
        const guardada = await guardarTodo();
        if (guardada) app.avisar('Configuración de Microsoft To Do guardada');
    }

    async function iniciarDispositivo() {
        detenerEsperaTodo();
        todoDispositivo = null;
        todoEstadoDispositivo = '';
        todoListas = [];
        todoError = '';
        todoIniciando = true;
        try {
            const guardada = await guardarTodo(false);
            if (!guardada) {
                if (todoError) app.avisar(todoError, 'error');
                return;
            }
            if (!guardada.activo) {
                todoError = 'Active la integración Microsoft To Do antes de conectar la cuenta.';
                app.avisar(todoError, 'error');
                return;
            }
            const datos = await api<{
                user_code: string;
                verification_uri: string;
                message?: string;
                expires_in?: number;
                interval?: number;
            }>('POST', '/api/v1/microsoft-todo/dispositivo', {});
            todoDispositivo = datos;
            todoEstadoDispositivo = datos.message || 'Capture el código en el sitio de Microsoft.';
            app.avisar('Código de vinculación generado');
            programarConsultaTodo(datos.interval ?? 5, datos.expires_in ?? 900);
        } catch (error) {
            todoError = String(error);
            app.avisar(todoError, 'error');
        } finally {
            todoIniciando = false;
        }
    }

    function programarConsultaTodo(intervalo: number, restante: number) {
        detenerEsperaTodo();
        if (restante <= 0) {
            todoDispositivo = null;
            todoEstadoDispositivo =
                'El código expiró. Genere uno nuevo para conectar la cuenta de Microsoft.';
            return;
        }
        const espera = Math.max(1, Math.min(Math.ceil(intervalo), 30));
        todoEsperando = true;
        todoTemporizador = setTimeout(() => {
            todoTemporizador = null;
            void consultarDispositivo(intervalo, restante - espera);
        }, espera * 1000);
    }

    async function consultarDispositivo(intervalo: number, restante: number) {
        try {
            const resultado = await api<{
                conectado: boolean;
                estado?: string;
                mensaje?: string;
                cuenta?: string | null;
            }>('POST', '/api/v1/microsoft-todo/dispositivo/completar', {});
            if (resultado.conectado) {
                todoConectado = true;
                todoCuenta = resultado.cuenta ?? todoCuenta;
                todoDispositivo = null;
                todoEstadoDispositivo = 'Cuenta de Microsoft conectada.';
                detenerEsperaTodo();
                app.avisar('Cuenta de Microsoft To Do conectada');
                return;
            }
            todoEstadoDispositivo = resultado.mensaje || 'Esperando autorización en Microsoft…';
            programarConsultaTodo(intervalo, restante);
        } catch (error) {
            detenerEsperaTodo();
            todoError = String(error);
            app.avisar(todoError, 'error');
        }
    }

    async function desconectarTodo() {
        detenerEsperaTodo();
        todoDesconectando = true;
        todoError = '';
        try {
            const config = await api<ConfigTodo>(
                'POST',
                '/api/v1/microsoft-todo/desconectar',
                {}
            );
            aplicarTodo(config);
            todoDispositivo = null;
            todoEstadoDispositivo = '';
            todoListas = [];
            app.avisar('Cuenta de Microsoft desconectada');
        } catch (error) {
            todoError = String(error);
            app.avisar(todoError, 'error');
        } finally {
            todoDesconectando = false;
        }
    }

    async function probarTodo() {
        todoProbando = true;
        todoError = '';
        todoListas = [];
        try {
            const guardada = await guardarTodo(false);
            if (!guardada) {
                if (todoError) app.avisar(todoError, 'error');
                return;
            }
            if (!guardada.activo) {
                todoError = 'Active la integración Microsoft To Do antes de probar.';
                app.avisar(todoError, 'error');
                return;
            }
            if (!guardada.conectado) {
                todoError = 'Conecte una cuenta de Microsoft antes de probar la conexión.';
                app.avisar(todoError, 'error');
                return;
            }
            const respuesta = await api<{
                ok: boolean;
                cuenta?: string | null;
                listas: ListaTodo[];
            }>('POST', '/api/v1/microsoft-todo/probar', {});
            todoListas = respuesta.listas || [];
            if (respuesta.cuenta) todoCuenta = respuesta.cuenta;
            app.avisar(`Conexión correcta. Se encontraron ${todoListas.length} lista(s).`);
        } catch (error) {
            todoError = String(error);
            app.avisar(todoError, 'error');
        } finally {
            todoProbando = false;
        }
    }

    function usarListaTodo(id: string) {
        todoListId = id;
        app.avisar('Lista seleccionada. Guarde la configuración para aplicarla.');
    }
</script>

<div class="space-y-4">
    <div>
        <h2 class="text-lg font-semibold text-slate-800">Configuración de integraciones</h2>
        <p class="text-sm text-slate-500">
            Conexiones que utiliza el servidor para consultar expedientes y traer documentos desde
            Paperless-ngx. Los tokens se guardan en el servidor y no se vuelven a mostrar.
        </p>
    </div>

    {#if cargando}
        <p class="text-sm text-slate-500">Cargando configuración…</p>
    {:else}
        <section class="tarjeta space-y-4 p-4">
            <div>
                <h3 class="text-sm font-semibold text-slate-700">API de consulta de expedientes</h3>
                <p class="mt-1 text-sm text-slate-500">
                    Al capturar el número de expediente en un DARFE, el botón “Consultar expediente”
                    llenará nombre, correo y teléfono. La CURP se llena si la API la devuelve.
                </p>
            </div>

            <div class="grid gap-3 md:grid-cols-2">
                <label class="block text-sm md:col-span-2">
                    <span class="mb-1 block font-medium text-slate-600">URL del servicio</span>
                    <input
                        class="campo"
                        type="url"
                        bind:value={urlExpediente}
                        placeholder="https://servidor.institucional/api/BuscaExpediente"
                    />
                    <span class="mt-1 block text-xs text-slate-500">
                        URL completa del endpoint; se envía un POST con <code>expediente</code> en JSON.
                    </span>
                </label>

                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Token Bearer</span>
                    <input
                        class="campo"
                        type="password"
                        autocomplete="off"
                        bind:value={tokenExpediente}
                        placeholder={tokenExpedienteConfigurado
                            ? 'Token configurado; deje vacío para conservarlo'
                            : 'Token de acceso'}
                    />
                </label>

                <label class="flex items-end gap-2 pb-2 text-sm text-slate-700">
                    <input type="checkbox" bind:checked={activoExpediente} />
                    Integración activa
                </label>
            </div>

            <div class="flex flex-wrap items-center gap-2">
                <button
                    class="btn-primario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={() => guardar('EXPEDIENTE')}
                    disabled={guardando === 'EXPEDIENTE'}
                >
                    {guardando === 'EXPEDIENTE' ? 'Guardando…' : 'Guardar'}
                </button>
                {#if tokenExpedienteConfigurado}
                    <span class="insignia bg-emerald-100 text-emerald-700">Token configurado</span>
                {/if}
            </div>

            <div class="grid gap-3 border-t border-slate-100 pt-4 md:grid-cols-[1fr_auto]">
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Expediente de prueba</span>
                    <input
                        class="campo"
                        bind:value={pruebaExpediente}
                        placeholder="00002898/2026"
                    />
                </label>
                <button
                    class="btn-secundario self-end px-3 py-1.5 text-xs"
                    type="button"
                    onclick={probarExpediente}
                    disabled={probandoExpediente}
                >
                    {probandoExpediente ? 'Consultando…' : 'Probar consulta'}
                </button>
            </div>

            {#if resultadoExpediente}
                <div class="rounded-lg bg-slate-50 p-3 text-sm text-slate-700">
                    <p><strong>Nombre:</strong> {resultadoExpediente.nombre || '—'}</p>
                    <p><strong>Correo:</strong> {resultadoExpediente.correo || '—'}</p>
                    <p><strong>Teléfono:</strong> {resultadoExpediente.telefono || '—'}</p>
                    <p>
                        <strong>CURP:</strong>
                        {resultadoExpediente.curp || 'La API no devolvió CURP'}
                    </p>
                </div>
            {/if}
        </section>

        <section class="tarjeta space-y-4 p-4">
            <div>
                <h3 class="text-sm font-semibold text-slate-700">Paperless-ngx</h3>
                <p class="mt-1 text-sm text-slate-500">
                    Permite importar un documento por su ID desde Paperless hacia un campo de
                    documentos del DARFE. Use la URL base del servidor, sin <code>/api</code>.
                    Al probar la conexión se guardan primero los datos capturados.
                </p>
            </div>

            <div class="grid gap-3 md:grid-cols-2">
                <label class="block text-sm md:col-span-2">
                    <span class="mb-1 block font-medium text-slate-600">URL base</span>
                    <input
                        class="campo"
                        type="url"
                        bind:value={urlPaperless}
                        placeholder="https://paperless.institucional.mx"
                    />
                    <span class="mt-1 block text-xs text-slate-500">
                        Si pega la URL terminada en <code>/api</code>, se ajustará automáticamente.
                    </span>
                </label>

                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Token de Paperless</span>
                    <input
                        class="campo"
                        type="password"
                        autocomplete="off"
                        bind:value={tokenPaperless}
                        placeholder={tokenPaperlessConfigurado
                            ? 'Token configurado; deje vacío para conservarlo'
                            : 'Token de API de Paperless'}
                    />
                </label>

                <label class="flex items-end gap-2 pb-2 text-sm text-slate-700">
                    <input type="checkbox" bind:checked={activoPaperless} />
                    Integración activa
                </label>
            </div>

            <div class="flex flex-wrap items-center gap-2">
                <button
                    class="btn-primario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={() => guardar('PAPERLESS')}
                    disabled={guardando === 'PAPERLESS'}
                >
                    {guardando === 'PAPERLESS' ? 'Guardando…' : 'Guardar'}
                </button>
                <button
                    class="btn-secundario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={probarPaperless}
                    disabled={probandoPaperless || guardando === 'PAPERLESS'}
                >
                    {probandoPaperless ? 'Probando…' : 'Probar conexión'}
                </button>
                {#if tokenPaperlessConfigurado}
                    <span class="insignia bg-emerald-100 text-emerald-700">Token configurado</span>
                {/if}
            </div>
        </section>

        <section class="tarjeta space-y-4 p-4">
            <div>
                <h3 class="text-sm font-semibold text-slate-700">NetBird (proxy de salida)</h3>
                <p class="mt-1 text-sm text-slate-500">
                    Si el servidor ya está conectado a NetBird mediante un proxy SOCKS5 o HTTP,
                    configúrelo aquí para que la API envíe por ese proxy las conexiones a
                    Paperless-ngx y a la API de consulta de expedientes. Esta pantalla no instala
                    ni administra el cliente NetBird.
                </p>
            </div>

            <div class="grid gap-3 md:grid-cols-2">
                <label class="block text-sm md:col-span-2">
                    <span class="mb-1 block font-medium text-slate-600">URL del proxy NetBird</span>
                    <input
                        class="campo font-mono text-xs"
                        type="text"
                        bind:value={urlNetbird}
                        placeholder="socks5h://netbird:1080"
                    />
                    <span class="mt-1 block text-xs text-slate-500">
                        Esquemas permitidos: <code>socks5</code>, <code>socks5h</code>,
                        <code>http</code> y <code>https</code>; incluya host y puerto. No escriba
                        usuario ni contraseña en la URL.
                    </span>
                </label>

                <label class="flex items-end gap-2 pb-2 text-sm text-slate-700">
                    <input type="checkbox" bind:checked={activoNetbird} />
                    Integración activa
                </label>
            </div>

            <div class="flex flex-wrap items-center gap-2">
                <button
                    class="btn-primario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={guardarNetbirdConfig}
                    disabled={guardando === 'NETBIRD'}
                >
                    {guardando === 'NETBIRD' ? 'Guardando…' : 'Guardar'}
                </button>
                <button
                    class="btn-secundario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={probarNetbird}
                    disabled={probandoNetbird || guardando === 'NETBIRD'}
                >
                    {probandoNetbird ? 'Probando…' : 'Probar conexión'}
                </button>
            </div>

            <p class="text-xs text-slate-500">
                Probar conexión guarda primero estos datos y verifica, a través del proxy, que la
                API alcanza la URL base configurada de Paperless-ngx.
            </p>
        </section>

        <section class="tarjeta space-y-4 p-4">
            <div class="flex flex-wrap items-start justify-between gap-3">
                <div>
                    <h3 class="text-sm font-semibold text-slate-700">Microsoft To Do</h3>
                    <p class="mt-1 text-sm text-slate-500">
                        Cada documento creado se sincroniza como una tarea con su título, descripción
                        y archivo adjunto. Requiere una aplicación registrada en Microsoft Entra ID
                        con permiso delegado <code>Tasks.ReadWrite</code>.
                    </p>
                </div>
                <span
                    class="insignia {todoConectado
                        ? 'bg-emerald-100 text-emerald-700'
                        : 'bg-slate-100 text-slate-600'}"
                >
                    {todoConectado ? 'Conectado' : 'Sin conectar'}
                </span>
            </div>

            <div class="rounded-lg border border-sky-200 bg-sky-50 px-3 py-2 text-xs text-sky-900">
                <p class="font-medium">Antes de conectar revise su registro en Microsoft Entra ID:</p>
                <ul class="mt-1 list-disc space-y-0.5 pl-4">
                    <li>Autenticación → Permitir flujos de cliente público (Allow public client flows): Sí.</li>
                    <li>Permisos de API → Microsoft Graph → Permisos delegados: <code>Tasks.ReadWrite</code>, <code>User.Read</code> y <code>offline_access</code>.</li>
                    <li>Si la institución lo requiere, solicite consentimiento de administrador para esos permisos.</li>
                    <li>Después use <strong>Conectar cuenta</strong> y capture el código en la página de Microsoft.</li>
                </ul>
            </div>

            {#if todoConectado && todoCuenta}
                <p class="rounded-lg bg-slate-50 px-3 py-2 text-xs text-slate-600">
                    Cuenta conectada: <strong class="text-slate-700">{todoCuenta}</strong>
                </p>
            {/if}

            <div class="grid gap-3 md:grid-cols-2">
                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Directorio (tenant)</span>
                    <input class="campo" bind:value={todoTenant} placeholder="common" />
                    <span class="mt-1 block text-xs text-slate-500">
                        Use <code>common</code> o el identificador de su inquilino.
                    </span>
                </label>

                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">ID de aplicación</span>
                    <input
                        class="campo font-mono text-xs"
                        bind:value={todoClientId}
                        placeholder="00000000-0000-0000-0000-000000000000"
                    />
                    <span class="mt-1 block text-xs text-slate-500">
                        Client ID de la aplicación registrada en Microsoft Entra ID.
                    </span>
                </label>

                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Secreto del cliente (opcional)</span>
                    <input
                        class="campo"
                        type="password"
                        autocomplete="off"
                        bind:value={todoClientSecret}
                        placeholder={todoClientSecretConfigurado
                            ? 'Secreto configurado; deje vacío para conservarlo'
                            : 'No requerido para código de dispositivo'}
                    />
                    <span class="mt-1 block text-xs text-slate-500">
                        No es necesario para el flujo de código de dispositivo; déjelo vacío. Si ya había capturado un valor, el flujo de código de dispositivo no lo utiliza.
                    </span>
                </label>

                <label class="block text-sm">
                    <span class="mb-1 block font-medium text-slate-600">Lista de tareas</span>
                    <input
                        class="campo font-mono text-xs"
                        bind:value={todoListId}
                        placeholder="Vacío = lista predeterminada"
                    />
                    <span class="mt-1 block text-xs text-slate-500">
                        ID de la lista de Microsoft To Do; si queda vacío se usa la lista
                        predeterminada.
                    </span>
                </label>

                <label class="flex items-end gap-2 pb-2 text-sm text-slate-700 md:col-span-2">
                    <input type="checkbox" bind:checked={todoActivo} />
                    Integración activa
                </label>
            </div>

            <details class="rounded-lg border border-slate-200 bg-slate-50/60 p-3 text-sm">
                <summary class="cursor-pointer font-medium text-slate-600">
                    Opciones avanzadas
                </summary>
                <div class="mt-3 grid gap-3 md:grid-cols-2">
                    <label class="block text-sm">
                        <span class="mb-1 block font-medium text-slate-600">
                            URL de Microsoft Graph
                        </span>
                        <input
                            class="campo"
                            type="url"
                            bind:value={todoGraphUrl}
                            placeholder="https://graph.microsoft.com/v1.0"
                        />
                    </label>
                    <label class="block text-sm">
                        <span class="mb-1 block font-medium text-slate-600">
                            URL de Microsoft Entra ID
                        </span>
                        <input
                            class="campo"
                            type="url"
                            bind:value={todoOauthUrl}
                            placeholder="https://login.microsoftonline.com"
                        />
                    </label>
                </div>
            </details>

            <div class="flex flex-wrap items-center gap-2">
                <button
                    class="btn-primario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={guardarMicrosoftTodo}
                    disabled={todoGuardando || todoIniciando || todoProbando || todoDesconectando}
                >
                    {todoGuardando ? 'Guardando…' : 'Guardar'}
                </button>
                <button
                    class="btn-secundario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={iniciarDispositivo}
                    disabled={todoGuardando || todoIniciando || todoProbando || todoDesconectando}
                >
                    {todoIniciando
                        ? 'Generando código…'
                        : todoConectado
                          ? 'Reconectar cuenta'
                          : 'Conectar cuenta'}
                </button>
                <button
                    class="btn-secundario px-3 py-1.5 text-xs"
                    type="button"
                    onclick={probarTodo}
                    disabled={todoGuardando || todoIniciando || todoProbando || todoDesconectando}
                >
                    {todoProbando ? 'Probando…' : 'Probar conexión'}
                </button>
                {#if todoConectado || todoDispositivo}
                    <button
                        class="btn-peligro px-3 py-1.5 text-xs"
                        type="button"
                        onclick={desconectarTodo}
                        disabled={todoDesconectando || todoGuardando || todoIniciando}
                    >
                        {todoDesconectando ? 'Desconectando…' : 'Desconectar'}
                    </button>
                {/if}
                {#if todoClientSecretConfigurado}
                    <span class="insignia bg-emerald-100 text-emerald-700">
                        Secreto configurado
                    </span>
                {/if}
            </div>

            {#if todoError}
                <p class="rounded-lg bg-rose-50 px-3 py-2 text-sm text-rose-700" role="alert">
                    {todoError}
                </p>
            {/if}

            {#if todoDispositivo}
                <div class="space-y-2 rounded-lg border border-slate-200 bg-slate-50 p-4">
                    <p class="text-sm font-semibold text-slate-700">Vincular cuenta de Microsoft</p>
                    <p class="text-xs text-slate-600">
                        1. Abra
                        <a
                            class="font-medium text-institucional-700 underline"
                            href={todoDispositivo.verification_uri}
                            target="_blank"
                            rel="noreferrer">{todoDispositivo.verification_uri}</a
                        >
                        en su navegador.
                    </p>
                    <p class="text-xs text-slate-600">
                        2. Capture este código cuando Microsoft lo solicite:
                    </p>
                    <p
                        class="font-mono text-2xl font-semibold tracking-[0.2em] text-institucional-700"
                        aria-label="Código de vinculación"
                    >
                        {todoDispositivo.user_code}
                    </p>
                    {#if todoEstadoDispositivo}
                        <p class="text-xs text-slate-600" role="status">{todoEstadoDispositivo}</p>
                    {/if}
                    {#if todoEsperando}
                        <p class="text-xs text-slate-500">Esperando autorización en Microsoft…</p>
                    {/if}
                </div>
            {:else if todoEstadoDispositivo}
                <p class="rounded-lg bg-slate-50 px-3 py-2 text-xs text-slate-600" role="status">
                    {todoEstadoDispositivo}
                </p>
            {/if}

            {#if todoListas.length > 0}
                <div class="rounded-lg border border-slate-200 bg-white p-3">
                    <p class="text-xs font-semibold uppercase tracking-wide text-slate-500">
                        Listas encontradas
                    </p>
                    <ul class="mt-2 space-y-2">
                        {#each todoListas as lista}
                            <li
                                class="flex flex-wrap items-center justify-between gap-2 rounded-md bg-slate-50 px-3 py-2 text-sm"
                            >
                                <span>
                                    <span class="font-medium text-slate-700">{lista.nombre}</span>
                                    {#if lista.predeterminada}
                                        <span
                                            class="insignia ml-1 bg-slate-200 text-slate-700"
                                        >
                                            Predeterminada
                                        </span>
                                    {/if}
                                    <span
                                        class="mt-0.5 block break-all font-mono text-[11px] text-slate-500"
                                        >{lista.id}</span
                                    >
                                </span>
                                <button
                                    class="btn-secundario px-2 py-1 text-xs"
                                    type="button"
                                    onclick={() => usarListaTodo(lista.id)}
                                >
                                    Usar lista
                                </button>
                            </li>
                        {/each}
                    </ul>
                </div>
            {/if}
        </section>
    {/if}
</div>
