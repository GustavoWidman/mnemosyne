<script lang="ts">
	import { facets } from '#lib/data/search.ts';
	import type { Desk } from '#lib/desk.svelte.ts';
	import { count } from '#lib/ui/text.ts';

	/** Who wrote and about what, each a search away. */
	let { desk }: { desk: Desk } = $props();

	const groups = $derived(
		Object.entries(facets(desk.bank!)).filter(([, names]) => names.length > 0)
	);
</script>

{#each groups as [group, names] (group)}
	<h2>{group}</h2>
	<ol>
		{#each names as { name, term, count: n } (term)}
			<li>
				<!-- the field keeps the keyboard, for more words -->
				<button onpointerdown={(event) => event.preventDefault()} onclick={() => desk.filter(term)}>
					{name} <small>{count(n)}</small>
				</button>
			</li>
		{/each}
	</ol>
{/each}

<style>
	h2 {
		padding: 10px 8px 2px;
		font-size: 13px;
		font-weight: 500;
		color: var(--soft);
	}
	ol {
		display: flex;
		flex-wrap: wrap;
	}
	button {
		height: 30px;
		padding: 0 8px;
		border-radius: 6px;
		font-weight: 500;
	}
	small {
		font: 500 11px var(--mono);
		color: var(--soft);
	}
	@media (hover: hover) {
		button:hover {
			background: var(--press);
		}
	}
	@media (pointer: coarse) {
		button {
			height: 44px;
			font-size: 16px;
		}
	}
</style>
