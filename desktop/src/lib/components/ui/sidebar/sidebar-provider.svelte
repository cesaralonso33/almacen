<script lang="ts">
    import type { HTMLAttributes } from 'svelte/elements';
    import type { Snippet } from 'svelte';
    import { onMount } from 'svelte';
    import { cn } from '$lib/utils.js';
    import { setSidebar } from './context.svelte.js';
    import { SIDEBAR_WIDTH, SIDEBAR_WIDTH_ICON } from './constants.js';

    interface Props extends HTMLAttributes<HTMLDivElement> {
        ref?: HTMLDivElement | null;
        open?: boolean;
        onOpenChange?: (open: boolean) => void;
        children?: Snippet;
    }

    let {
        ref = $bindable(null),
        open = $bindable(true),
        onOpenChange = () => {},
        class: className,
        style,
        children,
        ...restProps
    }: Props = $props();

    let isMobile = $state(false);

    onMount(() => {
        const consulta = window.matchMedia('(max-width: 767px)');
        const actualizar = () => {
            isMobile = consulta.matches;
        };
        actualizar();
        consulta.addEventListener('change', actualizar);
        return () => consulta.removeEventListener('change', actualizar);
    });

    const sidebar = setSidebar({
        open: () => open,
        setOpen: (value: boolean) => {
            open = value;
            onOpenChange(value);
        },
        isMobile: () => isMobile
    });
</script>

<svelte:window onkeydown={sidebar.handleShortcutKeydown} />

<div
    bind:this={ref}
    data-slot="sidebar-wrapper"
    style={`--sidebar-width: ${SIDEBAR_WIDTH}; --sidebar-width-icon: ${SIDEBAR_WIDTH_ICON}; ${style ?? ''}`}
    class={cn('group/sidebar-wrapper flex min-h-svh w-full', className)}
    {...restProps}
>
    {@render children?.()}
</div>
