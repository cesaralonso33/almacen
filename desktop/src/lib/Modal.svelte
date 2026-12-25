<script lang="ts">
    import * as Dialog from '$lib/components/ui/dialog/index.js';
    import { cn } from '$lib/utils.js';
    import BotonIcono from './BotonIcono.svelte';

    interface Props {
        titulo: string;
        oncerrar: () => void;
        ancho?: number;
        lateral?: boolean;
        cerrarFondo?: boolean;
        children: any;
    }

    let { titulo, oncerrar, ancho, lateral = false, cerrarFondo = true, children }: Props = $props();

    const clasePanel = $derived(
        cn(
            'bg-white fixed z-50 flex flex-col gap-0 overflow-hidden border-0 p-0 shadow-2xl ring-1 ring-slate-900/5',
            lateral
                ? 'left-auto right-0 top-0 h-dvh max-h-dvh translate-x-0 translate-y-0 rounded-none sm:rounded-l-2xl sm:rounded-r-none w-screen max-w-none sm:w-[min(calc(100vw-0.5rem),var(--modal-ancho,80vw))] sm:max-w-[calc(100vw-0.5rem)] md:w-[min(calc(100vw-0.5rem),var(--modal-ancho,80vw))] md:max-w-[calc(100vw-0.5rem)]'
                : 'left-1/2 top-1/2 max-h-[calc(100dvh-1rem)] w-[min(calc(100vw-1rem),var(--modal-ancho,48rem))] max-w-[calc(100vw-1rem)] -translate-x-1/2 -translate-y-1/2 rounded-xl sm:rounded-xl md:w-[min(calc(100vw-1rem),var(--modal-ancho,48rem))] md:max-w-[calc(100vw-1rem)]'
        )
    );

    const estiloPanel = $derived(
        lateral
            ? `--modal-ancho:${ancho ?? 80}vw;`
            : `--modal-ancho:${ancho ? `min(${ancho}vw, 1400px)` : '48rem'};`
    );
</script>

<Dialog.Root
    open={true}
    closeOnEscape={true}
    closeOnOutsideClick={cerrarFondo}
    onOpenChange={(abierto) => {
        if (!abierto) oncerrar();
    }}
>
    <Dialog.Content mostrarCerrar={false} class={clasePanel} style={estiloPanel}>
        <Dialog.Header
            class="flex shrink-0 flex-row items-center justify-between gap-3 space-y-0 border-b border-slate-200 px-4 py-2.5 text-center sm:px-5 sm:text-left"
        >
            <Dialog.Title class="min-w-0 truncate text-sm font-semibold text-slate-700">{titulo}</Dialog.Title>
            <BotonIcono nombre="cerrar" etiqueta="Cerrar" onclick={oncerrar} />
        </Dialog.Header>
        <div class="min-h-0 flex-1 overflow-y-auto p-4 sm:p-5">{@render children?.()}</div>
    </Dialog.Content>
</Dialog.Root>
