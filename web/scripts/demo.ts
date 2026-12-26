/**
 * Writes a made-up bank: five weeks of a small team whose agents share one memory, the same every
 * time. It is what the tests read and the screenshots show.
 *
 *   bun scripts/demo.ts > demo.json && mnem import demo.json
 */
import type { MemoryRow, OriginRow, Rows, SummaryRow } from '../src/lib/data/wire.ts';

/** Something an agent would note. `{page}` and the like are filled from the project's slots or by
 * {@link numbers}; `short` is what a summary says of it, and the heaviest last the longest. */
type Fact = { weight: number; text: string; short: string };
type Project = { name: string; share: number; slots: Record<string, string[]>; facts: Fact[] };

const PROJECTS: Project[] = [
	{
		name: 'harbor',
		share: 2,
		slots: {
			page: ['checkout', 'search', 'the calendar', 'refunds', 'the host inbox', 'pricing'],
			who: ['Mara', 'Tomás', 'Ines', 'the support team']
		},
		facts: [
			{
				weight: 9,
				text: 'Decided with {who} that {page} charges the card only when the host accepts; an authorization older than {n6} days is renewed by a nightly job, never by the page.',
				short: '{page} charges only after the host accepts'
			},
			{
				weight: 7,
				text: 'Dates on {page} are stored as the port’s local day, not UTC; the off-by-one bookings came from a formatter that used the browser’s zone.',
				short: '{page} stores local days, not UTC'
			},
			{
				weight: 5,
				text: '{page} p95 went from {n900} ms to {n200} ms after the {idx} index; the rest is the map tiles, which load after the results.',
				short: '{page} p95 down to {n200} ms'
			},
			{
				weight: 8,
				text: 'harbor {v} is live: {page} rewritten, {n40} tests, no migration. Rollback is the previous image, the schema did not change.',
				short: 'harbor {v} live with {page} rewritten'
			},
			{
				weight: 3,
				text: 'The {page} end-to-end test fails about one run in {n40} when the seed has two boats with the same name; seed names are unique now.',
				short: '{page} test flake fixed'
			},
			{
				weight: 6,
				text: '{who} wants {page} to work with one hand on a phone in sunlight: big targets, no light greys, no hover-only controls.',
				short: '{who} wants {page} usable one-handed'
			},
			{
				weight: 4,
				text: 'Copy on {page}: say “the host answers within a day”, never “instant”; {who} got complaints about that word.',
				short: 'never write “instant” on {page}'
			},
			{
				weight: 5,
				text: 'Reminder mails for {page} go out at 9:00 in the guest’s zone. A retry within ten minutes carries the same id, so nobody gets two.',
				short: '{page} mails at 9:00 guest time'
			}
		]
	},
	{
		name: 'lantern',
		share: 2,
		slots: {
			pass: [
				'the inliner',
				'escape analysis',
				'the register allocator',
				'constant folding',
				'the borrow pass',
				'the parser'
			],
			who: ['Ines', 'Jon', 'Mara']
		},
		facts: [
			{
				weight: 9,
				text: 'lantern’s IR stays in SSA through {pass}; lowering out of SSA earlier cost {n40} % on the matrix bench and made every later pass special-case phi nodes.',
				short: 'IR stays in SSA through {pass}'
			},
			{
				weight: 6,
				text: '{pass} dropped a store when two branches wrote the same slot; fixed by keeping the join’s live set. Regression test: join_store_{n40}.',
				short: '{pass} no longer drops joined stores'
			},
			{
				weight: 7,
				text: 'Self-compile takes {n900} ms, down {n40} % since {pass} works on a worklist instead of sweeping to a fixed point.',
				short: 'self-compile {n40} % faster via {pass}'
			},
			{
				weight: 8,
				text: 'lantern {v} released with {pass} on by default. {who} reviewed it; the old path is deleted, not hidden behind a flag.',
				short: 'lantern {v}: {pass} on by default'
			},
			{
				weight: 4,
				text: 'The fuzzer found {n6} crashes in {pass} overnight, all from zero-length arrays. Seeds are in fuzz/corpus.',
				short: 'zero-length arrays crashed {pass}'
			},
			{
				weight: 5,
				text: 'Errors from {pass} name the source line and one fix; {who} rejected the version that printed the IR.',
				short: 'errors from {pass} name one fix'
			},
			{
				weight: 3,
				text: 'lantern’s CI runs {pass} tests on arm first, since that runner is the slow one; the whole check is {n12} minutes.',
				short: 'lantern CI is {n12} minutes'
			}
		]
	},
	{
		name: 'infra',
		share: 2,
		slots: {
			box: ['atlas', 'juno', 'the pi', 'relay-2'],
			svc: ['postgres', 'the cache', 'grafana', 'the mail relay', 'the backup job', 'the proxy'],
			who: ['Jon', 'Tomás']
		},
		facts: [
			{
				weight: 9,
				text: 'Backups of {svc} on {box} run at 03:{n12a} and are restored to a scratch machine every Sunday; a backup nobody restored does not count.',
				short: '{svc} backups are restored weekly'
			},
			{
				weight: 6,
				text: '{box} hit {n90} % disk: {svc} kept every log since spring. Rotation is on, {n40} GB came back.',
				short: '{box} disk filled by {svc} logs'
			},
			{
				weight: 8,
				text: 'Deploys go to juno first and stop there if it fails its probes; nobody edits {svc} by hand on {box}.',
				short: 'juno is the canary for every deploy'
			},
			{
				weight: 5,
				text: 'The certificate for {svc} renews from {box}; the port 80 rule must stay open or the challenge fails silently.',
				short: '{svc} certificate needs port 80'
			},
			{
				weight: 7,
				text: '{svc} on {box} was down {n40} minutes: the kernel update restarted it before the disk was mounted. It waits for the mount now.',
				short: '{svc} waits for its disk on {box}'
			},
			{
				weight: 4,
				text: '{svc} on {box} is capped at {n6} GB; without the cap it takes the whole machine during a vacuum.',
				short: '{svc} capped at {n6} GB on {box}'
			},
			{
				weight: 3,
				text: '{who} reaches {box} only over the tailnet; public ssh is closed since the scan of the {n12}th.',
				short: '{box} takes ssh over the tailnet only'
			}
		]
	},
	{
		name: 'tide',
		share: 1,
		slots: {
			part: ['the fishing minigame', 'the map', 'saves', 'the tutorial', 'the shop', 'sound'],
			who: ['Ana', 'Mara', 'Ana’s brother']
		},
		facts: [
			{
				weight: 8,
				text: '{who} played {part} for ten minutes and never found the second button; it moved under the thumb and got a label.',
				short: '{part} has its button under the thumb'
			},
			{
				weight: 6,
				text: '{part} holds 120 fps on the old phone once the water is one draw call; before that it dropped to {n40}.',
				short: '{part} holds 120 fps on the old phone'
			},
			{
				weight: 7,
				text: 'Saves carry a version and migrate forward only; {part} from an older build opens, a newer one is refused with a plain sentence.',
				short: 'saves migrate forward only'
			},
			{
				weight: 5,
				text: 'Sounds for {part} are rendered at start, not decoded on first use; the first tap used to lag {n90} ms.',
				short: '{part} sounds ready before the first tap'
			},
			{
				weight: 9,
				text: 'tide {v} went to testers with {part}. {n12} people, {n6} crashes, all the same one: a missing texture on small screens.',
				short: 'tide {v} with testers, one crash left'
			},
			{
				weight: 4,
				text: '{who} drew new icons for {part}; keep them at 2 px strokes and never tint them.',
				short: '{part} icons: 2 px strokes, no tint'
			}
		]
	},
	{
		name: 'home',
		share: 1,
		slots: {
			who: ['Ana', 'Tomás', 'Mara'],
			thing: ['the trip', 'the flat', 'the studio', 'the visa', 'the bike', 'the course']
		},
		facts: [
			{
				weight: 8,
				text: '{who} prefers short answers first and the reasoning after; no bullet lists longer than five lines.',
				short: '{who} wants the short answer first'
			},
			{
				weight: 6,
				text: '{thing}: {who} settled on March, before prices go up; the deposit is due on the {n12}th.',
				short: '{thing} is set for March'
			},
			{
				weight: 5,
				text: '{who} is away on Thursdays until the {n12}th; do not schedule anything about {thing} then.',
				short: '{who} is away on Thursdays'
			},
			{
				weight: 4,
				text: 'For {thing}, {who} compared {n6} options and kept the cheapest one that ships in a week.',
				short: '{who} picked an option for {thing}'
			},
			{
				weight: 7,
				text: '{who} is sleeping better since the screens go dark at eleven; keep the reminder about {thing} for mornings.',
				short: 'reminders to {who} in the mornings'
			}
		]
	}
];

