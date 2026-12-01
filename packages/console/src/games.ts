// The CHIP-8 programs bundled with Glass Console, all from the CHIP-8 Archive
// (https://github.com/JohnEarnest/chip8Archive, commit 761e3ff), which places
// every program in it under CC0 1.0. Settings come from the archive's own
// metadata (Octo's options), translated to Glass Console's quirks.

export interface Quirks {
  vfReset: boolean;
  memoryIncrement: boolean;
  displayWait: boolean;
  clipping: boolean;
  shiftUsesVy: boolean;
  jumpV0: boolean;
}

/** The COSMAC VIP's behaviour (what the test suite checks for CHIP-8). */
export const VIP: Quirks = { vfReset: true, memoryIncrement: true, displayWait: true, clipping: true, shiftUsesVy: true, jumpV0: true };

/** Octo's defaults, which most archive programs were written for (every Octo quirk off). */
export const OCTO: Quirks = { vfReset: false, memoryIncrement: true, displayWait: false, clipping: false, shiftUsesVy: true, jumpV0: true };

export const quirkBits = (q: Quirks) =>
  [q.vfReset, q.memoryIncrement, q.displayWait, q.clipping, q.shiftUsesVy, q.jumpV0].reduce((acc, on, i) => acc | ((on ? 1 : 0) << i), 0);

export interface Game {
  id: string;
  title: string;
  authors: string[];
  year: string;
  blurb: string;
  /** How to play, in this page's keys. */
  controls: string;
  /** Instructions per frame (Octo's "tickrate"). */
  ipf: number;
  quirks: Quirks;
}

export const GAMES: Game[] = [
  {
    id: 'br8kout',
    title: 'Br8kout',
    authors: ['SharpenedSpoon'],
    year: '2014',
    blurb: "You can't even imagine how amazing this breakout clone is!",
    controls: 'A and D move the paddle.',
    ipf: 7,
    quirks: OCTO,
  },
  {
    id: 'snek',
    title: 'Snek',
    authors: ['John Earnest'],
    year: '2021',
    blurb: 'Minimalist Snake in 65 bytes. Every one of them is in the memory panel.',
    controls: 'W A S D steer.',
    ipf: 1000,
    quirks: OCTO,
  },
  {
    id: 'superpong',
    title: 'Super Pong',
    authors: ['offstatic'],
    year: '2021',
    blurb: 'A fast pong-like with a paddle on each axis.',
    controls: 'W and S move one paddle, A and D the other; E clears the screen.',
    ipf: 30,
    quirks: OCTO,
  },
  {
    id: 'chipquarium',
    title: 'Chipquarium',
    authors: ['mattmik'],
    year: '2016',
    blurb: 'A CHIP-8 fish tank simulator, written for the COSMAC VIP’s quirks.',
    controls: 'V feeds, 4 cleans the tank, R puts the fish to sleep, C plays rock-paper-scissors, F shows its stats.',
    ipf: 15,
    quirks: { ...OCTO, vfReset: true, clipping: true, displayWait: true },
  },
  {
    id: 'mini-lights-out',
    title: 'Mini Lights Out',
    authors: ['tobiasvl'],
    year: '2019',
    blurb: 'Turn the lights out. Each key toggles a light and its neighbours.',
    controls: 'The sixteen keys (1 2 3 4, Q W E R, A S D F, Z X C V) are the sixteen lights.',
    ipf: 7,
    quirks: OCTO,
  },
  {
    id: 'caveexplorer',
    title: 'Cave Explorer',
    authors: ['John Earnest'],
    year: '2014',
    blurb: 'Do you have what it takes to be a Cave Explorer?',
    controls: 'W A S D move on the map. In a level, A and D move, E picks up or puts down a block, Q restarts.',
    ipf: 20,
    quirks: OCTO,
  },
  {
    id: 'octojam1title',
    title: 'Octojam 1 title',
    authors: ['John Earnest'],
    year: '2014',
    blurb: 'The greeting card for the first Octojam: watch the sprites being drawn one Dxyn at a time.',
    controls: 'Just watch.',
    ipf: 7,
    quirks: OCTO,
  },
];

/** The CHIP-8 keypad, laid out as on the COSMAC VIP, and the keyboard keys that press it (as in Octo). */
export const KEYPAD: { chip8: number; key: string }[] = [
  { chip8: 0x1, key: '1' },
  { chip8: 0x2, key: '2' },
  { chip8: 0x3, key: '3' },
  { chip8: 0xc, key: '4' },
  { chip8: 0x4, key: 'q' },
  { chip8: 0x5, key: 'w' },
  { chip8: 0x6, key: 'e' },
  { chip8: 0xd, key: 'r' },
  { chip8: 0x7, key: 'a' },
  { chip8: 0x8, key: 's' },
  { chip8: 0x9, key: 'd' },
  { chip8: 0xe, key: 'f' },
  { chip8: 0xa, key: 'z' },
  { chip8: 0x0, key: 'x' },
  { chip8: 0xb, key: 'c' },
  { chip8: 0xf, key: 'v' },
];
