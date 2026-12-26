import { expect, test } from 'vitest';
import { bankOf, hashOf, pathOf, placeOf } from './address.ts';

test('a place comes back from its address', () => {
	const place = { span: { lo: 2336, size: 8 }, query: 'in:"my site" 50% / a#b' };
	expect(placeOf(hashOf(place), 3000)).toEqual(place);
	expect(placeOf(hashOf({ span: null, query: '' }), 3000)).toEqual({ span: null, query: '' });
});

test('an address names no block that is not there', () => {
	expect(placeOf('#2336-2343', 2340).span).toBeNull();
	expect(placeOf('#3-4', 2340).span).toBeNull();
	expect(placeOf('#x', 2340).span).toBeNull();
});

test('a path names a bank', () => {
	expect(bankOf(pathOf('home lab'))).toBe('home lab');
	expect(bankOf('/')).toBe('');
});