const MEMORIES = 2417;
const START = Date.parse('2026-11-14T08:12:00-03:00');
const BYTES = 280;
const MACHINES = ['atlas', 'juno', 'macbook', 'studio-pc'];
const AGENTS = ['claude-code', 'claude-code', 'claude-code', 'codex', 'cursor'];
/** The newest blocks, which wait for an agent to summarize them. */
const WAITING = new Set(['2400-16', '2408-8', '2412-4', '2414-2']);

/** The mulberry32 generator, so that every run writes the same bank. */
let seed = 20261226;
function random() {
	seed = (seed + 0x6d2b79f5) | 0;
	let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
	t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
	return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
}
const pick = <T>(from: readonly T[]) => from[Math.floor(random() * from.length)]!;
const between = (lo: number, hi: number) => lo + Math.floor(random() * (hi - lo + 1));

const numbers = (): Record<string, string> => ({
	n6: `${between(2, 9)}`,
	n12: `${between(10, 28)}`,
	n12a: `${between(10, 58)}`,
	n40: `${between(14, 58)}`,
	n90: `${between(88, 97)}`,
	n200: `${between(90, 280)}`,
	n900: `${between(640, 1900)}`,
	idx: pick(['berth', 'port_day', 'host_id', 'covering'])
});
const fill = (text: string, words: Record<string, string>) =>
	text.replace(/\{(\w+)\}/g, (_, slot: string) => words[slot]!);
