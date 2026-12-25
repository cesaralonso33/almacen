<script lang="ts">
    import type { HTMLAttributes } from 'svelte/elements';
    import type { Snippet } from 'svelte';
    import { cn } from '$lib/utils.js';
    import { Skeleton } from '$lib/components/ui/skeleton/index.js';

    interface Props extends HTMLAttributes<HTMLDivElement> {
        showIcon?: boolean;
        children?: Snippet;
    }

    let {
        class: className,
        showIcon = false,
        children,
        ...restProps
    }: Props = $props();

    const ancho = `${Math.floor(Math.random() * 40) + 50}%`;
</script>

<div
    data-slot="sidebar-menu-skeleton"
    data-sidebar="menu-skeleton"
    class={cn('flex h-8 items-center gap-2 rounded-md px-2', className)}
    {...restProps}
>
    {#if showIcon}
        <Skeleton class="h-4 w-4 rounded-md" data-sidebar="menu-skeleton-icon" />
    {/if}
    <Skeleton class="h-4 flex-1" style={`max-width: ${ancho};`} data-sidebar="menu-skeleton-text" />
    {@render children?.()}
</div>
