<script lang="ts">
    import type { HTMLAttributes } from 'svelte/elements';
    import type { Snippet } from 'svelte';
    import { cn } from '$lib/utils.js';

    interface Props extends HTMLAttributes<HTMLLIElement> {
        children?: Snippet;
    }

    let { class: className, children, ...restProps }: Props = $props();
</script>

<li
    data-slot="sidebar-menu-sub-item"
    data-sidebar="menu-sub-item"
    class={cn('group/menu-sub-item relative', className)}
    {...restProps}
>
    {@render children?.()}
</li>
