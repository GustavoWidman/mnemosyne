<script lang="ts">
	import type { Bank } from '#lib/data/bank.ts';
	import { forget } from '#lib/data/server.ts';
	import { name, type Span } from '#lib/data/tree.ts';

	/** Has agents write a summary again, with every summary that was built on it. */
	let { bank, span }: { bank: Bank; span: Span } = $props();

	const drops = $derived(bank.carriers(span).length);
	/** The block that is about to be dropped, or that could not be. */
	let armed = $state('');
	let failed = $state('');
	const id = $derived(name(span));

	$effect(() => {
		if (!armed) return;
		const wait = setTimeout(() => (armed = ''), 4000);
		return () => clearTimeout(wait);
	});
	async function press() {
		if (armed !== id) {
			[armed, failed] = [id, ''];
			return;
		}
		armed = '';
		try {
			await forget(bank.name, id);
		} catch (error) {
			failed = (error as Error).message;
		}
	}
</script>

{#if failed}
	<span role="alert">{failed}</span>
{:else if drops}
	<button class={['link', { armed: armed === id }]} onclick={press}>
		{armed === id ? `drop ${drops === 1 ? 'it' : `${drops} summaries`}` : 'rewrite'}
	</button>
{/if}

<style>
	.armed,
	span {
		color: var(--accent);
	}
</style>
