// One source of truth for the Glass series site: where each page lives, what it
// is, and whether it exists yet. Read by every Vite build, the hub, the site
// assembly script and the tests. See docs/DECISIONS.md S2 and S5.

/** The GitHub Pages project site. Change only together with docs/NEEDS-VIN.md (custom domain). */
export const SITE = {
  origin: 'https://vincentwesley.github.io',
  /** Every page lives under this path. */
  base: '/glass-compiler/',
  repo: 'https://github.com/vincentwesley/glass-compiler',
  name: 'Glass',
  tagline: 'Computers you can see through.',
};

/** The hub's own path under SITE.base. */
export const HUB_PATH = 'series/';

/**
 * The members, in pipeline order.
 * - path: where the app lives under SITE.base ('' = the site root, kept for Glass Compiler's old links)
 * - status: 'live' (built, deployed, graded) or 'planned' (a dashed tile on the hub, no link)
 * - pkg: the workspace folder whose dist/ is deployed at `path` (live members only)
 */
export const MEMBERS = [
  {
    slug: 'compiler',
    name: 'Glass Compiler',
    status: 'live',
    path: '',
    pkg: 'packages/compiler',
    milestone: 'M1',
    summary: 'Pane, a tiny language, compiled in front of you: tokens, a syntax tree, bytecode, a stack VM and a real WebAssembly module, every stage linked.',
    gradedBy: 'Unit tests on the lexer, parser, compiler and VM, plus browser checks with axe.',
  },
  {
    slug: 'wasm',
    name: 'Glass Wasm',
    status: 'live',
    path: 'wasm/',
    pkg: 'packages/wasm',
    milestone: 'M2',
    summary: 'A WebAssembly VM written from scratch in Rust, with a debugger for its value stack, locals, linear memory and call frames, and an x86-64 JIT in its command-line build.',
    gradedBy: 'The official WebAssembly spec testsuite, pass count per .wast file, interpreted and again with the JIT.',
  },
  {
    slug: 'small-c',
    name: 'Small C',
    status: 'live',
    path: 'small-c/',
    pkg: 'packages/small-c',
    milestone: 'M4',
    summary: 'A compiler for most of C, in the spirit of chibicc: tokens, a typed syntax tree and a real WebAssembly module, with printf and malloc written in C. Its programs run in Glass Wasm.',
    gradedBy: 'c-testsuite: 220 programs from tcc and scc, run on two engines, with anything that does not pass listed and explained.',
  },
  {
    slug: 'console',
    name: 'Glass Console',
    status: 'live',
    path: 'console/',
    pkg: 'packages/console',
    milestone: 'M5',
    summary: 'A CHIP-8 and a Game Boy written from scratch in Rust: play, watch the CPU, memory, tiles, sprites and sound channels, step backwards, and click any pixel to see where it came from.',
    gradedBy: "Timendus's CHIP-8 test suite (screens compared with its pictures); Blargg's, Mooneye's and dmg-acid2 test ROMs for the Game Boy.",
  },
  {
    slug: 'kernel',
    name: 'Glass Kernel',
    status: 'live',
    path: 'kernel/',
    pkg: 'packages/kernel',
    milestone: 'M6',
    summary: 'A RISC-V computer written from scratch in Rust, and Glass OS on it: a small Unix-like kernel in C with processes, page tables, system calls, files and a shell. Pane and C programs run inside it as WebAssembly, on Glass Wasm compiled for RISC-V.',
    gradedBy: 'The official riscv-tests (RV32IMA, machine and supervisor mode, user programs under Sv32 paging), and known answers for every Glass OS system call.',
  },
  {
    slug: 'tools',
    name: 'Glass Language Tools',
    status: 'live',
    path: 'tools/',
    pkg: 'packages/tools',
    milestone: 'M7',
    summary: 'A language server for Pane, written over LSP by hand: errors as you type, hover, go to definition, references, rename, outline, completion and formatting. A VS Code extension, and a playground that shows every message.',
    gradedBy: 'Known-answer LSP sessions: the server is run as an editor runs it, and every message it sends back is checked.',
  },
];

/** Absolute URL path of a member's app, e.g. '/glass-compiler/' or '/glass-compiler/wasm/'. */
export const appPath = (member) => `${SITE.base}${member.path}`;
/** Absolute URL path of a member's hub page. */
export const hubPagePath = (member) => `${SITE.base}${HUB_PATH}${member.slug}/`;
