<script lang="ts">
	import { signIn } from '#lib/data/server.ts';
	import type { Hello } from '#lib/data/wire.ts';
	import Page from './Page.svelte';

	/** Asks for the password, or the tailnet's word, or says why there is nothing to see. */
	type Props = { hello: Hello; done: () => Promise<void>; leave: (() => void) | undefined };
	let { hello, done, leave }: Props = $props();

	let password = $state('');
	let refused = $state('');
	let busy = $state(false);

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		try {
			await signIn(password);
			await done();
		} catch (error) {
			refused = (error as Error).message;
		}
		busy = false;
	}
	const focus = (el: HTMLElement) => el.focus();
</script>

<Page title="mnemosyne">
	{#if hello.password}
		<form onsubmit={submit}>
			<input type="text" name="username" value="mnemosyne" autocomplete="username" hidden />
			<input
				type="password"
				name="password"
				autocomplete="current-password"
				placeholder="password"
				aria-label="password"
				aria-invalid={!!refused}
				required
				bind:value={password}
				oninput={() => (refused = '')}
				{@attach focus}
			/>
			<button class="go" disabled={busy}>sign in</button>
		</form>
		<p role="alert">{refused}</p>
	{/if}
	{#if hello.doors && !hello.reads}
		<p>
			{#if hello.password}or turn tailscale on and
				<a class="link" href="{hello.doors.site}/auth/enter">sign in with it</a>
			{:else}turn tailscale on to sign in. after that this browser reads without it for a week.
			{/if}
		</p>
		{#if !hello.password}<a class="go" href="{hello.doors.site}/auth/enter">sign in</a>{/if}
	{:else if !hello.password}
		<p>{hello.refusal}</p>
	{/if}
	{#if leave}<button class="link" onclick={leave}>back</button>{/if}
</Page>

<style>
	form {
		display: flex;
		gap: 8px;
	}
	input:not([hidden]) {
		flex: 1;
		min-width: 0;
		height: 44px;
		padding: 0 14px;
		border-radius: 10px;
		font-size: 16px;
		background: var(--raised);
		caret-color: var(--accent);
	}
	input::placeholder {
		color: var(--soft);
		opacity: 1;
	}
	a.go {
		margin-top: 20px;
	}
	[role='alert'] {
		min-height: 22px;
		color: var(--accent);
	}
</style>
