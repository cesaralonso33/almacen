<script lang="ts" generics="TData extends RowData">
    import { createTable, FlexRender, type ColumnDef, type RowData } from '@tanstack/svelte-table';
    import * as Table from '$lib/components/ui/table/index.js';
    import { buttonVariants } from '$lib/components/ui/button/index.js';
    import { untrack, type Snippet } from 'svelte';
    import { cn } from '$lib/utils.js';
    import { POR_PAGINA } from '$lib/paginacion';
    import { dataTableFeatures, type DataTableFeatures } from './features.js';

    interface Props {
        data: TData[];
        columns: ColumnDef<DataTableFeatures, TData>[];
        vacio?: string;
        paginar?: boolean;
        tamanoPagina?: number;
        filtroColumna?: string;
        filtroPlaceholder?: string;
        mostrarColumnas?: boolean;
        ordenar?: boolean;
        onRowClick?: (fila: TData) => void;
        filaClase?: (fila: TData) => string;
        celda?: Snippet<[any]>;
        clase?: string;
        claseTabla?: string;
    }

    let {
        data,
        columns,
        vacio = 'Sin resultados',
        paginar = true,
        tamanoPagina = POR_PAGINA,
        filtroColumna,
        filtroPlaceholder = 'Buscar…',
        mostrarColumnas = false,
        ordenar = true,
        onRowClick,
        filaClase,
        celda,
        clase = '',
        claseTabla = ''
    }: Props = $props();

    const table = createTable({
        features: dataTableFeatures,
        enableSorting: untrack(() => ordenar),
        get data() {
            return data;
        },
        get columns() {
            return columns;
        },
        initialState: {
            pagination: {
                pageIndex: 0,
                pageSize: untrack(() => (paginar ? tamanoPagina : 100000))
            }
        }
    });

    const estadoPaginacion = $derived(table.atoms.pagination.get());
    const columnaFiltro = $derived(filtroColumna ? table.getColumn(filtroColumna) : undefined);
    const valorFiltro = $derived((columnaFiltro?.getFilterValue() as string | undefined) ?? '');
</script>

