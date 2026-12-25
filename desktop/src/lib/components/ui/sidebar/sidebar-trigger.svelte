<script lang="ts">
    import type { HTMLButtonAttributes } from 'svelte/elements';
    import { buttonVariants } from '$lib/components/ui/button/index.js';
    import { cn } from '$lib/utils.js';
    import Icono from '$lib/Icono.svelte';
    import { useSidebar } from './context.svelte.js';

    interface Props extends HTMLButtonAttributes {
        ref?: HTMLButtonElement | null;
        onclick?: (e: MouseEvent) => void;
    }

    let {
        ref = $bindable(null),
        class: className,
        onclick,
        ...restProps
    }: Props = $props();

    const sidebar = useSidebar();
</script>

<button
    bind:this={ref}
    data-sidebar="trigger"
    data-slot="sidebar-trigger"
    type="button"
    class={cn(buttonVariants({ variant: 'ghost', size: 'icon' }), 'h-8 w-8', className)}
    aria-label="Alternar menú lateral"
    title="Alternar menú lateral (Ctrl+B)"
    onclick={(evento) => {
        onclick?.(evento);
        sidebar.toggle();
    }}
    {...restProps}
>
    <Icono nombre="menu" clase="h-4 w-4" />
    <span class="sr-only">Alternar menú lateral</span>
</button>
