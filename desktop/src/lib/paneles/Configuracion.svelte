<script lang="ts">
    import { onDestroy, onMount } from 'svelte';
    import { api } from '../api';
    import { fudApi } from '../fudApi';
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

    type ConfigFud = {
        host: string;
        port: number;
        database: string;
        usuario: string;
        ssl_mode: string;
        activo: boolean;
        password_configurado: boolean;
        conectado: boolean;
        origen: string;
        s3_endpoint: string;
        s3_bucket: string;
        s3_access_key: string;
        s3_region: string;
        s3_path_style: boolean;
        s3_activo: boolean;
        s3_secret_configurado: boolean;
    };

    let cargando = $state(true);
    let guardando = $state<string | null>(null);
    let pestanaActiva = $state<'expediente' | 'paperless' | 'netbird' | 'fud' | 'todo'>(
        'expediente'
    );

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

    let fudHost = $state('localhost');
    let fudPort = $state(5432);
    let fudDatabase = $state('postgres');
    let fudUsuario = $state('postgres');
    let fudPassword = $state('');
    let fudPasswordConfigurado = $state(false);
    let fudSslMode = $state('prefer');
    let fudActivo = $state(false);
    let fudConectado = $state(false);
    let fudOrigen = $state('ninguno');
    let fudGuardando = $state(false);
    let fudProbando = $state(false);
    let fudError = $state('');
    let fudMensaje = $state('');

    let fudS3Endpoint = $state('');
    let fudS3Bucket = $state('');
    let fudS3AccessKey = $state('');
    let fudS3SecretKey = $state('');
    let fudS3SecretConfigurado = $state(false);
    let fudS3Region = $state('us-east-1');
    let fudS3PathStyle = $state(true);
    let fudS3Activo = $state(false);
    let fudProbandoS3 = $state(false);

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

    function aplicarFud(config: ConfigFud) {
        fudHost = config.host || 'localhost';
        fudPort = config.port || 5432;
        fudDatabase = config.database || 'postgres';
        fudUsuario = config.usuario || 'postgres';
        fudPassword = '';
        fudPasswordConfigurado = config.password_configurado;
        fudSslMode = config.ssl_mode || 'prefer';
        fudActivo = config.activo;
        fudConectado = config.conectado;
        fudOrigen = config.origen || 'ninguno';
        fudS3Endpoint = config.s3_endpoint || '';
        fudS3Bucket = config.s3_bucket || '';
        fudS3AccessKey = config.s3_access_key || '';
        fudS3SecretKey = '';
        fudS3SecretConfigurado = config.s3_secret_configurado === true;
        fudS3Region = config.s3_region || 'us-east-1';
        fudS3PathStyle = config.s3_path_style !== false;
        fudS3Activo = config.s3_activo === true;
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
            const fud = await fudApi<ConfigFud>('GET', '/api/v1/fud/configuracion');
            aplicarFud(fud);
        } catch (error) {
            app.avisar(String(error), 'error');
        } finally {
            cargando = false;
        }
    }

    function cuerpoFud(): Record<string, unknown> {
        const cuerpo: Record<string, unknown> = {
            host: fudHost.trim(),
            port: Number(fudPort),
            database: fudDatabase.trim(),
            usuario: fudUsuario.trim(),
            ssl_mode: fudSslMode,
            activo: fudActivo,
            s3_endpoint: fudS3Endpoint.trim(),
            s3_bucket: fudS3Bucket.trim(),
            s3_access_key: fudS3AccessKey.trim(),
            s3_region: fudS3Region.trim() || 'us-east-1',
            s3_path_style: fudS3PathStyle,
            s3_activo: fudS3Activo
        };
        if (fudPassword.trim()) cuerpo.password = fudPassword.trim();
        if (fudS3SecretKey.trim()) cuerpo.s3_secret_key = fudS3SecretKey.trim();
        return cuerpo;
    }

    function validarFudS3(activando: boolean): boolean {
        const endpoint = fudS3Endpoint.trim();
        if (endpoint && !/^https?:\/\//i.test(endpoint)) {
            app.avisar('El endpoint S3 debe comenzar con http:// o https://', 'error');
            return false;
        }
        if (!activando) return true;
        if (!endpoint) {
            app.avisar('Capture el endpoint S3 (RustFS) para activar RustFS', 'error');
            return false;
        }
        if (!fudS3Bucket.trim()) {
            app.avisar('Capture el bucket de RustFS para activarlo', 'error');
            return false;
        }
        if (!fudS3AccessKey.trim()) {
            app.avisar('Capture la access key de RustFS para activarlo', 'error');
            return false;
        }
        if (!fudS3SecretKey.trim() && !fudS3SecretConfigurado) {
            app.avisar('Capture la secret key de RustFS para activarlo', 'error');
            return false;
        }
        return true;
    }

    async function guardarConfigFud() {
        if (!validarFudS3(fudS3Activo)) return;
        fudGuardando = true;
        fudError = '';
        fudMensaje = '';
        try {
            const config = await fudApi<ConfigFud>(
                'PUT',
                '/api/v1/fud/configuracion',
                cuerpoFud()
            );
            aplicarFud(config);
            app.avisar(
                config.conectado
                    ? 'Configuración FUD guardada y conectada'
                    : 'Configuración FUD guardada'
            );
        } catch (error) {
            fudError = String(error);
            app.avisar(fudError, 'error');
        } finally {
            fudGuardando = false;
        }
    }

    async function probarConfigFud() {
        fudProbando = true;
        fudError = '';
        fudMensaje = '';
        try {
            const respuesta = await fudApi<{ ok: boolean; mensaje: string }>(
                'POST',
                '/api/v1/fud/configuracion/probar',
                cuerpoFud()
            );
            fudMensaje = respuesta.mensaje || 'Conexión correcta con la base de datos FUD';
            app.avisar(fudMensaje);
        } catch (error) {
            fudError = String(error);
            app.avisar(fudError, 'error');
        } finally {
            fudProbando = false;
        }
    }

    async function probarConfigFudS3() {
        if (!validarFudS3(false)) return;
        if (!fudS3Endpoint.trim()) {
            app.avisar('Capture el endpoint S3 (RustFS) para probar la conexión', 'error');
            return;
        }
        fudProbandoS3 = true;
        fudError = '';
        fudMensaje = '';
        try {
            const respuesta = await fudApi<{ ok: boolean; mensaje: string }>(
                'POST',
                '/api/v1/fud/configuracion/s3/probar',
                cuerpoFud()
            );
            fudMensaje = respuesta.mensaje || 'Conexión correcta con RustFS (S3)';
            app.avisar(fudMensaje);
        } catch (error) {
            fudError = String(error);
            app.avisar(fudError, 'error');
        } finally {
            fudProbandoS3 = false;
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

<div class="mx-auto max-w-5xl space-y-6">
    <header class="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div class="max-w-2xl space-y-2">
            <p class="text-xs font-semibold uppercase tracking-[0.18em] text-institucional-600">
                Administración
            </p>
            <h2 class="text-2xl font-semibold tracking-tight text-slate-900">
                Configuración de integraciones
            </h2>
            <p class="text-sm leading-6 text-slate-600">
                Conexiones que utiliza el servidor para consultar expedientes, importar documentos
                y sincronizar tareas. Los tokens se guardan en el servidor y no se vuelven a
                mostrar.
            </p>
        </div>
        <span
            class="inline-flex w-fit shrink-0 items-center gap-2 rounded-full border border-slate-200 bg-white px-3 py-2 text-xs font-semibold text-slate-700 shadow-sm"
        >
            <span class="h-2 w-2 rounded-full bg-institucional-500" aria-hidden="true"></span>
            Solo administrador
        </span>
    </header>

    {#if cargando}
        <div class="space-y-6" aria-busy="true" aria-label="Cargando configuración">
            <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                {#each Array(4) as _}
                    <div class="h-20 animate-pulse rounded-xl border border-slate-200 bg-white"></div>
                {/each}
            </div>
            <div class="tarjeta space-y-6 p-6 sm:p-8">
                <div class="h-6 w-56 animate-pulse rounded bg-slate-200"></div>
                <div class="h-11 w-full animate-pulse rounded-lg bg-slate-100"></div>
                <div class="grid gap-4 md:grid-cols-2">
                    <div class="h-11 animate-pulse rounded-lg bg-slate-100"></div>
                    <div class="h-11 animate-pulse rounded-lg bg-slate-100"></div>
                </div>
            </div>
        </div>
    {:else}
        <div
            class="grid gap-3 sm:grid-cols-2 lg:grid-cols-5"
            role="tablist"
            aria-label="Integraciones"
        >
            <button
                type="button"
                role="tab"
                id="tab-expediente"
                aria-selected={pestanaActiva === 'expediente'}
                aria-controls="panel-expediente"
                class="flex min-h-20 items-center gap-3 rounded-xl border px-4 py-3 text-left transition {pestanaActiva ===
                'expediente'
                    ? 'border-institucional-500 bg-white shadow-sm ring-1 ring-institucional-500'
                    : 'border-slate-200 bg-white/70 hover:border-slate-300 hover:bg-white'}"
                onclick={() => (pestanaActiva = 'expediente')}
            >
                <span
                    class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg text-xs font-bold {pestanaActiva ===
                    'expediente'
                        ? 'bg-institucional-50 text-institucional-700'
                        : 'bg-slate-100 text-slate-600'}"
                    aria-hidden="true">API</span
                >
                <span class="min-w-0">
                    <span
                        class="block truncate text-sm font-semibold {pestanaActiva === 'expediente'
                            ? 'text-institucional-700'
                            : 'text-slate-800'}">Expedientes</span
                    >
                    <span class="mt-1 flex items-center gap-1.5 text-xs text-slate-600">
                        <span
                            class="h-1.5 w-1.5 rounded-full {activoExpediente
                                ? 'bg-emerald-500'
                                : 'bg-slate-400'}"
                            aria-hidden="true"
                        ></span>
                        {activoExpediente ? 'Activa' : 'Inactiva'}
                    </span>
                </span>
            </button>

            <button
                type="button"
                role="tab"
                id="tab-paperless"
                aria-selected={pestanaActiva === 'paperless'}
                aria-controls="panel-paperless"
                class="flex min-h-20 items-center gap-3 rounded-xl border px-4 py-3 text-left transition {pestanaActiva ===
                'paperless'
                    ? 'border-institucional-500 bg-white shadow-sm ring-1 ring-institucional-500'
                    : 'border-slate-200 bg-white/70 hover:border-slate-300 hover:bg-white'}"
                onclick={() => (pestanaActiva = 'paperless')}
            >
                <span
                    class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg text-xs font-bold {pestanaActiva ===
                    'paperless'
                        ? 'bg-institucional-50 text-institucional-700'
                        : 'bg-slate-100 text-slate-600'}"
                    aria-hidden="true">PL</span
                >
                <span class="min-w-0">
                    <span
                        class="block truncate text-sm font-semibold {pestanaActiva === 'paperless'
                            ? 'text-institucional-700'
                            : 'text-slate-800'}">Paperless-ngx</span
                    >
                    <span class="mt-1 flex items-center gap-1.5 text-xs text-slate-600">
                        <span
                            class="h-1.5 w-1.5 rounded-full {activoPaperless
                                ? 'bg-emerald-500'
                                : 'bg-slate-400'}"
                            aria-hidden="true"
                        ></span>
                        {activoPaperless ? 'Activa' : 'Inactiva'}
                    </span>
                </span>
            </button>

            <button
                type="button"
                role="tab"
                id="tab-netbird"
                aria-selected={pestanaActiva === 'netbird'}
                aria-controls="panel-netbird"
                class="flex min-h-20 items-center gap-3 rounded-xl border px-4 py-3 text-left transition {pestanaActiva ===
                'netbird'
                    ? 'border-institucional-500 bg-white shadow-sm ring-1 ring-institucional-500'
                    : 'border-slate-200 bg-white/70 hover:border-slate-300 hover:bg-white'}"
                onclick={() => (pestanaActiva = 'netbird')}
            >
                <span
                    class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg text-xs font-bold {pestanaActiva ===
                    'netbird'
                        ? 'bg-institucional-50 text-institucional-700'
                        : 'bg-slate-100 text-slate-600'}"
                    aria-hidden="true">NB</span
                >
                <span class="min-w-0">
                    <span
                        class="block truncate text-sm font-semibold {pestanaActiva === 'netbird'
                            ? 'text-institucional-700'
                            : 'text-slate-800'}">NetBird</span
                    >
                    <span class="mt-1 flex items-center gap-1.5 text-xs text-slate-600">
                        <span
                            class="h-1.5 w-1.5 rounded-full {activoNetbird
                                ? 'bg-emerald-500'
                                : 'bg-slate-400'}"
                            aria-hidden="true"
                        ></span>
                        {activoNetbird ? 'Activa' : 'Inactiva'}
                    </span>
                </span>
            </button>

            <button
                type="button"
                role="tab"
                id="tab-todo"
                aria-selected={pestanaActiva === 'todo'}
                aria-controls="panel-todo"
                class="flex min-h-20 items-center gap-3 rounded-xl border px-4 py-3 text-left transition {pestanaActiva ===
                'todo'
                    ? 'border-institucional-500 bg-white shadow-sm ring-1 ring-institucional-500'
                    : 'border-slate-200 bg-white/70 hover:border-slate-300 hover:bg-white'}"
                onclick={() => (pestanaActiva = 'todo')}
            >
                <span
                    class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg text-xs font-bold {pestanaActiva ===
                    'todo'
                        ? 'bg-institucional-50 text-institucional-700'
                        : 'bg-slate-100 text-slate-600'}"
                    aria-hidden="true">MS</span
                >
                <span class="min-w-0">
                    <span
                        class="block truncate text-sm font-semibold {pestanaActiva === 'todo'
                            ? 'text-institucional-700'
                            : 'text-slate-800'}">Microsoft To Do</span
                    >
                    <span class="mt-1 flex items-center gap-1.5 text-xs text-slate-600">
                        <span
                            class="h-1.5 w-1.5 rounded-full {todoConectado
                                ? 'bg-emerald-500'
                                : 'bg-slate-400'}"
                            aria-hidden="true"
                        ></span>
                        {todoConectado ? 'Conectado' : 'Sin conectar'}
                    </span>
                </span>
            </button>

            <button
                type="button"
                role="tab"
                id="tab-fud"
                aria-selected={pestanaActiva === 'fud'}
                aria-controls="panel-fud"
                class="flex min-h-20 items-center gap-3 rounded-xl border px-4 py-3 text-left transition {pestanaActiva ===
                'fud'
                    ? 'border-institucional-500 bg-white shadow-sm ring-1 ring-institucional-500'
                    : 'border-slate-200 bg-white/70 hover:border-slate-300 hover:bg-white'}"
                onclick={() => (pestanaActiva = 'fud')}
            >
                <span
                    class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg text-xs font-bold {pestanaActiva ===
                    'fud'
                        ? 'bg-institucional-50 text-institucional-700'
                        : 'bg-slate-100 text-slate-600'}"
                    aria-hidden="true">BD</span
                >
                <span class="min-w-0">
                    <span
                        class="block truncate text-sm font-semibold {pestanaActiva === 'fud'
                            ? 'text-institucional-700'
                            : 'text-slate-800'}">Base FUD</span
                    >
                    <span class="mt-1 flex items-center gap-1.5 text-xs text-slate-600">
                        <span
                            class="h-1.5 w-1.5 rounded-full {fudConectado
                                ? 'bg-emerald-500'
                                : 'bg-slate-400'}"
                            aria-hidden="true"
                        ></span>
                        {fudConectado ? 'Conectada' : 'Sin conexión'}
                    </span>
                </span>
            </button>
        </div>

        {#if pestanaActiva === 'expediente'}
            <div
                id="panel-expediente"
                role="tabpanel"
                aria-labelledby="tab-expediente"
                class="tarjeta overflow-hidden"
            >
                <div
                    class="flex flex-col gap-4 border-b border-slate-100 px-6 py-6 sm:flex-row sm:items-start sm:justify-between sm:px-8"
                >
                    <div class="max-w-2xl">
                        <p
                            class="text-xs font-semibold uppercase tracking-[0.14em] text-institucional-600"
                        >
                            Integración
                        </p>
                        <h3 class="mt-2 text-lg font-semibold text-slate-900">
                            API de consulta de expedientes
                        </h3>
                        <p class="mt-2 text-sm leading-6 text-slate-600">
                            Al capturar el número de expediente en un DARFE, el botón “Consultar
                            expediente” llenará nombre, correo y teléfono. La CURP se llena si la API
                            la devuelve.
                        </p>
                    </div>
                    <span
                        class="insignia w-fit shrink-0 border px-3 py-1 {activoExpediente
                            ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
                            : 'border-slate-200 bg-slate-100 text-slate-700'}"
                    >
                        {activoExpediente ? 'Activa' : 'Inactiva'}
                    </span>
                </div>

                <div class="space-y-6 px-6 py-6 sm:px-8 sm:py-8">
                    <div class="grid gap-4 md:grid-cols-2">
                        <label class="block text-sm md:col-span-2">
                            <span class="mb-2 block font-medium text-slate-800">URL del servicio</span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="url"
                                bind:value={urlExpediente}
                                placeholder="https://servidor.institucional/api/BuscaExpediente"
                            />
                            <span class="mt-2 block text-xs leading-5 text-slate-600">
                                URL completa del endpoint; se envía un POST con
                                <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                    >expediente</code
                                >
                                en JSON.
                            </span>
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 flex items-center gap-2 font-medium text-slate-800">
                                Token Bearer
                                {#if tokenExpedienteConfigurado}
                                    <span
                                        class="insignia border border-emerald-200 bg-emerald-50 text-emerald-800"
                                        >Configurado</span
                                    >
                                {/if}
                            </span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="password"
                                autocomplete="off"
                                bind:value={tokenExpediente}
                                placeholder={tokenExpedienteConfigurado
                                    ? 'Token configurado; deje vacío para conservarlo'
                                    : 'Token de acceso'}
                            />
                        </label>

                        <label
                            class="flex cursor-pointer items-start gap-3 rounded-xl border border-slate-200 bg-slate-50 p-4 transition hover:border-slate-300 hover:bg-slate-100/60"
                        >
                            <input
                                class="mt-0.5 h-4 w-4 rounded border-slate-400 accent-institucional-600"
                                type="checkbox"
                                bind:checked={activoExpediente}
                            />
                            <span>
                                <span class="block text-sm font-medium text-slate-800">
                                    Integración activa
                                </span>
                                <span class="mt-1 block text-xs leading-5 text-slate-600">
                                    Permite consultar expedientes desde los DARFES.
                                </span>
                            </span>
                        </label>
                    </div>

                    <div class="rounded-xl border border-slate-200 bg-slate-50 p-4 sm:p-6">
                        <p class="text-sm font-semibold text-slate-900">Probar consulta</p>
                        <p class="mt-1 text-xs leading-5 text-slate-600">
                            Escriba un número de expediente para comprobar la conexión y la
                            respuesta de la API.
                        </p>
                        <div class="mt-4 flex flex-col gap-3 sm:flex-row sm:items-end">
                            <label class="block flex-1 text-sm">
                                <span class="mb-2 block font-medium text-slate-800">
                                    Expediente de prueba
                                </span>
                                <input
                                    class="campo min-h-11 border-slate-300 bg-white px-4"
                                    bind:value={pruebaExpediente}
                                    placeholder="00002898/2026"
                                />
                            </label>
                            <button
                                class="btn-secundario min-h-11 w-full shrink-0 px-4 py-2 text-sm sm:w-auto"
                                type="button"
                                onclick={probarExpediente}
                                disabled={probandoExpediente}
                            >
                                {probandoExpediente ? 'Consultando…' : 'Probar consulta'}
                            </button>
                        </div>

                        {#if resultadoExpediente}
                            <dl
                                class="mt-4 grid gap-4 rounded-lg border border-slate-200 bg-white p-4 text-sm sm:grid-cols-2"
                            >
                                <div>
                                    <dt class="text-xs font-medium text-slate-600">Nombre</dt>
                                    <dd class="mt-1 font-medium text-slate-900">
                                        {resultadoExpediente.nombre || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-xs font-medium text-slate-600">Correo</dt>
                                    <dd class="mt-1 break-words font-medium text-slate-900">
                                        {resultadoExpediente.correo || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-xs font-medium text-slate-600">Teléfono</dt>
                                    <dd class="mt-1 font-medium text-slate-900">
                                        {resultadoExpediente.telefono || '—'}
                                    </dd>
                                </div>
                                <div>
                                    <dt class="text-xs font-medium text-slate-600">CURP</dt>
                                    <dd class="mt-1 break-words font-medium text-slate-900">
                                        {resultadoExpediente.curp || 'La API no devolvió CURP'}
                                    </dd>
                                </div>
                            </dl>
                        {/if}
                    </div>

                    <div
                        class="flex flex-col gap-3 border-t border-slate-100 pt-6 sm:flex-row sm:items-center sm:justify-end"
                    >
                        <button
                            class="btn-primario min-h-11 w-full px-5 py-2 text-sm sm:w-auto"
                            type="button"
                            onclick={() => guardar('EXPEDIENTE')}
                            disabled={guardando === 'EXPEDIENTE'}
                        >
                            {guardando === 'EXPEDIENTE' ? 'Guardando…' : 'Guardar cambios'}
                        </button>
                    </div>
                </div>
            </div>
        {:else if pestanaActiva === 'paperless'}
            <div
                id="panel-paperless"
                role="tabpanel"
                aria-labelledby="tab-paperless"
                class="tarjeta overflow-hidden"
            >
                <div
                    class="flex flex-col gap-4 border-b border-slate-100 px-6 py-6 sm:flex-row sm:items-start sm:justify-between sm:px-8"
                >
                    <div class="max-w-2xl">
                        <p
                            class="text-xs font-semibold uppercase tracking-[0.14em] text-institucional-600"
                        >
                            Integración
                        </p>
                        <h3 class="mt-2 text-lg font-semibold text-slate-900">Paperless-ngx</h3>
                        <p class="mt-2 text-sm leading-6 text-slate-600">
                            Permite importar un documento por su ID desde Paperless hacia un campo de
                            documentos del DARFE. Use la URL base del servidor, sin
                            <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800">/api</code
                            >.
                        </p>
                    </div>
                    <span
                        class="insignia w-fit shrink-0 border px-3 py-1 {activoPaperless
                            ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
                            : 'border-slate-200 bg-slate-100 text-slate-700'}"
                    >
                        {activoPaperless ? 'Activa' : 'Inactiva'}
                    </span>
                </div>

                <div class="space-y-6 px-6 py-6 sm:px-8 sm:py-8">
                    <div class="grid gap-4 md:grid-cols-2">
                        <label class="block text-sm md:col-span-2">
                            <span class="mb-2 block font-medium text-slate-800">URL base</span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="url"
                                bind:value={urlPaperless}
                                placeholder="https://paperless.institucional.mx"
                            />
                            <span class="mt-2 block text-xs leading-5 text-slate-600">
                                Si pega la URL terminada en
                                <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                    >/api</code
                                >, se ajustará automáticamente.
                            </span>
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 flex items-center gap-2 font-medium text-slate-800">
                                Token de Paperless
                                {#if tokenPaperlessConfigurado}
                                    <span
                                        class="insignia border border-emerald-200 bg-emerald-50 text-emerald-800"
                                        >Configurado</span
                                    >
                                {/if}
                            </span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="password"
                                autocomplete="off"
                                bind:value={tokenPaperless}
                                placeholder={tokenPaperlessConfigurado
                                    ? 'Token configurado; deje vacío para conservarlo'
                                    : 'Token de API de Paperless'}
                            />
                        </label>

                        <label
                            class="flex cursor-pointer items-start gap-3 rounded-xl border border-slate-200 bg-slate-50 p-4 transition hover:border-slate-300 hover:bg-slate-100/60"
                        >
                            <input
                                class="mt-0.5 h-4 w-4 rounded border-slate-400 accent-institucional-600"
                                type="checkbox"
                                bind:checked={activoPaperless}
                            />
                            <span>
                                <span class="block text-sm font-medium text-slate-800">
                                    Integración activa
                                </span>
                                <span class="mt-1 block text-xs leading-5 text-slate-600">
                                    Habilita la importación de documentos desde Paperless.
                                </span>
                            </span>
                        </label>
                    </div>

                    <div
                        class="flex flex-col gap-3 border-t border-slate-100 pt-6 sm:flex-row sm:items-center sm:justify-between"
                    >
                        <p class="text-xs leading-5 text-slate-600">
                            Probar conexión guarda primero los datos capturados.
                        </p>
                        <div class="flex flex-col-reverse gap-3 sm:flex-row sm:items-center">
                            <button
                                class="btn-secundario min-h-11 w-full px-4 py-2 text-sm sm:w-auto"
                                type="button"
                                onclick={probarPaperless}
                                disabled={probandoPaperless || guardando === 'PAPERLESS'}
                            >
                                {probandoPaperless ? 'Probando…' : 'Probar conexión'}
                            </button>
                            <button
                                class="btn-primario min-h-11 w-full px-5 py-2 text-sm sm:w-auto"
                                type="button"
                                onclick={() => guardar('PAPERLESS')}
                                disabled={guardando === 'PAPERLESS'}
                            >
                                {guardando === 'PAPERLESS' ? 'Guardando…' : 'Guardar cambios'}
                            </button>
                        </div>
                    </div>
                </div>
            </div>
        {:else if pestanaActiva === 'netbird'}
            <div
                id="panel-netbird"
                role="tabpanel"
                aria-labelledby="tab-netbird"
                class="tarjeta overflow-hidden"
            >
                <div
                    class="flex flex-col gap-4 border-b border-slate-100 px-6 py-6 sm:flex-row sm:items-start sm:justify-between sm:px-8"
                >
                    <div class="max-w-2xl">
                        <p
                            class="text-xs font-semibold uppercase tracking-[0.14em] text-institucional-600"
                        >
                            Integración
                        </p>
                        <h3 class="mt-2 text-lg font-semibold text-slate-900">
                            NetBird (proxy de salida)
                        </h3>
                        <p class="mt-2 text-sm leading-6 text-slate-600">
                            Si el servidor ya está conectado a NetBird mediante un proxy SOCKS5 o
                            HTTP, configúrelo aquí para que la API envíe por ese proxy las
                            conexiones a Paperless-ngx y a la API de consulta de expedientes. Esta
                            pantalla no instala ni administra el cliente NetBird.
                        </p>
                    </div>
                    <span
                        class="insignia w-fit shrink-0 border px-3 py-1 {activoNetbird
                            ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
                            : 'border-slate-200 bg-slate-100 text-slate-700'}"
                    >
                        {activoNetbird ? 'Activa' : 'Inactiva'}
                    </span>
                </div>

                <div class="space-y-6 px-6 py-6 sm:px-8 sm:py-8">
                    <div class="grid gap-4 md:grid-cols-2">
                        <label class="block text-sm md:col-span-2">
                            <span class="mb-2 block font-medium text-slate-800">
                                URL del proxy NetBird
                            </span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4 font-mono text-sm"
                                type="text"
                                bind:value={urlNetbird}
                                placeholder="socks5h://netbird:1080"
                            />
                            <span class="mt-2 block text-xs leading-5 text-slate-600">
                                Esquemas permitidos:
                                <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                    >socks5</code
                                >,
                                <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                    >socks5h</code
                                >,
                                <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                    >http</code
                                >
                                y
                                <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                    >https</code
                                >; incluya host y puerto. No escriba usuario ni contraseña en la URL.
                            </span>
                        </label>

                        <label
                            class="flex cursor-pointer items-start gap-3 rounded-xl border border-slate-200 bg-slate-50 p-4 transition hover:border-slate-300 hover:bg-slate-100/60 md:col-span-2"
                        >
                            <input
                                class="mt-0.5 h-4 w-4 rounded border-slate-400 accent-institucional-600"
                                type="checkbox"
                                bind:checked={activoNetbird}
                            />
                            <span>
                                <span class="block text-sm font-medium text-slate-800">
                                    Integración activa
                                </span>
                                <span class="mt-1 block text-xs leading-5 text-slate-600">
                                    Enruta por este proxy las conexiones de la API hacia servicios
                                    privados. Microsoft To Do no usa este proxy.
                                </span>
                            </span>
                        </label>
                    </div>

                    <div
                        class="rounded-xl border border-institucional-100 bg-institucional-50 p-4 sm:p-5"
                    >
                        <p class="text-sm font-semibold text-institucional-900">
                            Cómo funciona la prueba
                        </p>
                        <p class="mt-1 text-xs leading-5 text-institucional-900">
                            Probar conexión guarda primero estos datos y verifica, a través del
                            proxy, que la API alcanza la URL base configurada de Paperless-ngx.
                        </p>
                    </div>

                    <div
                        class="flex flex-col gap-3 border-t border-slate-100 pt-6 sm:flex-row sm:items-center sm:justify-end"
                    >
                        <button
                            class="btn-secundario min-h-11 w-full px-4 py-2 text-sm sm:w-auto"
                            type="button"
                            onclick={probarNetbird}
                            disabled={probandoNetbird || guardando === 'NETBIRD'}
                        >
                            {probandoNetbird ? 'Probando…' : 'Probar conexión'}
                        </button>
                        <button
                            class="btn-primario min-h-11 w-full px-5 py-2 text-sm sm:w-auto"
                            type="button"
                            onclick={guardarNetbirdConfig}
                            disabled={guardando === 'NETBIRD'}
                        >
                            {guardando === 'NETBIRD' ? 'Guardando…' : 'Guardar cambios'}
                        </button>
                    </div>
                </div>
            </div>
        {:else if pestanaActiva === 'fud'}
            <div
                id="panel-fud"
                role="tabpanel"
                aria-labelledby="tab-fud"
                class="tarjeta overflow-hidden"
            >
                <div
                    class="flex flex-col gap-4 border-b border-slate-100 px-6 py-6 sm:flex-row sm:items-start sm:justify-between sm:px-8"
                >
                    <div class="max-w-2xl">
                        <p
                            class="text-xs font-semibold uppercase tracking-[0.14em] text-institucional-600"
                        >
                            Integración
                        </p>
                        <h3 class="mt-2 text-lg font-semibold text-slate-900">
                            Base de datos FUD (PostgreSQL)
                        </h3>
                        <p class="mt-2 text-sm leading-6 text-slate-600">
                            Conexión secundaria a la base PostgreSQL que contiene las tablas
                            existentes del módulo FUD (fuds, designaciones, asesores y documentos).
                            La contraseña se guarda en el servidor y no se vuelve a mostrar.
                        </p>
                    </div>
                    <span
                        class="insignia w-fit shrink-0 border px-3 py-1 {fudConectado
                            ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
                            : 'border-slate-200 bg-slate-100 text-slate-700'}"
                    >
                        {fudConectado ? 'Conectada' : 'Sin conexión'}
                    </span>
                </div>

                <div class="space-y-6 px-6 py-6 sm:px-8 sm:py-8">
                    {#if fudError}
                        <p
                            class="rounded-lg border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800"
                            role="alert"
                        >
                            {fudError}
                        </p>
                    {/if}
                    {#if fudMensaje}
                        <p
                            class="rounded-lg border border-emerald-200 bg-emerald-50 px-4 py-3 text-sm text-emerald-800"
                            role="status"
                        >
                            {fudMensaje}
                        </p>
                    {/if}

                    <div class="grid gap-4 md:grid-cols-2">
                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">Host</span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="text"
                                bind:value={fudHost}
                                placeholder="localhost"
                                autocomplete="off"
                            />
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">Puerto</span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="number"
                                min="1"
                                max="65535"
                                bind:value={fudPort}
                            />
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">Base de datos</span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="text"
                                bind:value={fudDatabase}
                                placeholder="postgres"
                                autocomplete="off"
                            />
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">Usuario</span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="text"
                                bind:value={fudUsuario}
                                placeholder="postgres"
                                autocomplete="off"
                            />
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">Contraseña</span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="password"
                                autocomplete="new-password"
                                bind:value={fudPassword}
                                placeholder={fudPasswordConfigurado
                                    ? 'Contraseña configurada; déjela vacía para conservarla'
                                    : 'Sin contraseña (déjela vacía si no aplica)'}
                            />
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">Modo SSL</span>
                            <select class="campo min-h-11 border-slate-300 px-4" bind:value={fudSslMode}>
                                <option value="prefer">prefer</option>
                                <option value="disable">disable</option>
                                <option value="require">require</option>
                                <option value="verify-ca">verify-ca</option>
                                <option value="verify-full">verify-full</option>
                            </select>
                        </label>

                        <label class="flex items-center gap-2 text-sm text-slate-800 md:col-span-2">
                            <input type="checkbox" bind:checked={fudActivo} />
                            Conexión activa
                        </label>
                    </div>

                    {#if fudPasswordConfigurado}
                        <p class="text-xs leading-5 text-slate-600">
                            Hay una contraseña guardada. Si no la modifica, deje el campo vacío:
                            se conservará la actual.
                        </p>
                    {/if}

                    <div class="space-y-4 border-t border-slate-200 pt-6">
                        <div
                            class="flex flex-col gap-2 sm:flex-row sm:items-start sm:justify-between"
                        >
                            <div class="max-w-2xl">
                                <h4 class="text-sm font-semibold text-slate-900">
                                    RustFS (S3) para documentos
                                </h4>
                                <p class="mt-1 text-xs leading-5 text-slate-600">
                                    Almacenamiento compatible con S3 (RustFS/MinIO) para los
                                    documentos del módulo FUD. La secret key se guarda cifrada en el
                                    equipo y no se vuelve a mostrar.
                                </p>
                            </div>
                            <span
                                class="insignia w-fit shrink-0 border px-3 py-1 {fudS3Activo
                                    ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
                                    : 'border-slate-200 bg-slate-100 text-slate-700'}"
                            >
                                {fudS3Activo ? 'RustFS activo' : 'RustFS inactivo'}
                            </span>
                        </div>

                        <label
                            class="flex cursor-pointer items-start gap-3 rounded-xl border border-slate-200 bg-slate-50 p-4 transition hover:border-slate-300 hover:bg-slate-100/60"
                        >
                            <input
                                class="mt-0.5 h-4 w-4 rounded border-slate-400 accent-institucional-600"
                                type="checkbox"
                                bind:checked={fudS3Activo}
                            />
                            <span>
                                <span class="block text-sm font-medium text-slate-800">
                                    Usar RustFS para documentos
                                </span>
                                <span class="mt-1 block text-xs leading-5 text-slate-600">
                                    Si está activo, los documentos nuevos se guardan en el bucket y
                                    la vista previa puede leer documentos existentes en RustFS.
                                </span>
                            </span>
                        </label>

                        <div class="grid gap-4 md:grid-cols-2">
                            <label class="block text-sm md:col-span-2">
                                <span class="mb-2 block font-medium text-slate-800">
                                    Endpoint S3
                                </span>
                                <input
                                    class="campo min-h-11 border-slate-300 px-4"
                                    type="url"
                                    autocomplete="off"
                                    bind:value={fudS3Endpoint}
                                    placeholder="http://192.168.1.42:9000 o https://rustfs.institucional.mx"
                                />
                                <span class="mt-2 block text-xs leading-5 text-slate-600">
                                    URL http o https del servicio RustFS accesible desde este
                                    equipo.
                                </span>
                            </label>

                            <label class="block text-sm">
                                <span class="mb-2 block font-medium text-slate-800">Bucket</span>
                                <input
                                    class="campo min-h-11 border-slate-300 px-4"
                                    type="text"
                                    autocomplete="off"
                                    bind:value={fudS3Bucket}
                                    placeholder="documentos-fud"
                                />
                            </label>

                            <label class="block text-sm">
                                <span class="mb-2 block font-medium text-slate-800">Región</span>
                                <input
                                    class="campo min-h-11 border-slate-300 px-4"
                                    type="text"
                                    autocomplete="off"
                                    bind:value={fudS3Region}
                                    placeholder="us-east-1"
                                />
                            </label>

                            <label class="block text-sm">
                                <span class="mb-2 block font-medium text-slate-800">
                                    Access key
                                </span>
                                <input
                                    class="campo min-h-11 border-slate-300 px-4 font-mono text-sm"
                                    type="text"
                                    autocomplete="off"
                                    bind:value={fudS3AccessKey}
                                    placeholder="Access key de RustFS"
                                />
                            </label>

                            <label class="block text-sm">
                                <span class="mb-2 flex items-center gap-2 font-medium text-slate-800">
                                    Secret key
                                    {#if fudS3SecretConfigurado}
                                        <span
                                            class="insignia border border-emerald-200 bg-emerald-50 text-emerald-800"
                                            >Configurado</span
                                        >
                                    {/if}
                                </span>
                                <input
                                    class="campo min-h-11 border-slate-300 px-4 font-mono text-sm"
                                    type="password"
                                    autocomplete="off"
                                    bind:value={fudS3SecretKey}
                                    placeholder={fudS3SecretConfigurado
                                        ? 'Secreto configurado; deje vacío para conservarlo'
                                        : 'Secret key de RustFS'}
                                />
                            </label>

                            <label
                                class="flex cursor-pointer items-start gap-3 rounded-xl border border-slate-200 bg-slate-50 p-4 transition hover:border-slate-300 hover:bg-slate-100/60 md:col-span-2"
                            >
                                <input
                                    class="mt-0.5 h-4 w-4 rounded border-slate-400 accent-institucional-600"
                                    type="checkbox"
                                    bind:checked={fudS3PathStyle}
                                />
                                <span>
                                    <span class="block text-sm font-medium text-slate-800">
                                        Usar path-style
                                    </span>
                                    <span class="mt-1 block text-xs leading-5 text-slate-600">
                                        Actívelo para RustFS/MinIO en red local.
                                    </span>
                                </span>
                            </label>
                        </div>

                        <div
                            class="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-center sm:justify-end"
                        >
                            <button
                                class="btn-secundario min-h-11 w-full px-4 py-2 text-sm sm:w-auto"
                                type="button"
                                onclick={probarConfigFudS3}
                                disabled={fudGuardando || fudProbandoS3}
                            >
                                {fudProbandoS3 ? 'Probando RustFS…' : 'Probar RustFS (S3)'}
                            </button>
                        </div>
                    </div>

                    <div
                        class="flex flex-col gap-3 border-t border-slate-100 pt-6 sm:flex-row sm:flex-wrap sm:items-center sm:justify-end"
                    >
                        <button
                            class="btn-secundario min-h-11 w-full px-4 py-2 text-sm sm:w-auto"
                            type="button"
                            onclick={probarConfigFud}
                            disabled={fudGuardando || fudProbando}
                        >
                            {fudProbando ? 'Probando…' : 'Probar conexión'}
                        </button>
                        <button
                            class="btn-primario order-first min-h-11 w-full px-5 py-2 text-sm sm:order-none sm:w-auto"
                            type="button"
                            onclick={guardarConfigFud}
                            disabled={fudGuardando || fudProbando || fudProbandoS3}
                        >
                            {fudGuardando ? 'Guardando…' : 'Guardar cambios'}
                        </button>
                    </div>
                </div>
            </div>
        {:else}
            <div
                id="panel-todo"
                role="tabpanel"
                aria-labelledby="tab-todo"
                class="tarjeta overflow-hidden"
            >
                <div
                    class="flex flex-col gap-4 border-b border-slate-100 px-6 py-6 sm:flex-row sm:items-start sm:justify-between sm:px-8"
                >
                    <div class="max-w-2xl">
                        <p
                            class="text-xs font-semibold uppercase tracking-[0.14em] text-institucional-600"
                        >
                            Integración
                        </p>
                        <h3 class="mt-2 text-lg font-semibold text-slate-900">Microsoft To Do</h3>
                        <p class="mt-2 text-sm leading-6 text-slate-600">
                            Cada documento creado se sincroniza como una tarea con su título,
                            descripción y archivo adjunto. Requiere una aplicación registrada en
                            Microsoft Entra ID con permiso delegado
                            <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                >Tasks.ReadWrite</code
                            >.
                        </p>
                    </div>
                    <span
                        class="insignia w-fit shrink-0 border px-3 py-1 {todoConectado
                            ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
                            : todoActivo
                              ? 'border-amber-200 bg-amber-50 text-amber-800'
                              : 'border-slate-200 bg-slate-100 text-slate-700'}"
                    >
                        {todoConectado
                            ? 'Conectado'
                            : todoActivo
                              ? 'Pendiente de cuenta'
                              : 'Sin conectar'}
                    </span>
                </div>

                <div class="space-y-6 px-6 py-6 sm:px-8 sm:py-8">
                    <div class="rounded-xl border border-institucional-100 bg-institucional-50 p-4 sm:p-5">
                        <p class="text-sm font-semibold text-institucional-900">
                            Antes de conectar revise su registro en Microsoft Entra ID:
                        </p>
                        <ul class="mt-2 list-disc space-y-1 pl-5 text-xs leading-5 text-institucional-900">
                            <li>
                                Autenticación → Permitir flujos de cliente público (Allow public
                                client flows): Sí.
                            </li>
                            <li>
                                Permisos de API → Microsoft Graph → Permisos delegados:
                                <code class="rounded bg-white/70 px-1 py-0.5"
                                    >Tasks.ReadWrite</code
                                >,
                                <code class="rounded bg-white/70 px-1 py-0.5">User.Read</code> y
                                <code class="rounded bg-white/70 px-1 py-0.5">offline_access</code>.
                            </li>
                            <li>
                                Si la institución lo requiere, solicite consentimiento de
                                administrador para esos permisos.
                            </li>
                            <li>
                                Después use <strong>Conectar cuenta</strong> y capture el código en la
                                página de Microsoft.
                            </li>
                        </ul>
                    </div>

                    {#if todoConectado && todoCuenta}
                        <p
                            class="flex flex-wrap items-center gap-2 rounded-xl border border-slate-200 bg-slate-50 px-4 py-3 text-sm text-slate-700"
                        >
                            <span class="font-medium text-slate-800">Cuenta conectada:</span>
                            <strong class="break-all text-slate-900">{todoCuenta}</strong>
                        </p>
                    {/if}

                    <div class="grid gap-4 md:grid-cols-2">
                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">
                                Directorio (tenant)
                            </span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                bind:value={todoTenant}
                                placeholder="common"
                            />
                            <span class="mt-2 block text-xs leading-5 text-slate-600">
                                Use
                                <code class="rounded bg-slate-100 px-1 py-0.5 text-slate-800"
                                    >common</code
                                >
                                o el identificador de su inquilino.
                            </span>
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">
                                ID de aplicación
                            </span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4 font-mono text-sm"
                                bind:value={todoClientId}
                                placeholder="00000000-0000-0000-0000-000000000000"
                            />
                            <span class="mt-2 block text-xs leading-5 text-slate-600">
                                Client ID de la aplicación registrada en Microsoft Entra ID.
                            </span>
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 flex items-center gap-2 font-medium text-slate-800">
                                Secreto del cliente (opcional)
                                {#if todoClientSecretConfigurado}
                                    <span
                                        class="insignia border border-emerald-200 bg-emerald-50 text-emerald-800"
                                        >Configurado</span
                                    >
                                {/if}
                            </span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4"
                                type="password"
                                autocomplete="off"
                                bind:value={todoClientSecret}
                                placeholder={todoClientSecretConfigurado
                                    ? 'Secreto configurado; deje vacío para conservarlo'
                                    : 'No requerido para código de dispositivo'}
                            />
                            <span class="mt-2 block text-xs leading-5 text-slate-600">
                                No es necesario para el flujo de código de dispositivo; déjelo
                                vacío. Si ya había capturado un valor, el flujo de código de
                                dispositivo no lo utiliza.
                            </span>
                        </label>

                        <label class="block text-sm">
                            <span class="mb-2 block font-medium text-slate-800">
                                Lista de tareas
                            </span>
                            <input
                                class="campo min-h-11 border-slate-300 px-4 font-mono text-sm"
                                bind:value={todoListId}
                                placeholder="Vacío = lista predeterminada"
                            />
                            <span class="mt-2 block text-xs leading-5 text-slate-600">
                                ID de la lista de Microsoft To Do; si queda vacío se usa la lista
                                predeterminada.
                            </span>
                        </label>

                        <label
                            class="flex cursor-pointer items-start gap-3 rounded-xl border border-slate-200 bg-slate-50 p-4 transition hover:border-slate-300 hover:bg-slate-100/60 md:col-span-2"
                        >
                            <input
                                class="mt-0.5 h-4 w-4 rounded border-slate-400 accent-institucional-600"
                                type="checkbox"
                                bind:checked={todoActivo}
                            />
                            <span>
                                <span class="block text-sm font-medium text-slate-800">
                                    Integración activa
                                </span>
                                <span class="mt-1 block text-xs leading-5 text-slate-600">
                                    Sincroniza automáticamente los documentos con Microsoft To Do.
                                </span>
                            </span>
                        </label>
                    </div>

                    <details class="rounded-xl border border-slate-200 bg-slate-50 p-4">
                        <summary
                            class="cursor-pointer select-none text-sm font-medium text-slate-800"
                        >
                            Opciones avanzadas
                        </summary>
                        <div class="mt-4 grid gap-4 md:grid-cols-2">
                            <label class="block text-sm">
                                <span class="mb-2 block font-medium text-slate-800">
                                    URL de Microsoft Graph
                                </span>
                                <input
                                    class="campo min-h-11 border-slate-300 bg-white px-4"
                                    type="url"
                                    bind:value={todoGraphUrl}
                                    placeholder="https://graph.microsoft.com/v1.0"
                                />
                            </label>
                            <label class="block text-sm">
                                <span class="mb-2 block font-medium text-slate-800">
                                    URL de Microsoft Entra ID
                                </span>
                                <input
                                    class="campo min-h-11 border-slate-300 bg-white px-4"
                                    type="url"
                                    bind:value={todoOauthUrl}
                                    placeholder="https://login.microsoftonline.com"
                                />
                            </label>
                        </div>
                    </details>

                    {#if todoError}
                        <p
                            class="rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm leading-5 text-rose-800"
                            role="alert"
                        >
                            {todoError}
                        </p>
                    {/if}

                    {#if todoDispositivo}
                        <div
                            class="space-y-3 rounded-xl border border-institucional-100 bg-institucional-50 p-5"
                        >
                            <p class="text-sm font-semibold text-institucional-900">
                                Vincular cuenta de Microsoft
                            </p>
                            <p class="text-xs leading-5 text-institucional-900">
                                1. Abra
                                <a
                                    class="font-semibold text-institucional-700 underline decoration-2 underline-offset-2"
                                    href={todoDispositivo.verification_uri}
                                    target="_blank"
                                    rel="noreferrer"
                                    >{todoDispositivo.verification_uri}</a
                                >
                                en su navegador.
                            </p>
                            <p class="text-xs leading-5 text-institucional-900">
                                2. Capture este código cuando Microsoft lo solicite:
                            </p>
                            <p
                                class="inline-block select-all rounded-lg border border-institucional-100 bg-white px-4 py-3 font-mono text-3xl font-semibold tracking-[0.25em] text-institucional-700"
                                aria-label="Código de vinculación"
                            >
                                {todoDispositivo.user_code}
                            </p>
                            {#if todoEstadoDispositivo}
                                <p class="text-xs leading-5 text-institucional-900" role="status">
                                    {todoEstadoDispositivo}
                                </p>
                            {/if}
                            {#if todoEsperando}
                                <p
                                    class="flex items-center gap-2 text-xs font-medium text-institucional-700"
                                >
                                    <span
                                        class="h-3 w-3 animate-spin rounded-full border-2 border-institucional-500 border-t-transparent"
                                        aria-hidden="true"
                                    ></span>
                                    Esperando autorización en Microsoft…
                                </p>
                            {/if}
                        </div>
                    {:else if todoEstadoDispositivo}
                        <p
                            class="rounded-xl border border-slate-200 bg-slate-50 px-4 py-3 text-xs leading-5 text-slate-700"
                            role="status"
                        >
                            {todoEstadoDispositivo}
                        </p>
                    {/if}

                    {#if todoListas.length > 0}
                        <div class="rounded-xl border border-slate-200 bg-white p-4 sm:p-5">
                            <p
                                class="text-xs font-semibold uppercase tracking-[0.14em] text-slate-600"
                            >
                                Listas encontradas
                            </p>
                            <ul class="mt-3 space-y-2">
                                {#each todoListas as lista}
                                    <li
                                        class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-slate-100 bg-slate-50 px-4 py-3 text-sm"
                                    >
                                        <span class="min-w-0">
                                            <span class="font-medium text-slate-900">
                                                {lista.nombre}
                                            </span>
                                            {#if lista.predeterminada}
                                                <span
                                                    class="insignia ml-2 border border-slate-300 bg-white text-slate-700"
                                                >
                                                    Predeterminada
                                                </span>
                                            {/if}
                                            <span
                                                class="mt-1 block break-all font-mono text-[11px] text-slate-600"
                                                >{lista.id}</span
                                            >
                                        </span>
                                        <button
                                            class="btn-secundario min-h-9 shrink-0 px-3 py-1.5 text-xs"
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

                    <div
                        class="flex flex-col gap-3 border-t border-slate-100 pt-6 sm:flex-row sm:flex-wrap sm:items-center sm:justify-end"
                    >
                        {#if todoConectado || todoDispositivo}
                            <button
                                class="btn-peligro min-h-11 w-full px-4 py-2 text-sm sm:order-first sm:mr-auto sm:w-auto"
                                type="button"
                                onclick={desconectarTodo}
                                disabled={todoDesconectando || todoGuardando || todoIniciando}
                            >
                                {todoDesconectando ? 'Desconectando…' : 'Desconectar'}
                            </button>
                        {/if}
                        <button
                            class="btn-secundario min-h-11 w-full px-4 py-2 text-sm sm:w-auto"
                            type="button"
                            onclick={iniciarDispositivo}
                            disabled={todoGuardando ||
                                todoIniciando ||
                                todoProbando ||
                                todoDesconectando}
                        >
                            {todoIniciando
                                ? 'Generando código…'
                                : todoConectado
                                  ? 'Reconectar cuenta'
                                  : 'Conectar cuenta'}
                        </button>
                        <button
                            class="btn-secundario min-h-11 w-full px-4 py-2 text-sm sm:w-auto"
                            type="button"
                            onclick={probarTodo}
                            disabled={todoGuardando ||
                                todoIniciando ||
                                todoProbando ||
                                todoDesconectando}
                        >
                            {todoProbando ? 'Probando…' : 'Probar conexión'}
                        </button>
                        <button
                            class="btn-primario order-first min-h-11 w-full px-5 py-2 text-sm sm:order-none sm:w-auto"
                            type="button"
                            onclick={guardarMicrosoftTodo}
                            disabled={todoGuardando ||
                                todoIniciando ||
                                todoProbando ||
                                todoDesconectando}
                        >
                            {todoGuardando ? 'Guardando…' : 'Guardar cambios'}
                        </button>
                    </div>
                </div>
            </div>
        {/if}
    {/if}
</div>
