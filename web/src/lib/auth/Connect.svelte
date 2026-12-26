<script lang="ts">
	import { onMount } from 'svelte';
	import * as server from '#lib/data/server.ts';
	import Page from './Page.svelte';

	/** Asks someone whether an app gets in, and sends them back to it with the answer. */
	const query = location.search;
	const asked = server.asked(query);

	/** How long the page is in front before it takes an answer. */
	const LOOK = 1000;

	let refused = $state('');
	let busy = $state(true);
	let looked: number | undefined;

	/** Lets one read the question first: another page may have opened this one under a double click. */
	function look() {
		busy = true;
		clearTimeout(looked);
		looked = window.setTimeout(() => (busy = false), LOOK);
	}
	onMount(() => {
		look();
		return () => clearTimeout(looked);
	});

	async function answer(allow: 'read' | 'write' | null) {
		busy = true;
		try {
			location.href = await server.answer(query, allow);
		} catch (error) {
			refused = (error as Error).message;
			busy = false;
		}
	}
</script>

<svelte:window onfocus={look} />

{#await asked then { app, host, bank, node, tailnet }}
	<Page title="let {app} in?">
		{#if node}
			<p>
				<b>{host}</b> asks for the memory <b>{bank}</b>. say yes only if you just sent it here.
			</p>
			<div>
				<button class="go" disabled={busy} onclick={() => answer('read')}>to read</button>
				<button class="go" disabled={busy} onclick={() => answer('write')}>
					to read and write
				</button>
			</div>
			<p><button class="link" disabled={busy} onclick={() => answer(null)}>no</button></p>
			<p role="alert">{refused}</p>
		{:else if location.origin === tailnet}
			<p>only a machine on the tailnet can answer.</p>
		{:else}
			<p>turn tailscale on to answer.</p>
			<div><a class="go" href="{tailnet}/-/connect{query}">go on</a></div>
		{/if}
	</Page>
{:catch error}
	<Page title="mnemosyne">
		<p role="alert">{error.message}</p>
	</Page>
{/await}

<style>
	div {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		margin-top: 20px;
	}
	.go + .go {
		color: var(--text);
		background: var(--raised);
	}
	.link {
		padding: 11px 0;
	}
	[role='alert'] {
		color: var(--accent);
	}
</style>
