<script lang="ts">
	import { levelOf, parent } from '#lib/data/tree.ts';
	import type { Desk } from '#lib/desk.svelte.ts';
	import { PENDING, count, label, marked, when } from '#lib/ui/text.ts';
	import Rewrite from './Rewrite.svelte';

	/** The summary above what an upright picture is reading, and the way up to it. */
	let { desk, writes, title }: { desk: Desk; writes: boolean; title: string } = $props();

	const bank = $derived(desk.bank!);
	const above = $derived.by(() => {
		const span = parent(desk.view.top);
		return bank.has(span) ? span : undefined;
	});
	const line = $derived((desk.replica!.mark, above && bank.line(above)));
</script>

{#if above}
	<div style:--age={levelOf(above) / Math.max(1, bank.levels - 1)}>
		<button aria-label="up to {label(above)}" onclick={() => desk.pick(above, 'pointer')}></button>
		<p {@attach marked(line?.text ?? PENDING, desk.search.words)}></p>
		<span class="ids">{`${label(above)}  ${when(bank, above)}`}</span>
		{#if writes && line}<span class="ids act"><Rewrite {bank} span={above} /></span>{/if}
	</div>
{:else}
	<div class="top">
		<p>{title}</p>
		<span class="ids">{count(bank.count)} {bank.count === 1 ? 'memory' : 'memories'}</span>
	</div>
{/if}

<style>
	div {
		position: relative;
		flex: none;
		display: grid;
		grid-template: 40px 18px / 1fr auto;
		align-items: start;
		margin: calc(8px + env(safe-area-inset-top)) 26px 2px 12px;
		padding: 7px 12px 6px;
		border-radius: 3px;
		--hue: calc(136 - var(--age) * 60);
		background: light-dark(
			oklch(calc(0.92 - var(--age) * 0.05) 0.036 var(--hue)),
			oklch(calc(0.31 - var(--age) * 0.03) 0.03 var(--hue))
		);
	}
	.top {
		background: none;
		padding-inline: 0;
	}
	.top p {
		font-size: 20px;
		font-weight: 600;
		letter-spacing: -0.02em;
		line-height: 40px;
	}
	button {
		position: absolute;
		inset: 0;
		border-radius: inherit;
	}
	p {
		grid-column: 1 / -1;
		line-height: 20px;
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
	}
	p,
	.ids {
		pointer-events: none;
	}
	.act {
		position: relative;
		overflow: visible;
		pointer-events: auto;
	}
	/* room for a finger around a word this small */
	.act::before {
		content: '';
		position: absolute;
		inset: -14px -12px -8px;
	}
</style>
