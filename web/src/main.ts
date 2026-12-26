import { mount } from 'svelte';
import '#lib/ui/fonts.css';
import '#lib/ui/base.css';
import App from './App.svelte';

// the picture measures its text, so the fonts come first
await Promise.all(
	["14px 'Instrument Sans'", "500 11px 'Geist Mono'"].map((font) => document.fonts.load(font))
).catch(() => {});
mount(App, { target: document.getElementById('app')! });
