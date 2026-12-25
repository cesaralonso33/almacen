<script lang="ts">
    import type { HTMLButtonAttributes } from 'svelte/elements';
    import type { Snippet } from 'svelte';
    import { cn } from '$lib/utils.js';

    interface Props extends HTMLButtonAttributes {
        children?: Snippet;
    }

    let { class: className, children, ...restProps }: Props = $props();
</script>

<button
    type="button"
    data-slot="sidebar-menu-action"
    data-sidebar="menu-action"
    class={cn(
        'text-sidebar-foreground ring-sidebar-ring hover:bg-sidebar-accent hover:text-sidebar-accent-foreground absolute right-1 top-1.5 flex aspect-square w-5 items-center justify-center rounded-md p-0 outline-none transition-transform focus-visible:ring-2 [&>svg]:h-4 [&>svg]:w-4 [&>svg]:shrink-0 group-data-[collapsible=icon]:hidden',
        className
    )}
    {...restProps}
>
    {@render children?.()}
</button>
