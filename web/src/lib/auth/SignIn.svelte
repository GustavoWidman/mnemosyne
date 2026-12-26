<script lang="ts">
	import { signIn } from '#lib/data/server.ts';
	import type { Hello } from '#lib/data/wire.ts';

	/** Asks for the password, or says why there is nothing to see. */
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

<main>
	<h1>mnemosyne</h1>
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
		{#if leave}<button class="link" onclick={leave}>back</button>{/if}
	{:else}
		<p>{hello.refusal}</p>
	{/if}
</main>

<style>
	main {
		max-width: 392px;
		padding: 24px;
		margin: 26vh auto 0;
	}
	h1 {
		margin-bottom: 14px;
		font-size: 24px;
		font-weight: 600;
		letter-spacing: -0.02em;
	}
	form {
		display: flex;
		gap: 8px;
	}
	input,
	.go {
		height: 44px;
		border-radius: 10px;
		font-size: 16px;
	}
	input:not([hidden]) {
		flex: 1;
		min-width: 0;
		padding: 0 14px;
		background: var(--raised);
		caret-color: var(--accent);
	}
	input::placeholder {
		color: var(--soft);
		opacity: 1;
	}
	.go {
		padding: 0 18px;
		font-weight: 500;
		color: var(--ground);
		background: var(--text);
	}
	p {
		min-height: 22px;
		margin-top: 10px;
		font-size: 15px;
		text-wrap: pretty;
	}
	[role='alert'] {
		color: var(--accent);
	}
</style>
