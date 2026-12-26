<script lang="ts">
	import { onMount } from 'svelte';
	import { bankOf, pathOf } from '#lib/address.ts';
	import SignIn from '#lib/auth/SignIn.svelte';
	import { discard } from '#lib/data/keep.ts';
	import { Replica } from '#lib/data/replica.svelte.ts';
	import * as server from '#lib/data/server.ts';
	import type { BankRow, Hello } from '#lib/data/wire.ts';
	import { Desk } from '#lib/desk.svelte.ts';
	import Bank from '#lib/view/Bank.svelte';

	/** The bank seen last, and whether a password was what let this browser see it. */
	const LAST = 'bank';
	const SIGNED = 'signed';
	const RETRY = 3000;

	const desk = new Desk();
	let hello = $state.raw<Hello>();
	let banks = $state.raw<BankRow[]>([]);
	/** Whether the server could not be reached and there is no copy to show. */
	let lost = $state(false);
	/** Whether someone who may read asked to sign in, to write as well. */
	let asking = $state(false);
	let opening = '';

	async function open(name: string) {
		if (name === (opening || desk.replica?.name)) return;
		opening = name;
		const replica = new Replica(name);
		await replica.open();
		if (opening !== name) return replica.close();
		opening = '';
		desk.take(replica);
		if (replica.bank) localStorage.setItem(LAST, name);
	}
	function go(name: string) {
		const from = desk.replica?.name;
		if (from && !bankOf(location.pathname)) {
			// the way back leads to this bank, whichever one is the page's own choice by then
			history.replaceState(history.state, '', pathOf(from) + location.hash);
		}
		if (bankOf(location.pathname) !== name) history.pushState(null, '', pathOf(name));
		void open(name);
	}
	const wanted = () => bankOf(location.pathname) || localStorage.getItem(LAST);

	/** Asks who one is to the server and which banks there are, and opens one of them. */
	async function greet() {
		const answer = await server.hello();
		if (hello && hello.version !== answer.version) return location.reload();
		hello = answer;
		lost = asking = false;
		if (answer.session) localStorage.setItem(SIGNED, 'yes');
		else localStorage.removeItem(SIGNED);
		if (!answer.reads) {
			desk.take(undefined);
			await discard();
			return;
		}
		banks = await server.banks();
		const latest = banks.toSorted((a, b) => (b.last ?? 0) - (a.last ?? 0))[0];
		const bank = banks.find(({ name }) => name === wanted()) ?? latest;
		if (bank) await open(bank.name);
	}
	async function start() {
		// a copy that took a password to get is only shown to who still has the session
		const copy = !localStorage.getItem(SIGNED) && wanted();
		if (copy) void open(copy);
		for (;;) {
			try {
				return await greet();
			} catch {
				lost = !desk.bank;
				await new Promise((wake) => setTimeout(wake, RETRY));
			}
		}
	}
	async function signOut() {
		await server.signOut();
		await greet();
	}

	onMount(() => void start());
	// the session ended, or the bank is gone
	$effect(() => {
		if (!desk.replica?.refused) return;
		desk.take(undefined);
		void start();
	});
	const seen = () => document.visibilityState === 'visible' && hello && greet().catch(() => {});
</script>

<svelte:document onvisibilitychange={seen} />
<svelte:head>
	<title>{banks.length > 1 && desk.replica ? desk.replica.name : 'mnemosyne'}</title>
</svelte:head>

{#if hello && (asking || !hello.reads)}
	<SignIn {hello} done={greet} leave={hello.reads ? () => (asking = false) : undefined} />
{:else if desk.bank?.count}
	<Bank {desk} {hello} {banks} {go} signIn={() => (asking = true)} {signOut} />
{:else if lost}
	<p>can’t reach the server</p>
{:else if hello && (desk.bank || !banks.length)}
	<p>
		nothing here yet<br />
		<code>{desk.bank ? 'mnem note "the first thing to remember"' : 'mnem init'}</code>
	</p>
{/if}

<style>
	p {
		padding: 34vh 24px 0;
		text-align: center;
		line-height: 28px;
		color: var(--soft);
	}
	code {
		font: 500 13px var(--mono);
		color: var(--text);
	}
</style>
