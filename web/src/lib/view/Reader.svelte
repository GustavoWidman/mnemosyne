<script lang="ts">
	import { term } from '#lib/data/search.ts';
	import type { Desk } from '#lib/desk.svelte.ts';
	import { PENDING, label, marked, when } from '#lib/ui/text.ts';
	import Rewrite from './Rewrite.svelte';

	/** The block under the pointer, or the one picked last, in full. */
	let { desk, writes }: { desk: Desk; writes: boolean } = $props();

	const bank = $derived(desk.bank!);
	const line = $derived((desk.replica!.mark, bank.line(desk.active)));
	const by = $derived(
		line
			? [
					{ name: line.origin.node, term: term('by', line.origin.node) },
					{ name: line.origin.agent, term: term('by', line.origin.agent) },
					{ name: line.origin.project, term: term('in', line.origin.project) }
				].filter(({ name }) => name)
			: []
	);
</script>

<section aria-label="line">
	<p {@attach marked(line?.text ?? PENDING, desk.search.words)}></p>
	<dl>
		<dt>{label(desk.active)}</dt>
		<dd>{when(bank, desk.active)}</dd>
		<dd class="by">
			{#each by as { name, term } (term)}
				<button class="link" onclick={() => desk.filter(term)}>{name}</button>
			{/each}
		</dd>
		{#if writes && line && desk.active.size > 1}
			<dd><Rewrite {bank} span={desk.active} /></dd>
		{/if}
	</dl>
</section>

<style>
	section {
		flex: none;
		height: 104px;
		padding: 12px 16px 0 44px;
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 40px;
	}
	p {
		max-width: 108ch;
		font-size: 17px;
		line-height: 24px;
		letter-spacing: -0.005em;
		text-wrap: pretty;
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 3;
		line-clamp: 3;
		overflow: hidden;
	}
	dl {
		min-width: 200px;
		font: 500 11.5px/20px var(--mono);
		letter-spacing: -0.01em;
		color: var(--soft);
		text-align: right;
	}
	dt {
		color: var(--text);
	}
	.by {
		display: flex;
		justify-content: flex-end;
		gap: 1.4ch;
	}
</style>
