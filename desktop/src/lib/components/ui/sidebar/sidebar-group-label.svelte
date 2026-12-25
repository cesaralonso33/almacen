<script lang="ts">
    import type { HTMLAttributes } from 'svelte/elements';
    import type { Snippet } from 'svelte';
    import { cn } from '$lib/utils.js';

    interface Props extends HTMLAttributes<HTMLDivElement> {
        children?: Snippet;
    }

    let { class: className, children, ...restProps }: Props = $props();
</script>

<div
    data-slot="sidebar-group-label"
    data-sidebar="group-label"
    class={cn(
        'text-sidebar-foreground/70 ring-sidebar-ring flex h-8 shrink-0 items-center rounded-md px-2 text-[10px] font-semibold uppercase tracking-[0.16em] outline-none transition-[margin,opacity] duration-200 ease-linear focus-visible:ring-2 group-data-[collapsible=icon]:hidden',
        className
    )}
    {...restProps}
>
    {@render children?.()}
</div>
