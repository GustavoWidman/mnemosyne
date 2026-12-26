<script lang="ts" module>
	const PATHS = {
		search: 'M13.5 8.5a5 5 0 1 1-10 0 5 5 0 0 1 10 0zM12.2 12.2l4 4',
		close: 'M5.5 5.5l9 9m0-9l-9 9',
		up: 'M5 12.5L10 7l5 5.5',
		down: 'M5 7.5L10 13l5-5.5',
		older: 'M12.5 4.5L7 10l5.5 5.5',
		newer: 'M7.5 4.5L13 10l-5.5 5.5',
		out: 'M4.5 10h11',
		in: 'M4.5 10h11M10 4.5v11'
	};
	export type IconName = keyof typeof PATHS;
</script>

<script lang="ts">
	let { name, size = 20 }: { name: IconName; size?: number } = $props();
</script>

<svg viewBox="0 0 20 20" width={size} height={size} aria-hidden="true">
	<path d={PATHS[name]} />
</svg>

<style>
	svg {
		display: block;
		flex: none;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.7;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
</style>
