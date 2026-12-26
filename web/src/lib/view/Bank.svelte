<script lang="ts">
	import { ACCESS, bankOf } from '#lib/address.ts';
	import type { BankRow, Hello } from '#lib/data/wire.ts';
	import type { Desk } from '#lib/desk.svelte.ts';
	import Cap from './Cap.svelte';
	import Facets from './Facets.svelte';
	import List from './List.svelte';
	import Now from './Now.svelte';
	import Picture from './Picture.svelte';
	import Reader from './Reader.svelte';
	import Search from './Search.svelte';
	import Zoom from './Zoom.svelte';

	/** One bank, with everything there is to do on it. */
	type Props = {
		desk: Desk;
		hello: Hello | undefined;
		banks: BankRow[];
		/** Opens another bank. */
		go: (name: string) => void;
		signIn: () => void;
		signOut: () => void;
	};
	let { desk, hello, banks, go, signIn, signOut }: Props = $props();

	let field = $state<HTMLInputElement>();
	const upright = $derived(desk.view.upright);
	const name = $derived(desk.replica!.name);
	const several = $derived(banks.length > 1);
	const writes = $derived(!!hello?.writes && !desk.replica!.away);

	function keys(event: KeyboardEvent) {
		const { strata } = desk;
		const inField = event.target === field;
		const { key } = event;
		if ((key === '/' && !inField) || (key === 'k' && (event.metaKey || event.ctrlKey))) {
			event.preventDefault();
			field?.focus();
			field?.select();
		} else if (key === 'Escape') {
			if (desk.query) desk.clear();
			else if (!inField) strata?.whole(110);
			field?.blur();
		} else if (!inField && !event.metaKey && !event.ctrlKey && !event.altKey && strata) {
			const act = {
				'+': () => strata.step(1, 110),
				'=': () => strata.step(1, 110),
				'-': () => strata.step(-1, 110),
				'0': () => strata.whole(110),
				Home: () => desk.pick({ lo: 0, size: 1 }, 'key'),
				End: () => desk.pick(desk.bank!.newest, 'key'),
				n: () => desk.asks && desk.older(),
				N: () => desk.asks && desk.newer(),
				Enter: () => strata.frame(desk.cursor, 110)
			}[key];
			const onPicture = !(event.target as HTMLElement).closest('button, select, aside');
			if (key.startsWith('Arrow') && onPicture) strata.walk(key);
			else if (act && (key !== 'Enter' || onPicture)) act();
			else return;
			event.preventDefault();
		}
	}
	function back(event: PopStateEvent) {
		const wanted = bankOf(location.pathname);
		if (wanted && wanted !== name) go(wanted);
		else desk.land(event.state);
	}

	/** The keyboard of a phone covers the page without making it smaller. */
	let covered = $state<{ height: number; top: number }>();
	const fit = () => {
		const { height, pageTop: top } = visualViewport!;
		covered = desk.typing ? { height, top } : undefined;
	};
	$effect(() => {
		void desk.typing;
		fit();
		visualViewport!.addEventListener('resize', fit);
		visualViewport!.addEventListener('scroll', fit);
		return () => {
			visualViewport!.removeEventListener('resize', fit);
			visualViewport!.removeEventListener('scroll', fit);
		};
	});
</script>

<svelte:window onkeydown={keys} onpopstate={back} />

