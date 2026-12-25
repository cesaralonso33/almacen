<script lang="ts">
    import { api } from './api';
    import { app } from './estado.svelte';
    import Modal from './Modal.svelte';
    import { Button } from '$lib/components/ui/button/index.js';
    import { Input } from '$lib/components/ui/input/index.js';
    import { Label } from '$lib/components/ui/label/index.js';
    import Icono from './Icono.svelte';

    let { oncerrar }: { oncerrar: () => void } = $props();

    let actual = $state('');
    let nueva = $state('');
    let confirmar = $state('');
    let error = $state('');
    let ocupado = $state(false);

    async function guardar(evento: SubmitEvent) {
        evento.preventDefault();
        error = '';

        if (nueva.length < 12) {
            error = 'La nueva contraseña debe tener al menos 12 caracteres';
            return;
        }
        if (nueva !== confirmar) {
            error = 'La confirmación no coincide';
            return;
        }
        if (nueva === actual) {
            error = 'La nueva contraseña debe ser distinta de la actual';
            return;
        }

        ocupado = true;
        try {
            await api('POST', '/api/v1/auth/password', { actual, nueva });
            app.avisar('Contraseña actualizada; inicie sesión de nuevo');
            app.cerrarSesionLocal();
        } catch (e) {
            error = String(e);
            ocupado = false;
        }
    }
</script>

<Modal titulo="Cambiar contraseña" {oncerrar}>
    <form class="space-y-4" onsubmit={guardar}>
        <div class="space-y-2">
            <Label for="password-actual">Contraseña actual</Label>
            <Input
                id="password-actual"
                type="password"
                autocomplete="current-password"
                bind:value={actual}
                required
            />
        </div>

        <div class="space-y-2">
            <Label for="password-nueva">Nueva contraseña</Label>
            <Input
                id="password-nueva"
                type="password"
                autocomplete="new-password"
                bind:value={nueva}
                required
            />
            <p class="text-xs text-muted-foreground">Mínimo 12 caracteres.</p>
        </div>

        <div class="space-y-2">
            <Label for="password-confirmar">Confirmar nueva contraseña</Label>
            <Input
                id="password-confirmar"
                type="password"
                autocomplete="new-password"
                bind:value={confirmar}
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

        <p class="text-xs text-muted-foreground">
            Al cambiar la contraseña se cierran todas tus sesiones, incluida esta.
        </p>

        <Button type="submit" disabled={ocupado}>
            {ocupado ? 'Guardando…' : 'Cambiar contraseña'}
        </Button>
    </form>
</Modal>
