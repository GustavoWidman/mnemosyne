<script lang="ts">
	import type { Desk } from '#lib/desk.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';

	let { desk }: { desk: Desk } = $props();

	let held = 0;
	const release = () => {
		clearInterval(held);
		clearTimeout(held);
	};
	/** Steps at once, and again and again while the button is held. */
	function press(by: 1 | -1) {
		release();
		desk.strata?.step(by);
		held = window.setTimeout(() => {
			held = window.setInterval(() => desk.strata?.step(by), 200);
		}, 380);
	}
	/** A click the keyboard made, with no press before it. */
	const click = (event: MouseEvent, by: 1 | -1) => event.detail || desk.strata?.step(by);
</script>

<svelte:window onpointerup={release} onpointercancel={release} onblur={release} />

<div>
	<button
		class="ctl"
		aria-label="zoom out"
		disabled={desk.view.atWhole}
		onpointerdown={() => press(-1)}
		onclick={(event) => click(event, -1)}
	>
		<Icon name="out" />
	</button>
	<button
		class="ctl"
		aria-label="zoom in"
		disabled={desk.view.atFinest}
		onpointerdown={() => press(1)}
		onclick={(event) => click(event, 1)}
	>
		<Icon name="in" />
	</button>
</div>

<style>
	div {
		display: flex;
	}
</style>