{#snippet switcher()}
	{#if several}
		<select
			class="name"
			aria-label="memory"
			value={name}
			onchange={(event) => go(event.currentTarget.value)}
		>
			{#each banks as { name } (name)}<option>{name}</option>{/each}
		</select>
	{:else if !upright}
		<button class="name" onclick={() => desk.strata?.whole()}>mnemosyne</button>
	{/if}
{/snippet}
{#snippet session()}
	{#if hello?.session}
		<button class="ctl session" onclick={signOut}>sign out</button>
	{:else if hello?.password && !hello.writes}
		<button class="ctl session" onclick={signIn}>sign in</button>
	{:else if hello?.node}
		<a class="ctl session" href={ACCESS}>access</a>
	{/if}
{/snippet}
{#snippet now()}
	<button class="ctl now" aria-pressed={desk.pane === 'now'} onclick={() => desk.toggleNow()}>
		now
	</button>
{/snippet}

<main
	class={{ upright }}
	style:height={covered && `${covered.height}px`}
	style:transform={covered && `translateY(${covered.top}px)`}
>
	{#if upright}
		<div class={['cap', { under: desk.pane }]}>
			<Cap {desk} {writes} title={several ? name : 'mnemosyne'} />
		</div>
	{:else}
		<header>
			{@render switcher()}
			<Search {desk} bind:field />
			{#if desk.replica!.away}<span class="away" role="status">offline</span>{/if}
			<span class="gap"></span>
			{@render session()}
			{@render now()}
			<Zoom {desk} />
			{#if desk.typing && !desk.asks}<div class="facets"><Facets {desk} /></div>{/if}
		</header>
	{/if}

	<Picture {desk} />

	{#if desk.pane}
		<aside
			aria-label={{ hits: 'hits', now: 'what an agent reads now', facets: 'filters' }[desk.pane]}
		>
			{#if desk.pane === 'now'}
				<Now {desk}>
					{#if upright}{@render switcher()}{@render session()}{/if}
				</Now>
			{:else if desk.pane === 'facets'}
				<div class="scroll"><Facets {desk} /></div>
			{:else if desk.hits.length}
				<List
					bank={desk.bank!}
					items={desk.hits}
					words={desk.search.words}
					at={desk.hit}
					pick={(span) => desk.pickLine(span)}
					peek={(span) => desk.strata?.hover(span)}
				/>
			{:else}
				<p>nothing found</p>
			{/if}
		</aside>
	{/if}

	{#if upright}
		<footer>
			<Search {desk} bind:field />
			{#if desk.replica!.away && !desk.typing}<span class="away" role="status">offline</span>{/if}
			{#if !desk.typing && !desk.asks}
				{@render now()}
				<Zoom {desk} />
			{/if}
		</footer>
	{:else}
		<Reader {desk} {writes} />
	{/if}
</main>

<style>
	main {
		/* Safari keeps an old colour behind its bars for what is fixed */
		position: absolute;
		inset: 0 0 auto;
		height: 100dvh;
		display: flex;
		flex-direction: column;
	}
	header {
		position: relative;
		flex: none;
		display: flex;
		align-items: center;
		gap: 8px;
		height: 52px;
		padding: 0 12px 0 16px;
	}
	.name {
		flex: none;
		margin-right: 16px;
		padding: 6px 0;
		border-radius: 4px;
		font-size: 15px;
		font-weight: 600;
		letter-spacing: -0.015em;
	}
	.gap {
		flex: 1;
	}
	.away {
		padding: 0 8px;
		color: var(--accent);
		font-weight: 500;
	}
	.now,
	.session {
		padding: 0 14px;
		font-weight: 500;
	}
	.session {
		color: var(--soft);
	}
	.now[aria-pressed='true'] {
		background: var(--text);
		color: var(--ground);
	}
	.facets {
		position: absolute;
		z-index: 1;
		inset: 100% auto auto 16px;
		width: min(560px, 100% - 32px);
		max-height: calc(100dvh - 180px);
		overflow-y: auto;
		padding: 4px 8px 10px;
		border-radius: 10px;
		background: var(--raised);
		box-shadow: 0 12px 32px light-dark(oklch(0.24 0.018 100 / 0.14), oklch(0 0 0 / 0.5));
	}

	aside {
		position: absolute;
		inset: 52px 0 104px auto;
		width: 420px;
		display: flex;
		flex-direction: column;
		background: var(--ground);
		transition:
			transform 180ms var(--ease),
			opacity 120ms ease;
	}
	@starting-style {
		aside {
			transform: translateX(20px);
			opacity: 0;
		}
	}
	aside > p {
		padding: 24px 16px;
		color: var(--soft);
	}
	.scroll {
		padding: 0 8px;
		overflow-y: auto;
		overscroll-behavior: contain;
	}

	/* what one presses is under the thumb, and the bar with every hit stays in sight */
	.upright aside {
		inset: env(safe-area-inset-top) 26px calc(60px + env(safe-area-inset-bottom)) 0;
		width: auto;
		padding-top: 8px;
	}
	.under > :global(*) {
		visibility: hidden;
	}
	/* installed on an iPhone, only what is solid and held to the top is spared the status bar's blur */
	.cap {
		position: sticky;
		top: 0;
		flex: none;
		background: var(--ground);
	}
	footer {
		flex: none;
		display: flex;
		align-items: center;
		gap: 4px;
		padding: 8px 8px calc(8px + env(safe-area-inset-bottom)) 12px;
	}
	footer .away {
		padding: 0 4px;
	}
</style>