<div class={cn('space-y-3', clase)}>
    {#if filtroColumna || mostrarColumnas}
        <div class="flex flex-wrap items-center gap-2">
            {#if filtroColumna}
                <input
                    class="border-input placeholder:text-muted-foreground focus-visible:ring-ring flex h-9 w-full max-w-xs rounded-md border bg-background px-3 py-1 text-sm shadow-sm transition-colors focus-visible:outline-none focus-visible:ring-1"
                    type="search"
                    placeholder={filtroPlaceholder}
                    aria-label={filtroPlaceholder}
                    value={valorFiltro}
                    oninput={(evento) => {
                        const control = evento.currentTarget as HTMLInputElement | null;
                        if (control) table.getColumn(filtroColumna)?.setFilterValue(control.value);
                    }}
                />
            {/if}
            {#if mostrarColumnas}
                <details class="relative ml-auto">
                    <summary
                        class={cn(
                            buttonVariants({ variant: 'outline', size: 'sm' }),
                            'cursor-pointer select-none list-none'
                        )}
                    >
                        Columnas
                    </summary>
                    <div class="bg-popover text-popover-foreground absolute right-0 z-30 mt-1 w-48 rounded-md border p-1 shadow-md">
                        {#each table.getAllColumns().filter((columna) => columna.getCanHide()) as columna (columna.id)}
                            <label
                                class="hover:bg-accent flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm"
                            >
                                <input
                                    class="border-input accent-primary h-4 w-4 rounded"
                                    type="checkbox"
                                    checked={columna.getIsVisible()}
                                    onchange={(evento) => {
                                        const control = evento.currentTarget as HTMLInputElement | null;
                                        if (control) columna.toggleVisibility(control.checked);
                                    }}
                                />
                                <span class="truncate">
                                    {typeof columna.columnDef.header === 'string'
                                        ? columna.columnDef.header
                                        : columna.id}
                                </span>
                            </label>
                        {/each}
                    </div>
                </details>
            {/if}
        </div>
    {/if}

    <Table.Root class={cn('min-w-full', claseTabla)}>
        <Table.Header>
            {#each table.getHeaderGroups() as headerGroup (headerGroup.id)}
                <Table.Row class="border-b border-slate-200 hover:bg-transparent">
                    {#each headerGroup.headers as header (header.id)}
                        <Table.Head
                            colspan={header.colSpan}
                            class="sticky top-0 z-10 h-auto bg-slate-50 px-3 py-2 text-left align-middle text-xs font-semibold uppercase tracking-wide text-slate-500"
                        >
                            {#if !header.isPlaceholder}
                                {#if header.column.getCanSort()}
                                    <button
                                        class="inline-flex items-center gap-1 text-left font-semibold uppercase tracking-wide"
                                        type="button"
                                        onclick={(evento) => {
                                            const manejador = header.column.getToggleSortingHandler();
                                            if (manejador) manejador(evento);
                                        }}
                                    >
                                        <FlexRender {header} />
                                        {#if header.column.getIsSorted() === 'asc'}
                                            <span aria-hidden="true">↑</span>
                                        {:else if header.column.getIsSorted() === 'desc'}
                                            <span aria-hidden="true">↓</span>
                                        {/if}
                                    </button>
                                {:else}
                                    <FlexRender {header} />
                                {/if}
                            {/if}
                        </Table.Head>
                    {/each}
                </Table.Row>
            {/each}
        </Table.Header>
        <Table.Body>
            {#if table.getRowModel().rows.length === 0}
                <Table.Row class="border-b-0 hover:bg-transparent">
                    <Table.Cell
                        colspan={table.getAllLeafColumns().length}
                        class="h-24 px-3 py-6 text-center text-slate-400"
                    >
                        {vacio}
                    </Table.Cell>
                </Table.Row>
            {:else}
                {#each table.getRowModel().rows as row (row.id)}
                    <Table.Row
                        data-state={row.getIsSelected() && 'selected'}
                        class={cn(
                            'border-b-0 hover:bg-slate-50/70',
                            onRowClick && 'cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
                            filaClase?.(row.original)
                        )}
                        role={onRowClick ? 'button' : undefined}
                        tabindex={onRowClick ? 0 : undefined}
                        onclick={onRowClick ? () => onRowClick(row.original) : undefined}
                        onkeydown={onRowClick
                            ? (evento) => {
                                  if (evento.key === 'Enter' || evento.key === ' ') {
                                      evento.preventDefault();
                                      onRowClick(row.original);
                                  }
                              }
                            : undefined}
                    >
                        {#each row.getVisibleCells() as cell (cell.id)}
                            <Table.Cell class="border-t border-slate-100 px-3 py-2 align-middle">
                                {#if celda}
                                    {@render celda(cell)}
                                {:else}
                                    <FlexRender {cell} />
                                {/if}
                            </Table.Cell>
                        {/each}
                    </Table.Row>
                {/each}
            {/if}
        </Table.Body>
    </Table.Root>

    {#if paginar && table.getPageCount() > 1}
        <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-slate-500">
            <span>
                {table.getRowCount()} registros · página {estadoPaginacion.pageIndex + 1} de
                {table.getPageCount()}
            </span>
            <div class="flex items-center gap-1">
                <button
                    class={cn(buttonVariants({ variant: 'outline', size: 'sm' }), 'h-8 px-3 text-xs')}
                    type="button"
                    disabled={!table.getCanPreviousPage()}
                    onclick={() => table.previousPage()}
                >
                    Anterior
                </button>
                <button
                    class={cn(buttonVariants({ variant: 'outline', size: 'sm' }), 'h-8 px-3 text-xs')}
                    type="button"
                    disabled={!table.getCanNextPage()}
                    onclick={() => table.nextPage()}
                >
                    Siguiente
                </button>
            </div>
        </div>
    {/if}
</div>
