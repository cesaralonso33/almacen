<script lang="ts">
    import { invoke } from '@tauri-apps/api/core';
    import { onMount, tick } from 'svelte';
    import { app } from './estado.svelte';
    import {
        Card,
        CardContent,
        CardDescription,
        CardHeader,
        CardTitle
    } from '$lib/components/ui/card/index.js';
    import { Button } from '$lib/components/ui/button/index.js';
    import { Input } from '$lib/components/ui/input/index.js';
    import { Label } from '$lib/components/ui/label/index.js';
    import { Badge } from '$lib/components/ui/badge/index.js';
    import Icono from './Icono.svelte';

    let correo = $state('');
    let password = $state('');
    let servidor = $state('https://129-121-117-177.sslip.io');
    let mostrarServidor = $state(false);
    let error = $state('');

    onMount(async () => {
        try {
            servidor = await invoke<string>('servidor_actual');
        } catch {
            /* se conserva el valor por omisión */
        }
    });

    async function alternarServidor() {
        mostrarServidor = !mostrarServidor;
        if (mostrarServidor) {
            await tick();
            document.getElementById('campo-servidor')?.focus();
        }
    }

    async function entrar(evento: SubmitEvent) {
        evento.preventDefault();
        error = '';
        if (!servidor.trim()) {
            error = 'La dirección del servidor no puede estar vacía.';
            mostrarServidor = true;
            return;
        }
        try {
            await invoke('configurar_servidor', { url: servidor });
            await app.iniciarSesion(correo.trim(), password);
        } catch (e) {
            error = String(e);
        }
    }
</script>

<main
    class="relative flex min-h-screen items-center justify-center overflow-hidden bg-slate-950 p-4 sm:p-6"
>
    <div
        class="pointer-events-none absolute inset-0 bg-[radial-gradient(circle_at_20%_20%,rgba(30,64,175,0.45),transparent_45%),radial-gradient(circle_at_80%_80%,rgba(15,118,110,0.35),transparent_45%)]"
        aria-hidden="true"
    ></div>

    <Card class="relative w-full max-w-md border-white/15 bg-white/95 shadow-2xl backdrop-blur">
        <CardHeader class="space-y-3 pb-4">
            <div class="flex items-center justify-between gap-3">
                <span
                    class="flex h-11 w-11 items-center justify-center rounded-xl bg-primary text-sm font-bold tracking-wide text-primary-foreground shadow-md"
                    aria-hidden="true">CC</span
                >
                <Badge variant="secondary" class="uppercase tracking-widest">Institución</Badge>
            </div>
            <div class="space-y-1.5">
                <CardTitle class="text-xl">CONTROL CradSystem</CardTitle>
                <CardDescription>
                    Expedientes jurídicos · acceso con credenciales institucionales
                </CardDescription>
            </div>
        </CardHeader>

        <CardContent>
            <form class="space-y-4" onsubmit={entrar}>
                {#if mostrarServidor}
                    <div class="space-y-2">
                        <Label for="campo-servidor">Servidor</Label>
                        <Input
                            id="campo-servidor"
                            type="url"
                            bind:value={servidor}
                            placeholder="https://129-121-117-177.sslip.io"
                            required
                        />
                        {#if servidor.startsWith('http://')}
                            <p
                                class="rounded-lg border border-amber-200 bg-amber-50 px-3 py-2 text-xs text-amber-800"
                                role="alert"
                            >
                                Conexión sin cifrado: el tráfico viaja en claro. Use esta dirección
                                solo en una red cerrada o VPN institucional.
                            </p>
                        {/if}
                    </div>
                {/if}

                <div class="space-y-2">
                    <Label for="campo-correo">Correo</Label>
                    <Input
                        id="campo-correo"
                        type="email"
                        autocomplete="username"
                        bind:value={correo}
                        placeholder="usuario@institucion.mx"
                        required
                    />
                </div>

                <div class="space-y-2">
                    <Label for="campo-password">Contraseña</Label>
                    <Input
                        id="campo-password"
                        type="password"
                        autocomplete="current-password"
                        bind:value={password}
                        required
                    />
                </div>

                {#if error}
                    <p
                        class="flex items-start gap-2 rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-sm text-rose-700"
                        role="alert"
                    >
                        <Icono nombre="alerta" clase="mt-0.5 h-4 w-4 shrink-0" />
                        <span>{error}</span>
                    </p>
                {/if}

                <Button type="submit" class="h-10 w-full" disabled={app.ocupado}>
                    {#if app.ocupado}
                        <Icono nombre="sincronizar" clase="h-4 w-4 animate-spin" />
                    {:else}
                        <Icono nombre="candado" clase="h-4 w-4" />
                    {/if}
                    {app.ocupado ? 'Verificando…' : 'Iniciar sesión'}
                </Button>
            </form>

            <p class="mt-5 border-t border-slate-200 pt-4 text-xs text-slate-500">
                Equipo de demostración: solicitante@demo.mx · almacen@demo.mx · admin@demo.mx
            </p>
        </CardContent>
    </Card>

    <button
        class="fixed bottom-4 right-4 rounded-full border border-white/25 bg-white/10 p-2.5 text-white/80 shadow-lg backdrop-blur transition hover:bg-white/20 hover:text-white focus:outline-none focus-visible:ring-2 focus-visible:ring-white/70"
        type="button"
        onclick={alternarServidor}
        aria-controls="campo-servidor"
        aria-expanded={mostrarServidor}
        aria-label={mostrarServidor
            ? 'Ocultar configuración del servidor'
            : 'Mostrar configuración del servidor'}
        title={mostrarServidor ? 'Ocultar servidor' : 'Configurar servidor'}
    >
        <Icono nombre="ajustes" clase="h-5 w-5" />
    </button>
</main>