const bytes = (text: string) => new TextEncoder().encode(text).length;

/** The clock where the team lives, three hours behind UTC. */
const local = (at: number) => new Date(at - 3 * 3600e3).toISOString();

const origins: OriginRow[] = [];
/** The sessions at work side by side, each on one project. */
const sessions: { origin: number; project: Project }[] = [];
function session() {
	if (sessions.length < 3 || random() < 0.09) {
		const project = pick(PROJECTS.flatMap((project) => Array(project.share).fill(project)));
		const id = Math.floor(random() * 2 ** 32);
		const of = project.name === 'home' ? '' : project.name;
		origins.push([origins.length, pick(MACHINES), pick(AGENTS), of, id.toString(16)]);
		sessions.push({ origin: origins.length - 1, project });
		if (sessions.length > 5) sessions.splice(between(0, 2), 1);
	}
	return pick(sessions);
}

/** What a memory leaves to the summaries above it. */
type Clause = { project: string; fact: Fact; text: string; weight: number };
const memories: MemoryRow[] = [];
const clauses: Clause[] = [];
const releases = new Map<string, [major: number, minor: number, patch: number]>();
let at = START;
for (let id = 0; id < MEMORIES; id++) {
	const night = Number(local(at).slice(11, 13)) < 8;
	at += night ? between(20, 110) * 60e3 : Math.max(20e3, -Math.log(1 - random()) * 15.5 * 60e3);
	const { origin, project } = session();
	const fact = pick(project.facts);
	const words = numbers();
	for (const [slot, names] of Object.entries(project.slots)) words[slot] = pick(names);
	if (fact.text.includes('{v}')) {
		const [major, minor, patch] = releases.get(project.name) ?? [0, 3, 0];
		const next: [number, number, number] =
			random() < 0.3 ? [major, minor + 1, 0] : [major, minor, patch + 1];
		releases.set(project.name, next);
		words.v = next.join('.');
	}
	const text = fill(fact.text, words);
	const upper = text[0]!.toUpperCase() + text.slice(1);
	memories.push([id, local(at).slice(0, 10), Math.round(at), origin, upper]);
	const short = fill(fact.short, words);
	const weight = fact.weight + random() * 2;
	clauses.push({ project: project.name, fact, text: short, weight });
}

/** The heaviest clauses that fit a line, one for each kind of fact, in the order they came. */
function shorten(from: Clause[]) {
	const kept = new Set<Clause>();
	const told = new Set<Fact>();
	let room = BYTES - 40;
	for (const clause of from.toSorted((a, b) => b.weight - a.weight)) {
		const size = bytes(clause.text) + 2;
		if (told.has(clause.fact) || size > room) continue;
		told.add(clause.fact);
		kept.add(clause);
		room -= size;
	}
	return from.filter((clause) => kept.has(clause));
}
/** The clauses as one line, each project named once. */
function join(clauses: Clause[]) {
	const by = Map.groupBy(clauses, (clause) => clause.project);
	const parts = [...by].map(([project, clauses]) => {
		const text = clauses.map((clause) => clause.text).join(', ');
		return project === 'home' || text.startsWith(project) ? text : `${project}: ${text}`;
	});
	return `${parts.join('; ')}.`;
}

const summaries: SummaryRow[] = [];
let below = clauses.map((clause) => [clause]);
for (let size = 2; size <= MEMORIES; size *= 2) {
	below = Array.from({ length: Math.floor(MEMORIES / size) }, (_, i) =>
		shorten([...below[i * 2]!, ...below[i * 2 + 1]!])
	);
	for (const [i, clauses] of below.entries()) {
		const lo = i * size;
		if (WAITING.has(`${lo}-${size}`)) continue;
		const [, , at, origin] = memories[lo + size - 1]!;
		summaries.push([lo, size, at! + between(4, 40) * 1000, origin, join(clauses)]);
	}
}

export const demo: Rows = {
	bank: 'default',
	epoch: 0,
	mark: memories.length + summaries.length,
	knobs: { wake_lines: 96, entry_bytes: BYTES, part_bytes: 20_000, part_lines: 500 },
	...{ origins, memories, summaries }
};
if (import.meta.main) console.log(JSON.stringify(demo));
