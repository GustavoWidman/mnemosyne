<script lang="ts">
	import * as server from '#lib/data/server.ts';
	import type { PassRow } from '#lib/data/wire.ts';
	import { moment } from '#lib/ui/text.ts';
	import Page from './Page.svelte';

	/** Everyone who was let in from off the tailnet, each to be shown out again. */
	let passes = $state.raw<PassRow[]>();
	let refused = $state('');

	const list = async () => (passes = await server.passes());
	const attempt = (act: () => Promise<unknown>) =>
		act().then(
			() => (refused = ''),
			(error: Error) => (refused = error.message)
		);
	const remove = (id: number) =>
		attempt(async () => {
			await server.endPass(id).catch((error) => {
				if (error.status !== 404) throw error;
			});
			await list();
		});
	void attempt(list);
</script>

<Page title="who else gets in">
	{#if passes?.length}
		<ul>
			{#each passes as { id, app, bank, writes, node, made, seen } (id)}
				<li>
					<div>
						<b>{app ?? 'a browser'}</b>
						{writes ? 'reads and writes' : 'reads'}
						{bank}
						<span class="ids">let in by {node} {moment(made)}</span>
						<span class="ids">last here {moment(seen)}</span>
					</div>
					<button class="ctl" onclick={() => remove(id)}>remove</button>
				</li>
			{/each}
		</ul>
	{:else if passes}
		<p>nobody but the tailnet.</p>
	{/if}
	<p role="alert">{refused}</p>
	<p><a class="link" href="/">back to the memory</a></p>
</Page>

<style>
	ul {
		list-style: none;
	}
	li {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 10px 0;
		font-size: 15px;
	}
	div {
		flex: 1;
		min-width: 0;
	}
	.ctl {
		padding: 0 12px;
		font-weight: 500;
		color: var(--accent);
	}
	[role='alert'] {
		color: var(--accent);
	}
</style>
