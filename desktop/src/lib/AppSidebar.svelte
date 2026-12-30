<script lang="ts">
    import * as Sidebar from '$lib/components/ui/sidebar/index.js';
    import { Button } from '$lib/components/ui/button/index.js';
    import { app } from './estado.svelte';
    import Icono from './Icono.svelte';
    import BotonIcono from './BotonIcono.svelte';
    import { items, grupos } from './navegacion.js';

    interface Props {
        onCambiarPassword: () => void;
        onCerrarSesion: () => void;
    }

    let { onCambiarPassword, onCerrarSesion }: Props = $props();
    const sidebar = Sidebar.useSidebar();

    const inicialesUsuario = $derived(
        (app.usuario?.nombre ?? '')
            .split(/\s+/)
            .filter(Boolean)
            .slice(0, 2)
            .map((parte) => parte[0]?.toUpperCase() ?? '')
            .join('') || 'US'
    );

    function navegar(id: string) {
        app.panel = id;
        if (sidebar.isMobile) sidebar.setOpenMobile(false);
    }
</script>

<Sidebar.Root collapsible="icon" class="border-sidebar-border">
    <Sidebar.Header class="px-3 py-4">
        <div class="flex min-w-0 items-center gap-3 group-data-[collapsible=icon]:justify-center">
            <span
                class="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-white/10 text-xs font-bold tracking-wide text-white"
                aria-hidden="true">CC</span
            >
            <div class="min-w-0 group-data-[collapsible=icon]:hidden">
                <p
                    class="text-[10px] font-semibold uppercase tracking-[0.2em] text-institucional-100/70"
                >
                    Institución
                </p>
                <h1 class="mt-0.5 truncate text-xs font-semibold tracking-wide text-white">
                    CONTROL CradSystem
                </h1>
            </div>
            {#if sidebar.isMobile}
                <div class="ml-auto">
                    <BotonIcono
                        nombre="cerrar"
                        etiqueta="Cerrar menú lateral"
                        extra="text-slate-300 hover:bg-white/10 hover:text-white"
                        onclick={() => sidebar.setOpenMobile(false)}
                    />
                </div>
            {/if}
        </div>
    </Sidebar.Header>

    <Sidebar.Content class="gap-0 px-1">
        <nav aria-label="Navegación principal" class="flex flex-col gap-0">
            {#each grupos as grupo}
                {@const visibles = items.filter(
                    (item) =>
                        item.grupo === grupo &&
                        (!app.esSoloAdministrativo() || item.id === 'darfes') &&
                        (!app.esSoloModuloFuds() || item.id === 'fuds') &&
                        (item.id === 'fuds'
                            ? app.puedeVerModuloFuds()
                            : !item.permiso || app.permiso(item.permiso)) &&
                        (item.id !== 'configuracion' || app.esAdministrador())
                )}
                {#if visibles.length > 0}
                    <Sidebar.Group class="py-1.5">
                        <Sidebar.GroupLabel>{grupo}</Sidebar.GroupLabel>
                        <Sidebar.GroupContent>
                            <Sidebar.Menu>
                                {#each visibles as item}
                                    <Sidebar.MenuItem>
                                        <Sidebar.MenuButton
                                            isActive={app.panel === item.id}
                                            tooltipContent={item.etiqueta}
                                            onclick={() => navegar(item.id)}
                                            class="text-slate-300 hover:bg-white/5 hover:text-white data-[active=true]:bg-white/10 data-[active=true]:text-white"
                                        >
                                            <Icono nombre={item.icono} clase="h-4 w-4 shrink-0" />
                                            <span
                                                class="truncate group-data-[collapsible=icon]:hidden"
                                            >
                                                {item.etiqueta}
                                            </span>
                                        </Sidebar.MenuButton>
                                    </Sidebar.MenuItem>
                                {/each}
                            </Sidebar.Menu>
                        </Sidebar.GroupContent>
                    </Sidebar.Group>
                {/if}
            {/each}
        </nav>
    </Sidebar.Content>

    <Sidebar.Footer class="border-t border-sidebar-border px-3 py-3">
        <div class="group-data-[collapsible=icon]:hidden">
            <div class="flex items-center gap-2.5">
                <span
                    class="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/15 text-[11px] font-semibold text-white"
                    aria-hidden="true"
                >
                    {inicialesUsuario}
                </span>
                <div class="min-w-0">
                    <p class="truncate text-xs font-medium text-white">{app.usuario?.nombre}</p>
                    <p class="truncate text-[11px] text-slate-400">
                        {app.usuario?.roles.join(', ') || 'Usuario'}
                    </p>
                </div>
            </div>
            <div class="mt-3 flex flex-wrap gap-1.5">
                <Button
                    variant="ghost"
                    size="sm"
                    class="h-7 px-2 text-xs text-slate-300 hover:bg-white/10 hover:text-white"
                    onclick={onCambiarPassword}
                >
                    Contraseña
                </Button>
                <Button
                    variant="ghost"
                    size="sm"
                    class="h-7 px-2 text-xs text-slate-300 hover:bg-white/10 hover:text-white"
                    onclick={onCerrarSesion}
                >
                    Cerrar sesión
                </Button>
            </div>
        </div>
        <div class="hidden flex-col items-center gap-2 group-data-[collapsible=icon]:flex">
            <BotonIcono
                nombre="candado"
                etiqueta="Cambiar contraseña"
                extra="text-slate-300 hover:bg-white/10 hover:text-white"
                onclick={onCambiarPassword}
            />
            <BotonIcono
                nombre="cerrar"
                etiqueta="Cerrar sesión"
                extra="text-slate-300 hover:bg-white/10 hover:text-white"
                onclick={onCerrarSesion}
            />
        </div>
    </Sidebar.Footer>
</Sidebar.Root>
