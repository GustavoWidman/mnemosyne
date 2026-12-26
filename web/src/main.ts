import { mount } from 'svelte';
import '#lib/ui/fonts.css';
import '#lib/ui/base.css';
import { ACCESS, CONNECT } from '#lib/address.ts';
import Access from '#lib/auth/Access.svelte';
import Connect from '#lib/auth/Connect.svelte';
import App from './App.svelte';

const page = { [ACCESS]: Access, [CONNECT]: Connect }[location.pathname] ?? App;

// the picture measures its text, so the fonts come first
await Promise.all(
	["14px 'Instrument Sans'", "500 11px 'Geist Mono'"].map((font) => document.fonts.load(font))
).catch(() => {});
mount(page, { target: document.getElementById('app')! });
