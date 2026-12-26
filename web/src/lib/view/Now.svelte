<script lang="ts">
	import type { Snippet } from 'svelte';
	import { name } from '#lib/data/tree.ts';
	import type { Desk } from '#lib/desk.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { label } from '#lib/ui/text.ts';
	import List from './List.svelte';

	/** What an agent reads when it wakes, and the summaries nobody has written yet. */
	let { desk, children }: { desk: Desk; children?: Snippet } = $props();

	const NAMED = 2;
	const missing = $derived(desk.bank!.missing());
</script>

<header>
	<h2>an agent reads this now</h2>
	{@render children?.()}
	<button class="ctl" aria-label="close" onclick={() => desk.toggleNow()}>
		<Icon name="close" size={18} />
	</button>
</header>
{#if missing.length}
	<p>
		no summary yet
		{#each missing.slice(0, NAMED) as span (name(span))}
			<button class="link" onclick={() => desk.pickLine(span)}>{label(span)}</button>
		{/each}
		{#if missing.length > NAMED}+{missing.length - NAMED}{/if}
	</p>
{/if}
<List
	bank={desk.bank!}
	items={desk.wake}
	at={desk.active}
	stairs
	pick={(span) => desk.pickLine(span)}
	peek={(span) => desk.strata?.hover(span)}
/>

<style>
	header {
		flex: none;
		display: flex;
		align-items: center;
		padding: 0 8px 4px 16px;
	}
	h2 {
		flex: 1;
		font-size: 15px;
		font-weight: 600;
		letter-spacing: -0.01em;
	}
	p {
		flex: none;
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 0 10px;
		padding: 0 16px 8px;
		font-size: 13px;
		color: var(--soft);
	}
	.link {
		font: 500 11px/24px var(--mono);
		color: var(--accent);
	}
	@media (pointer: coarse) {
		.link {
			line-height: 44px;
		}
	}
</style>
