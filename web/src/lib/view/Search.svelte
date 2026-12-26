<script lang="ts">
	import type { Desk } from '#lib/desk.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { count } from '#lib/ui/text.ts';

	let { desk, field = $bindable() }: { desk: Desk; field: HTMLInputElement | undefined } = $props();

	const upright = $derived(desk.view.upright);

	function keys(event: KeyboardEvent) {
		if (event.key === 'Enter') {
			event.preventDefault();
			if (upright && desk.hits[0]) {
				desk.pickLine(desk.hits[Math.max(0, desk.at)]!);
				field?.blur();
			} else if (event.shiftKey) desk.newer();
			else desk.older();
		} else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
			event.preventDefault();
			if (event.key === 'ArrowDown') desk.older();
			else desk.newer();
		}
	}
</script>

<form role="search" onsubmit={(event) => event.preventDefault()}>
	<Icon name="search" size={18} />
	<input
		bind:this={field}
		bind:value={desk.query}
		oninput={() => desk.typed()}
		onkeydown={keys}
		onfocus={() => (desk.typing = desk.covers = true)}
		onblur={() => (desk.typing = false)}
		name="search"
		enterkeyhint="search"
		autocomplete="off"
		autocapitalize="off"
		autocorrect="off"
		spellcheck="false"
		placeholder="search"
		aria-label="search"
	/>
	{#if desk.query}
		{#if desk.asks}
			<span class="count" aria-live="polite">
				{desk.at < 0 ? '' : `${count(desk.at + 1)}/`}{count(desk.hits.length)}
			</span>
		{/if}
		<!-- the field keeps the keyboard -->
		<button
			type="button"
			aria-label="clear"
			onpointerdown={(event) => event.preventDefault()}
			onclick={() => desk.clear()}
		>
			<Icon name="close" size={16} />
		</button>
	{:else if !upright}
		<kbd aria-hidden="true">/</kbd>
	{/if}
</form>
{#if desk.asks && !(upright && desk.typing)}
	<div class="step">
		<button
			class="ctl"
			aria-label="older hit"
			disabled={!desk.hits.length}
			onclick={() => {
				desk.covers = !upright;
				desk.older(160);
			}}
		>
			<Icon name={upright ? 'up' : 'older'} />
		</button>
		<button
			class="ctl"
			aria-label="newer hit"
			disabled={!desk.hits.length}
			onclick={() => {
				desk.covers = !upright;
				desk.newer(160);
			}}
		>
			<Icon name={upright ? 'down' : 'newer'} />
		</button>
	</div>
{/if}

<style>
	form {
		flex: 0 1 340px;
		min-width: 0;
		display: flex;
		align-items: center;
		gap: 8px;
		height: var(--ctl);
		padding: 0 10px;
		border-radius: 8px;
		background: var(--raised);
		color: var(--soft);
	}
	form:focus-within {
		box-shadow: inset 0 0 0 1.5px var(--accent);
	}
	input {
		flex: 1;
		min-width: 0;
		height: 100%;
		color: var(--text);
		caret-color: var(--accent);
		outline: none;
	}
	input::placeholder {
		color: inherit;
		opacity: 1;
	}
	.count,
	kbd {
		font: 500 11px var(--mono);
	}
	form button {
		width: 24px;
		height: 24px;
		display: grid;
		place-items: center;
		margin-right: -4px;
		border-radius: 4px;
	}
	.step {
		display: flex;
	}
	@media (pointer: coarse) {
		form {
			flex: 1;
			border-radius: 10px;
		}
		/* a smaller one has the browser zoom in on the field */
		input {
			font-size: 16px;
		}
		form button {
			width: 40px;
			height: 44px;
			margin-right: -10px;
		}
	}
	@media (hover: hover) {
		form button:hover {
			color: var(--text);
		}
	}
</style>
