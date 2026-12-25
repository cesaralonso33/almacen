<script lang="ts">
    import type { HTMLAttributes } from 'svelte/elements';
    import type { Snippet } from 'svelte';
    import { cn } from '$lib/utils.js';
    import { useSidebar } from './context.svelte.js';

    interface Props extends HTMLAttributes<HTMLDivElement> {
        ref?: HTMLDivElement | null;
        side?: 'left' | 'right';
        variant?: 'sidebar' | 'floating' | 'inset';
        collapsible?: 'offcanvas' | 'icon' | 'none';
        children?: Snippet;
    }

    let {
        ref = $bindable(null),
        side = 'left',
        variant = 'sidebar',
        collapsible = 'offcanvas',
        class: className,
        children,
        ...restProps
    }: Props = $props();

    const sidebar = useSidebar();

    function cerrarConEscape(evento: KeyboardEvent) {
        if (evento.key === 'Escape' && sidebar.isMobile && sidebar.openMobile) {
            sidebar.setOpenMobile(false);
        }
    }
</script>

<svelte:window onkeydown={cerrarConEscape} />

{#if collapsible === 'none'}
    <div
        bind:this={ref}
        data-slot="sidebar"
        data-side="left"
        class={cn(
            'bg-institucional-900 text-sidebar-foreground flex h-full w-60 flex-col',
            className
        )}
        {...restProps}
    >
        {@render children?.()}
    </div>
{:else if sidebar.isMobile}
    {#if sidebar.openMobile}
        <button
            class="fixed inset-0 z-40 bg-slate-900/60 backdrop-blur-[1px] md:hidden"
            type="button"
            aria-label="Cerrar menú lateral"
            onclick={() => sidebar.setOpenMobile(false)}
        ></button>
        <div
            bind:this={ref}
            data-slot="sidebar"
            data-sidebar="sidebar"
            data-mobile="true"
            data-collapsible=""
            data-state="expanded"
            data-side={side}
            class={cn(
                'group bg-institucional-900 text-sidebar-foreground fixed inset-y-0 z-50 flex w-72 max-w-[85vw] flex-col shadow-2xl md:hidden',
                side === 'left'
                    ? 'left-0 border-r border-sidebar-border'
                    : 'right-0 border-l border-sidebar-border',
                className
            )}
            {...restProps}
        >
            <div class="bg-sidebar flex h-full w-full flex-col">
                {@render children?.()}
            </div>
        </div>
    {/if}
{:else}
    <div
        bind:this={ref}
        class="group peer hidden text-sidebar-foreground md:block"
        data-state={sidebar.state}
        data-collapsible={sidebar.state === 'collapsed' ? collapsible : ''}
        data-variant={variant}
        data-side={side}
        data-slot="sidebar"
    >
        <div
            data-slot="sidebar-gap"
            class={cn(
                'relative w-60 bg-transparent transition-[width] duration-200 ease-linear',
                collapsible === 'offcanvas' && 'group-data-[collapsible=offcanvas]:w-0',
                collapsible === 'icon' && 'group-data-[collapsible=icon]:w-[72px]',
                (variant === 'floating' || variant === 'inset') &&
                    'group-data-[collapsible=icon]:w-[80px]'
            )}
        ></div>
        <div
            data-slot="sidebar-container"
            class={cn(
                'bg-institucional-900 fixed inset-y-0 z-40 hidden h-svh w-60 transition-[left,right,width] duration-200 ease-linear md:flex',
                side === 'left' ? 'left-0' : 'right-0',
                collapsible === 'offcanvas' &&
                    (side === 'left'
                        ? 'group-data-[collapsible=offcanvas]:-left-60'
                        : 'group-data-[collapsible=offcanvas]:-right-60'),
                collapsible === 'icon' && 'group-data-[collapsible=icon]:w-[72px]',
                side === 'left'
                    ? 'border-r border-sidebar-border'
                    : 'border-l border-sidebar-border',
                (variant === 'floating' || variant === 'inset') &&
                    'p-2 group-data-[collapsible=icon]:w-[80px]',
                className
            )}
            {...restProps}
        >
            <div
                data-sidebar="sidebar"
                data-slot="sidebar-inner"
                class="bg-sidebar flex h-full w-full flex-col group-data-[variant=floating]:rounded-lg group-data-[variant=floating]:border group-data-[variant=floating]:border-sidebar-border group-data-[variant=floating]:shadow-sm"
            >
                {@render children?.()}
            </div>
        </div>
    </div>
{/if}
