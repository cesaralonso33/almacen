<script lang="ts">
    import type { HTMLAttributes } from 'svelte/elements';
    import type { Snippet } from 'svelte';
    import { cn } from '$lib/utils.js';

    interface Props extends HTMLAttributes<HTMLButtonElement> {
        ref?: HTMLButtonElement | null;
        isActive?: boolean;
        variant?: 'default' | 'outline';
        size?: 'default' | 'sm' | 'lg';
        tooltipContent?: string;
        child?: Snippet<[{ props: Record<string, unknown> }]>;
        children?: Snippet;
    }

    let {
        ref = $bindable(null),
        class: className,
        children,
        child,
        variant = 'default',
        size = 'default',
        isActive = false,
        tooltipContent,
        ...restProps
    }: Props = $props();

    const buttonProps = $derived({
        class: cn(
            'peer/menu-button ring-sidebar-ring hover:bg-sidebar-accent hover:text-sidebar-accent-foreground active:bg-sidebar-accent active:text-sidebar-accent-foreground data-[active=true]:bg-sidebar-accent data-[active=true]:text-sidebar-accent-foreground flex w-full items-center gap-2.5 overflow-hidden rounded-md p-2 text-left text-sm font-medium outline-none transition-colors focus-visible:outline-none focus-visible:ring-2 disabled:pointer-events-none disabled:opacity-50 group-data-[collapsible=icon]:mx-auto group-data-[collapsible=icon]:h-9 group-data-[collapsible=icon]:w-9 group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:p-2 [&>span:last-child]:truncate [&>svg]:h-4 [&>svg]:w-4 [&>svg]:shrink-0',
            variant === 'outline' &&
                'bg-background border border-sidebar-border shadow-sm hover:shadow-sm',
            size === 'default' && 'h-9 text-sm',
            size === 'sm' && 'h-8 text-xs',
            size === 'lg' && 'h-12 text-sm',
            className
        ),
        'data-slot': 'sidebar-menu-button',
        'data-sidebar': 'menu-button',
        'data-size': size,
        'data-active': isActive ? 'true' : undefined,
        title: tooltipContent,
        'aria-current': isActive ? ('page' as const) : undefined,
        ...restProps
    });
</script>

{#if child}
    {@render child({ props: buttonProps })}
{:else}
    <button bind:this={ref} {...buttonProps}>
        {@render children?.()}
    </button>
{/if}
