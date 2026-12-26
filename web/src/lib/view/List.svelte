<script lang="ts">
	import type { Bank } from '#lib/data/bank.ts';
	import { levelOf, name, same, type Span } from '#lib/data/tree.ts';
	import { label, marked, when, writer } from '#lib/ui/text.ts';

	type Props = {
		bank: Bank;
		items: Span[];
		words?: string[];
		/** The line picked last. */
		at: Span | undefined;
		/** Whether a step beside each line shows how much it stands for, and the end comes first. */
		stairs?: boolean;
		pick: (span: Span) => void;
		peek: (span: Span | undefined) => void;
	};
	let { bank, items, words = [], at, stairs = false, pick, peek }: Props = $props();

	/** Lines are made this many at a time, as one scrolls to them. */
	const MORE = 100;
	let box: HTMLElement;
	let made = $state(MORE);
	const here = $derived(items.findIndex((span) => same(span, at ?? null)));
	const shown = $derived(stairs ? items : items.slice(0, Math.max(made, here + 20)));

	const facts = (span: Span) => {
		const by = span.size === 1 ? writer(bank.writer(span.lo)) : '';
		return [label(span), when(bank, span), by].filter(Boolean).join('  ');
	};
	const more = () => {
		if (box.scrollTop + box.clientHeight * 2 > box.scrollHeight && made < items.length)
			made += MORE;
	};
	$effect(() => {
		void items;
		if (stairs) box.scrollTop = box.scrollHeight;
	});
	$effect(() => {
		if (here >= 0) box.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest' });
		else if (!stairs) box.scrollTop = 0;
	});
</script>

<ol bind:this={box} onscroll={more}>
	{#each shown as span (name(span))}
		{const line = $derived(bank.line(span))}
		<li>
			<button
				class={{ stairs }}
				aria-current={same(span, at ?? null) || undefined}
				onclick={() => getSelection()?.isCollapsed !== false && pick(span)}
				onpointerenter={(event) => event.pointerType === 'mouse' && peek(span)}
				onpointerleave={(event) => event.pointerType === 'mouse' && peek(undefined)}
			>
				{#if stairs}
					<i
						style:width="{3 + levelOf(span) * 2.5}px"
						style:--age={levelOf(span) / Math.max(1, bank.levels - 1)}
					></i>
				{/if}
				<span class="ids">{facts(span)}</span>
				<span class="text" {@attach marked(line?.text ?? '', words)}></span>
			</button>
		</li>
	{/each}
</ol>

<style>
	ol {
		flex: 1;
		min-height: 0;
		padding: 0 8px 8px;
		overflow-y: auto;
		overscroll-behavior: contain;
		scrollbar-width: thin;
		scrollbar-color: var(--line) transparent;
	}
	button {
		position: relative;
		display: block;
		width: 100%;
		padding: 8px;
		text-align: left;
		border-radius: 6px;
		user-select: text;
		-webkit-user-select: text;
		scroll-margin: 8px;
	}
	.stairs {
		padding-left: 38px;
	}
	button:focus-visible {
		outline-offset: -2px;
	}
	@media (hover: hover) {
		button:hover {
			background: var(--raised);
		}
	}
	button:active,
	button[aria-current] {
		background: var(--press);
	}
	/* as wide as the block is large, in the colour its size has in the picture */
	i {
		position: absolute;
		inset: 12px auto auto 8px;
		height: 10px;
		border-radius: 2px;
		--hue: calc(142 - var(--age) * 80);
		background: light-dark(
			oklch(calc(0.66 - var(--age) * 0.12) 0.1 var(--hue)),
			oklch(calc(0.62 - var(--age) * 0.14) 0.09 var(--hue))
		);
	}
	.text {
		display: block;
		line-height: 20px;
		overflow-wrap: anywhere;
	}
	@media (pointer: coarse) {
		button {
			user-select: none;
			-webkit-user-select: none;
		}
		.text {
			font-size: 15px;
			line-height: 21px;
		}
	}
</style>
