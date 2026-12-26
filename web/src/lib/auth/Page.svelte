<script lang="ts">
	import type { Snippet } from 'svelte';

	/** A page about who gets in. Its `.go` is what one came to press. */
	let { title, children }: { title: string; children: Snippet } = $props();
</script>

<main>
	<h1>{title}</h1>
	{@render children()}
</main>

<style>
	main {
		height: 100dvh;
		overflow-y: auto;
		padding: calc(max(24px, 26dvh) + env(safe-area-inset-top)) max(24px, 50vw - 172px) 24px;
	}
	h1 {
		margin-bottom: 14px;
		font-size: 24px;
		font-weight: 600;
		letter-spacing: -0.02em;
	}
	main :global {
		p {
			margin-top: 10px;
			font-size: 15px;
			text-wrap: pretty;
		}
		.go {
			display: inline-grid;
			place-items: center;
			height: 44px;
			padding: 0 18px;
			border-radius: 10px;
			font-size: 16px;
			font-weight: 500;
			text-decoration: none;
			color: var(--ground);
			background: var(--text);
		}
	}
</style>
