<script lang="ts">
	import { onMount } from 'svelte';
	import type { Desk } from '#lib/desk.svelte.ts';
	import { count } from '#lib/ui/text.ts';
	import { Strata } from '#lib/strata/strata.ts';

	let { desk }: { desk: Desk } = $props();

	let root: HTMLElement;
	let canvas: HTMLCanvasElement;
	let layer: HTMLElement;
	const marks: HTMLElement[] = [];
	const levels = $derived(desk.bank?.levels ?? 0);

	onMount(() => {
		const strata = new Strata({ root, canvas, layer, marks }, desk.bank!, {
			active: (span) => (desk.active = span),
			view: (view) => {
				desk.view = view;
				desk.stand();
			},
			pick: (span, by) => desk.pick(span, by)
		});
		desk.hold(strata);
		return () => {
			desk.hold(undefined);
			strata.destroy();
		};
	});
	$effect(() => desk.strata?.setLit(desk.lit, desk.search.words));
	$effect(() => desk.strata?.setInset(desk.pane && !desk.view.upright ? 432 : 0));
</script>

<div class={['stage', { upright: desk.view.upright }]}>
	<div class="marks">
		{#each { length: levels }, level (level)}
			<button
				bind:this={marks[level]}
				tabindex="-1"
				aria-label="read blocks of {count(2 ** level)}"
				onclick={() => desk.strata?.read(level)}
			>
				{2 ** level}
			</button>
		{/each}
	</div>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
	<div class="picture" bind:this={root} tabindex="0" role="application" aria-label="all memories">
		<canvas bind:this={canvas} aria-hidden="true"></canvas>
		<div class="layer" bind:this={layer}></div>
	</div>
</div>

<style>
	.stage {
		position: relative;
		flex: 1;
		min-height: 0;
		display: flex;
		overflow: hidden;
	}
	.marks {
		position: relative;
		flex: none;
		width: 44px;
	}
	.upright .marks {
		display: none;
	}
	.marks button {
		position: absolute;
		inset: 0 0 auto auto;
		width: 44px;
		height: 14px;
		padding-right: 8px;
		text-align: right;
		font: 500 10.5px/14px var(--mono);
		color: var(--soft);
		border-radius: 3px;
	}
	.marks button:global([data-read]) {
		color: var(--text);
	}
	@media (hover: hover) {
		.marks button:hover {
			color: var(--accent);
		}
	}
	.picture {
		position: relative;
		flex: 1;
		min-width: 0;
		overflow: hidden;
		touch-action: none;
	}
	/* the block the keys act on is outlined, which says where the focus is */
	.picture:focus-visible {
		outline: none;
	}
	.upright .picture {
		margin: 0 6px 0 12px;
	}
	canvas {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
	}
	.layer {
		position: absolute;
		inset: 0;
		overflow: hidden;
	}
	/* made and moved by strata/sentences.ts */
	.layer > :global(.sentence) {
		position: absolute;
		inset: 0 auto auto 0;
		will-change: transform;
		contain: layout style;
		opacity: 0;
		transition: opacity 120ms linear;
		user-select: text;
		-webkit-user-select: text;
	}
	.layer > :global(.sentence[data-on]) {
		opacity: 1;
	}
	.layer :global(.sentence p) {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		overflow: hidden;
		overflow-wrap: break-word;
	}
	.layer :global(.sentence[data-pending] p) {
		color: var(--accent);
	}
	.layer :global(.sentence .ids) {
		font-size: 10.5px;
		line-height: 17px;
		margin-top: 2px;
	}
	.layer > :global(.sentence[data-mode='row']) {
		display: flex;
		gap: 24px;
	}
	.layer :global(.sentence[data-mode='row'] p) {
		flex: 1;
		min-width: 0;
	}
	.layer :global(.sentence[data-mode='row'] .ids) {
		flex: none;
		margin: 0;
		line-height: inherit;
	}
	.layer :global(.sentence[data-mode='bare'] .ids) {
		display: none;
	}
	@media (pointer: coarse) {
		.layer > :global(.sentence) {
			user-select: none;
			-webkit-user-select: none;
		}
	}
</style>
