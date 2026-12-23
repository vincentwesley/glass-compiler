import '@glass/ui/fonts';
import '@glass/ui/styles/tokens.css';
import '@glass/ui/styles/base.css';
import '@glass/ui/styles/components.css';
import '@glass/ui/styles/panel.css';
import '@glass/ui/styles/debugger.css';
import '../console.css';
import './gameboy.css';
import '@glass/ui/styles/credits.css';
import '@glass/ui/brand/logo.css';
import '@glass/ui/brand/logo-resize';
import '@glass/ui/credits';

import { byId, h, prefersReducedMotion } from '@glass/ui/dom';
import { mountThemeToggle } from '@glass/ui/theme';
import { mountTour } from '@glass/ui/tour';
import wasmUrl from '../../generated/glass_console.wasm?url';
import { decodeGb, hex } from './disasm';
import { GameBoy, cssColour, rgb555, type GbState } from './machine';

const W = 160;
const H = 144;
const FRAME_MS = 1000 / 59.73;

interface Cart {
  id: string;
  file: string;
  title: string;
  credit: string;
  blurb: string;
  controls: string;
}

const CARTS: Cart[] = [
  {
    id: 'life',
    file: '../gb/life.gb',
    title: "Conway's Life",
    credit: 'by NovaSquirrel (2018), zlib licence',
    blurb: 'Cells live, die and are born on a 64×64 grid of 2×2-pixel tiles, redrawn into the background map every generation.',
    controls: 'Arrows move the cursor, A (X key) toggles a cell, Start (Enter) runs or pauses, Select (Shift) for the menu.',
  },
  {
    id: 'acid2',
    file: '../gb/dmg-acid2.gb',
    title: 'dmg-acid2',
    credit: 'by Matt Currie (2020), MIT licence',
    blurb: 'A test picture built from every trick the picture processor has: window, sprite priorities, flips, 8×16 sprites, palettes. Click its pixels to see which layer drew each one.',
    controls: 'No controls: it draws one picture.',
  },
  {
    id: 'cgb-acid2',
    file: '../gb/cgb-acid2.gbc',
    title: 'cgb-acid2 (Game Boy Color)',
    credit: 'by Matt Currie (2020), MIT licence',
    blurb: 'The Game Boy Color version: eight colour palettes, a second VRAM bank, flipped background tiles and the colour machine’s own priority rules. Click a pixel to see its palette and colour.',
    controls: 'No controls: it draws one picture.',
  },
];

const BUTTONS: { bit: number; label: string; key: string; keys: string[] }[] = [
  { bit: 4, label: '↑', key: 'Up', keys: ['ArrowUp'] },
  { bit: 2, label: '←', key: 'Left', keys: ['ArrowLeft'] },
  { bit: 1, label: '→', key: 'Right', keys: ['ArrowRight'] },
  { bit: 8, label: '↓', key: 'Down', keys: ['ArrowDown'] },
  { bit: 32, label: 'B', key: 'Z', keys: ['z'] },
  { bit: 16, label: 'A', key: 'X', keys: ['x'] },
  { bit: 64, label: 'Select', key: 'Shift', keys: ['Shift'] },
  { bit: 128, label: 'Start', key: 'Enter', keys: ['Enter'] },
];

const LAYERS = ['background', 'window', 'sprite', 'no layer (the LCD or both layers are off)', 'not known after stepping back (run a frame to trace it again)'];

async function start() {
  document.documentElement.classList.add('js');
  const status = byId('machine-status');
  let gb: GameBoy;
  try {
    gb = await GameBoy.fromBytes(await (await fetch(wasmUrl)).arrayBuffer());
  } catch (e) {
    status.textContent = `The machine could not start: ${(e as Error).message}`;
    return;
  }

  let cart: Cart | null = CARTS[0]!;
  let running = false;
  let state: GbState | null = null;
  let prev: GbState | null = null;
  let picked: { x: number; y: number } | null = null;
  let held = 0;

  // ------------------------------------------------------------ screen
  const canvas = byId<HTMLCanvasElement>('screen');
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext('2d')!;
  const img = ctx.createImageData(W, H);
  const shadesFromTheme = () => {
    // Four greens from the house palette: lightest is shade 0.
    const light = document.documentElement.dataset.theme === 'light';
    return light
      ? [[0xe8, 0xf6, 0xed], [0x8f, 0xd6, 0xb0], [0x2f, 0x7a, 0x56], [0x11, 0x15, 0x0e]]
      : [[0xc9, 0xf5, 0xdf], [0x4f, 0xe0, 0xa0], [0x24, 0x6e, 0x4f], [0x0b, 0x0e, 0x09]];
  };
  let shades = shadesFromTheme();
  new MutationObserver(() => {
    shades = shadesFromTheme();
    draw();
  }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  function draw() {
    if (state?.cgb) {
      // The Game Boy Color: its own 15-bit colours.
      const rgb = gb.rgb();
      for (let i = 0; i < W * H; i++) {
        const [r, g, b] = rgb555(rgb[i]!);
        img.data[i * 4] = r;
        img.data[i * 4 + 1] = g;
        img.data[i * 4 + 2] = b;
        img.data[i * 4 + 3] = 255;
      }
    } else {
      const s = gb.screen();
      for (let i = 0; i < W * H; i++) {
        const c = shades[s[i]!]!;
        img.data[i * 4] = c[0]!;
        img.data[i * 4 + 1] = c[1]!;
        img.data[i * 4 + 2] = c[2]!;
        img.data[i * 4 + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);
    if (picked) {
      ctx.strokeStyle = getComputedStyle(document.documentElement).getPropertyValue('--peach').trim() || '#e9a07f';
      ctx.lineWidth = 0.5;
      ctx.strokeRect(picked.x - 0.75, picked.y - 0.75, 2.5, 2.5);
    }
  }

  const explainEl = byId('pixel-explain');
  function renderPick() {
    if (!picked) {
      explainEl.replaceChildren(h('span', { class: 'muted' }, 'Click a pixel to see which layer, tile or sprite drew it.'));
      return;
    }
    const { x, y } = picked;
    const p = gb.pixel(x, y);
    const cgb = !!state?.cgb;
    const parts: (string | Node)[] = [cgb ? `Pixel (${x}, ${y}) is ${cssColour(p.rgb)}. ` : `Pixel (${x}, ${y}) is shade ${p.shade}. `];
    if (p.layer <= 2) {
      parts.push(`It comes from the ${LAYERS[p.layer]}: `);
      if (p.layer === 2) parts.push(`sprite ${p.sprite} (OAM ${hex(0xfe00 + p.sprite! * 4, 4)}), `);
      const kind = p.layer === 2 ? 'sprite' : 'background';
      parts.push(`tile ${hex(p.tile!)} whose data is at `, h('code', null, hex(p.tileAddr!, 4)), cgb ? ` in VRAM bank ${p.bank}` : '', `, row ${p.row}, column ${p.col}: colour ${p.color}, `);
      parts.push(cgb ? `which ${kind} palette ${p.palette} turns into ${cssColour(p.rgb)}.` : `which the ${kind} palette turns into shade ${p.shade}.`);
    } else parts.push(`It comes from ${LAYERS[p.layer]}.`);
    explainEl.replaceChildren(...parts);
    renderTiles(p.layer <= 2 ? p.tileAddr! : -1, p.bank ?? 0);
  }
  const pickAt = (x: number, y: number) => {
    picked = { x, y };
    renderPick();
    draw();
  };
  canvas.addEventListener('click', (e) => {
    const r = canvas.getBoundingClientRect();
    pickAt(Math.min(W - 1, Math.floor(((e.clientX - r.left) / r.width) * W)), Math.min(H - 1, Math.floor(((e.clientY - r.top) / r.height) * H)));
  });
  canvas.addEventListener('keydown', (e) => {
    const p = picked ?? { x: 0, y: 0 };
    const m = ({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] } as Record<string, [number, number]>)[e.key];
    if (m) {
      e.preventDefault();
      e.stopPropagation();
      pickAt((p.x + m[0] + W) % W, (p.y + m[1] + H) % H);
    }
  });

  // ------------------------------------------------------------ tiles and sprites
  const tiles = byId<HTMLCanvasElement>('tiles');
  tiles.width = 128;
  tiles.height = 192;
  const tctx = tiles.getContext('2d')!;
  let timg = tctx.createImageData(128, 192);
  function renderTiles(mark = -1, markBank = 0) {
    const v = gb.vram();
    // 384 tiles at 8000–97FF, 16 to a row, in the background palette's raw colours;
    // on the Game Boy Color, bank 1's 384 below bank 0's.
    const banks = state?.cgb ? 2 : 1;
    if (tiles.height !== 192 * banks) {
      tiles.height = 192 * banks;
      timg = tctx.createImageData(128, 192 * banks);
    }
    for (let t = 0; t < 384 * banks; t++) {
      const tx = (t % 16) * 8;
      const ty = Math.floor(t / 16) * 8;
      for (let row = 0; row < 8; row++) {
        // Bank 1 starts 8 KiB in.
        const at = t < 384 ? t * 16 : 0x2000 + (t - 384) * 16;
        const lo = v[at + row * 2]!;
        const hi = v[at + row * 2 + 1]!;
        for (let col = 0; col < 8; col++) {
          const c = ((lo >> (7 - col)) & 1) | (((hi >> (7 - col)) & 1) << 1);
          const sh = shades[c]!;
          const i = ((ty + row) * 128 + tx + col) * 4;
          timg.data[i] = sh[0]!;
          timg.data[i + 1] = sh[1]!;
          timg.data[i + 2] = sh[2]!;
          timg.data[i + 3] = 255;
        }
      }
    }
    tctx.putImageData(timg, 0, 0);
    if (mark >= 0x8000) {
      const t = Math.floor((mark - 0x8000) / 16) + (markBank ? 384 : 0);
      tctx.strokeStyle = getComputedStyle(document.documentElement).getPropertyValue('--peach').trim() || '#e9a07f';
      tctx.lineWidth = 1;
      tctx.strokeRect((t % 16) * 8 + 0.5, Math.floor(t / 16) * 8 + 0.5, 7, 7);
      byId('tile-note').textContent = `Outlined: tile at ${hex(mark - ((mark - 0x8000) % 16), 4)}${banks > 1 ? ` in bank ${markBank}` : ''}, the one the picked pixel came from.`;
    } else
      byId('tile-note').textContent =
        banks > 1 ? 'All 768 tiles in video RAM (8000–97FF), bank 0 above bank 1, drawn with colours 0–3.' : 'All 384 tiles in video RAM (8000–97FF), drawn with colours 0–3.';
  }
  const oamEl = byId('oam');
  function renderOam() {
    const o = gb.oam();
    const rows: HTMLElement[] = [];
    for (let s = 0; s < 40; s++) {
      const y = o[s * 4]!;
      const x = o[s * 4 + 1]!;
      const visible = y > 0 && y < 160 && x > 0 && x < 168;
      if (!visible) continue;
      const attr = o[s * 4 + 3]!;
      rows.push(
        h(
          'tr',
          null,
          h('td', null, String(s)),
          h('td', null, String(x - 8)),
          h('td', null, String(y - 16)),
          h('td', null, hex(o[s * 4 + 2]!)),
          h(
            'td',
            null,
            [attr & 0x80 ? 'behind' : '', attr & 0x40 ? 'Y-flip' : '', attr & 0x20 ? 'X-flip' : '', state?.cgb ? `palette ${attr & 7}${attr & 8 ? ' bank 1' : ''}` : attr & 0x10 ? 'OBP1' : 'OBP0'].filter(Boolean).join(' '),
          ),
        ),
      );
    }
    oamEl.replaceChildren(
      rows.length
        ? h('table', { class: 'oam-table' }, h('thead', null, h('tr', null, ...['#', 'x', 'y', 'tile', 'flags'].map((t) => h('th', { scope: 'col' }, t)))), h('tbody', null, ...rows))
        : h('p', { class: 'small muted' }, 'No sprites on screen.'),
    );
  }

  // ------------------------------------------------------------ CPU, PPU, memory, code
  const cpuEl = byId('cpu');
  const ppuEl = byId('ppu');
  const cell = (name: string, value: string, changed = false, title = '') =>
    h('div', { class: `reg${changed ? ' is-changed' : ''}`, ...(title ? { title } : {}) }, h('span', { class: 'reg-name' }, name), h('span', { class: 'reg-val' }, value));
  function renderCpu() {
    const s = state!;
    const p = prev;
    const pair = (a: number, b: number) => hex((a << 8) | b, 4);
    const ch = (k: keyof GbState) => !!p && p[k] !== s[k];
    const flag = (bit: number, n: string) => h('span', { class: `flag${s.f & bit ? ' is-on' : ''}` }, n);
    cpuEl.replaceChildren(
      h(
        'div',
        { class: 'reg-grid' },
        cell('AF', pair(s.a, s.f), ch('a') || ch('f')),
        cell('BC', pair(s.b, s.c), ch('b') || ch('c')),
        cell('DE', pair(s.d, s.e), ch('d') || ch('e')),
        cell('HL', pair(s.h, s.l), ch('h') || ch('l')),
        cell('SP', hex(s.sp, 4), ch('sp')),
        cell('PC', hex(s.pc, 4)),
        cell('IE', hex(s.ie), false, 'interrupts enabled: VBlank, STAT, timer, serial, joypad'),
        cell('IF', hex(s.if & 0x1f), ch('if'), 'interrupts requested'),
      ),
      h('p', { class: 'flags' }, h('span', { class: 'pixel-label' }, 'flags'), ' ', flag(0x80, 'Z'), flag(0x40, 'N'), flag(0x20, 'H'), flag(0x10, 'C'), ` · IME ${s.ime ? 'on' : 'off'}${s.halted ? ' · HALT' : ''}`),
      h('div', { class: 'reg-grid' }, cell('DIV', hex(s.div), false, 'the divider: the top byte of a counter that runs at 16384 Hz'), cell('TIMA', hex(s.tima)), cell('TMA', hex(s.tma)), cell('TAC', hex(s.tac & 7))),
    );
    const lcdc = s.lcdc;
    const bit = (b: number, on: string, off = '') => (lcdc & (1 << b) ? on : off);
    const pal = (v: number, name: string) =>
      h('span', { class: 'pal', title: `${name} = ${hex(v)}` }, h('span', { class: 'pixel-label' }, name), ...[0, 1, 2, 3].map((c) => h('span', { class: `sw sw-${(v >> (c * 2)) & 3}`, 'aria-hidden': 'true' })));
    ppuEl.replaceChildren(
      h('p', { class: 'small' }, `LCD ${bit(7, 'on', 'off')} · mode ${s.mode} (${['H-blank', 'V-blank', 'OAM scan', 'drawing'][s.mode]}) · LY ${s.ly} · LYC ${s.lyc}`),
      h('p', { class: 'small' }, `Background ${bit(0, 'on', 'off')} at map ${bit(3, '9C00', '9800')}, tiles ${bit(4, '8000', '8800')}; window ${bit(5, `on at map ${bit(6, '9C00', '9800')}`, 'off')}; sprites ${bit(1, `on, ${bit(2, '8×16', '8×8')}`, 'off')}.`),
      h('p', { class: 'small' }, `Scroll (${s.scx}, ${s.scy}) · window at (${s.wx - 7}, ${s.wy})`),
      s.cgb ? cgbPalettes(s) : h('p', { class: 'pals' }, pal(s.bgp, 'BGP'), pal(s.obp0, 'OBP0'), pal(s.obp1, 'OBP1')),
    );
    byId('frame-meta').textContent = `frame ${s.frame} · ${s.steps.toLocaleString('en-GB')} instructions`;
  }

  /** The Game Boy Color's 16 palettes, drawn on a canvas: background 0–7 on the left, sprites on the right. */
  function cgbPalettes(s: GbState): HTMLElement {
    const c = h('canvas', { class: 'cgb-pals', width: '9', height: '8', role: 'img', 'aria-label': 'The eight background palettes (left) and eight sprite palettes (right), four colours each' }) as HTMLCanvasElement;
    const pctx = c.getContext('2d')!;
    for (let p = 0; p < 8; p++)
      for (let i = 0; i < 4; i++) {
        pctx.fillStyle = cssColour(s.bgPal[p * 4 + i]!);
        pctx.fillRect(i, p, 1, 1);
        pctx.fillStyle = cssColour(s.obPal[p * 4 + i]!);
        pctx.fillRect(5 + i, p, 1, 1);
      }
    return h('figure', { class: 'cgb-pals-fig' }, c, h('figcaption', { class: 'small muted' }, `Palettes: background 0–7 (left), sprites 0–7 (right).${s.doubleSpeed ? ' Double speed.' : ''} VRAM bank ${s.vbk}.`));
  }

  const codeEl = byId('code');
  const helpEl = byId('code-help');
  function renderCode() {
    const s = state!;
    const mem = gb.memory(s.pc, 64);
    const at = (a: number) => {
      const off = (a - s.pc) & 0xffff;
      return off < mem.length ? mem[off]! : gb.memory(a, 1)[0]!;
    };
    const rows: HTMLElement[] = [];
    let a = s.pc;
    for (let i = 0; i < 22; i++) {
      const ins = decodeGb(at, a);
      const bytes = Array.from({ length: ins.len }, (_, k) => hex(at((a + k) & 0xffff))).join(' ');
      rows.push(h('div', { class: `crow${i === 0 ? ' is-exec' : ''}`, ...(i === 0 ? { 'aria-current': 'step' } : {}) }, h('span', { class: 'addr' }, hex(a, 4)), h('span', { class: 'bytes' }, bytes), h('span', { class: 'op' }, ins.text)));
      a = (a + ins.len) & 0xffff;
    }
    codeEl.replaceChildren(...rows);
    const last = s.last;
    helpEl.replaceChildren(
      h('strong', null, 'Next: '),
      h('code', null, decodeGb(at, s.pc).text),
      last ? ` · last memory access: ${last.write ? 'wrote' : 'read'} ${hex(last.value)} ${last.write ? 'to' : 'from'} ${hex(last.addr, 4)}` : '',
    );
  }

  const memEl = byId('memory');
  let memView: 'pc' | 'hl' | 'sp' | 'io' = 'hl';
  function renderMemory() {
    const s = state!;
    const base = memView === 'pc' ? s.pc : memView === 'sp' ? s.sp : memView === 'io' ? 0xff00 : (s.h << 8) | s.l;
    const from = Math.max(0, Math.min(0x10000 - 128, (base & ~0xf) - 32));
    const bytes = gb.memory(from, 128);
    const rows: HTMLElement[] = [];
    for (let r = 0; r < 128; r += 16) {
      const cells: HTMLElement[] = [];
      for (let k = 0; k < 16; k++) {
        const addr = from + r + k;
        const cls = ['mb'];
        if (addr === base) cls.push('is-i');
        if (s.last && s.last.addr === addr) cls.push(s.last.write ? 'is-write' : 'is-read');
        cells.push(h('span', { class: cls.join(' ') }, hex(bytes[r + k]!)));
      }
      rows.push(h('div', { class: 'mrow' }, h('span', { class: 'addr' }, hex(from + r, 4)), ...cells));
    }
    memEl.replaceChildren(...rows);
  }
  for (const v of ['pc', 'hl', 'sp', 'io'] as const) {
    byId(`mem-${v}`).addEventListener('click', () => {
      memView = v;
      for (const b of document.querySelectorAll('.mem-tools .btn')) b.setAttribute('aria-pressed', String(b.id === `mem-${v}`));
      renderMemory();
    });
  }

  // ------------------------------------------------------------ sound (off until asked for)
  let audio: { ctx: AudioContext; next: number } | null = null;
  let soundOn = false;
  const soundBtn = byId<HTMLButtonElement>('sound');
  soundBtn.addEventListener('click', () => {
    soundOn = !soundOn;
    soundBtn.setAttribute('aria-pressed', String(soundOn));
    soundBtn.textContent = soundOn ? 'Sound: on' : 'Sound: off';
    if (soundOn && !audio) audio = { ctx: new AudioContext({ sampleRate: 48000 }), next: 0 };
  });
  let muted = 0;
  const meters = byId('channels');
  const names = ['Square 1 (sweep)', 'Square 2', 'Wave', 'Noise'];
  const meterEls = names.map((n, i) => {
    const bar = h('span', { class: 'meter-bar' });
    const box = h('input', { type: 'checkbox', id: `ch-${i}`, checked: '' }) as HTMLInputElement;
    box.checked = true;
    box.addEventListener('change', () => {
      muted = box.checked ? muted & ~(1 << i) : muted | (1 << i);
      gb.mute(muted);
    });
    meters.append(h('label', { class: 'channel', for: `ch-${i}` }, box, h('span', { class: 'ch-name' }, n), h('span', { class: 'meter', 'aria-hidden': 'true' }, bar)));
    return bar;
  });
  function playAudio() {
    const samples = gb.audio();
    if (!soundOn || !audio || !running || samples.length < 2) return;
    const n = samples.length / 2;
    const buf = audio.ctx.createBuffer(2, n, 48000);
    const l = buf.getChannelData(0);
    const r = buf.getChannelData(1);
    for (let i = 0; i < n; i++) {
      l[i] = samples[i * 2]!;
      r[i] = samples[i * 2 + 1]!;
    }
    const src = audio.ctx.createBufferSource();
    src.buffer = buf;
    src.connect(audio.ctx.destination);
    const now = audio.ctx.currentTime;
    if (audio.next < now || audio.next > now + 0.25) audio.next = now + 0.05;
    src.start(audio.next);
    audio.next += buf.duration;
  }

  // ------------------------------------------------------------ buttons
  const pad = byId('gb-pad');
  const btnEls = new Map<number, HTMLButtonElement>();
  const setHeld = (mask: number) => {
    held = mask;
    gb.buttons(held);
    for (const [bit, el] of btnEls) el.setAttribute('aria-pressed', String((held & bit) !== 0));
  };
  for (const b of BUTTONS) {
    const el = h('button', { type: 'button', class: `gbkey gbkey-${b.key.toLowerCase()}`, 'aria-pressed': 'false', title: `${b.label} (keyboard ${b.key})` }, b.label);
    el.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      el.setPointerCapture(e.pointerId);
      setHeld(held | b.bit);
    });
    el.addEventListener('pointerup', () => setHeld(held & ~b.bit));
    el.addEventListener('pointercancel', () => setHeld(held & ~b.bit));
    btnEls.set(b.bit, el);
    pad.append(el);
  }
  const typing = (t: EventTarget | null) => t instanceof HTMLElement && (t.matches('input, select, textarea, canvas') || t.isContentEditable);
  const onKey = (down: boolean) => (e: KeyboardEvent) => {
    if (typing(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
    const b = BUTTONS.find((x) => x.keys.includes(e.key.length === 1 ? e.key.toLowerCase() : e.key));
    if (!b) return;
    e.preventDefault();
    setHeld(down ? held | b.bit : held & ~b.bit);
  };
  document.addEventListener('keydown', onKey(true));
  document.addEventListener('keyup', onKey(false));
  window.addEventListener('blur', () => setHeld(0));

  /** The cartridge clock as "clock day 3, 04:05:06" (and "stopped" while halted). */
  function clock(r: number[]): string {
    const two = (n: number) => String(n).padStart(2, '0');
    const day = r[3]! | ((r[4]! & 1) << 8);
    return `clock day ${day}, ${two(r[2]!)}:${two(r[1]!)}:${two(r[0]!)}${r[4]! & 0x40 ? ' (stopped)' : ''}`;
  }

  // ------------------------------------------------------------ status and the loop
  const errorEl = byId('machine-error');
  function renderStatus() {
    const s = state;
    status.replaceChildren(
      h('span', { class: `badge ${s?.error ? 'badge-err' : running ? 'badge-run' : 'badge-off'}` }, s?.error ? 'Stopped' : running ? 'Running' : 'Paused'),
      ' ',
      cart ? cart.title : `"${s?.title ?? ''}"`,
      s ? ` · ${s.mbc === 'None' ? 'no MBC' : s.mbc}` : '',
      s?.rtc ? ` · ${clock(s.rtc)}` : '',
    );
    errorEl.hidden = !s?.error;
    errorEl.textContent = s?.error ?? '';
    byId<HTMLButtonElement>('back').disabled = !s || s.back === 0;
    byId<HTMLButtonElement>('back-second').disabled = !s || s.back === 0;
  }
  function refresh(full = true) {
    prev = state;
    state = gb.state();
    draw();
    meterEls.forEach((bar, i) => bar.style.setProperty('--level', String(state!.levels[i]! / 15)));
    if (full) {
      renderCpu();
      renderCode();
      renderMemory();
      renderOam();
      if (picked) renderPick();
      else renderTiles();
    }
    renderStatus();
  }
  const runBtn = byId<HTMLButtonElement>('run');
  let last = 0;
  let carry = 0;
  let frameNo = 0;
  function setRunning(on: boolean) {
    running = on && !state?.error;
    runBtn.textContent = running ? 'Pause' : 'Run';
    last = performance.now();
    carry = 0;
    if (running) requestAnimationFrame(tick);
    refresh();
  }
  function tick(now: number) {
    if (!running) return;
    carry += now - last;
    last = now;
    const n = Math.min(3, Math.floor(carry / FRAME_MS));
    carry -= n * FRAME_MS;
    if (carry > FRAME_MS * 3) carry = 0;
    if (n > 0) {
      gb.frames(n);
      playAudio();
      // The panels redraw every few frames; the screen every frame.
      refresh(++frameNo % 4 === 0);
      if (state?.error) setRunning(false);
    }
    requestAnimationFrame(tick);
  }
  runBtn.addEventListener('click', () => setRunning(!running));
  byId('step').addEventListener('click', () => {
    running = false;
    gb.step();
    setRunning(false);
  });
  byId('frame').addEventListener('click', () => {
    running = false;
    gb.frames(1);
    setRunning(false);
  });
  byId('back').addEventListener('click', () => {
    running = false;
    gb.back(0);
    setRunning(false);
  });
  byId('back-second').addEventListener('click', () => {
    running = false;
    gb.back(60);
    setRunning(false);
  });
  byId('reset').addEventListener('click', () => {
    gb.reset();
    picked = null;
    renderPick();
    refresh();
  });

  // ------------------------------------------------------------ cartridges
  const select = byId<HTMLSelectElement>('rom');
  const about = byId('rom-about');
  for (const c of CARTS) select.append(h('option', { value: c.id }, c.title));
  function load(rom: Uint8Array, c: Cart | null, autoplay: boolean) {
    cart = c;
    const err = gb.load(rom);
    picked = null;
    state = null;
    if (err) {
      about.textContent = err;
      return;
    }
    if (c) about.replaceChildren(h('strong', null, c.title), ` ${c.credit}. ${c.blurb} `, h('span', { class: 'controls' }, h('span', { class: 'pixel-label' }, 'keys'), ' ', c.controls));
    else about.textContent = `Your own cartridge: ${rom.length.toLocaleString('en-GB')} bytes.`;
    renderPick();
    setRunning(autoplay);
  }
  async function loadCart(id: string, autoplay: boolean) {
    const c = CARTS.find((x) => x.id === id)!;
    load(new Uint8Array(await (await fetch(c.file)).arrayBuffer()), c, autoplay);
  }
  select.addEventListener('change', () => {
    if (select.value) void loadCart(select.value, true);
  });
  byId<HTMLInputElement>('rom-file').addEventListener('change', async (e) => {
    const input = e.target as HTMLInputElement;
    const f = input.files?.[0];
    if (!f) return;
    // Clear the picker, or choosing the same file again later (say after an example) does nothing.
    input.value = '';
    const own = select.querySelector('option[value=""]') ?? h('option', { value: '' }, 'Your file');
    if (!own.isConnected) select.prepend(own);
    select.value = '';
    load(new Uint8Array(await f.arrayBuffer()), null, true);
  });

  mountThemeToggle(byId<HTMLButtonElement>('theme-toggle'));
  mountTour({
    steps: [
      { target: 'panel-screen', title: 'A Game Boy', text: 'The original 1989 handheld, or the 1998 Game Boy Color when a cartridge asks for it: a CPU, a picture processor, four sound channels. Play with the arrow keys, X, Z, Enter and Shift. Click any pixel to see the tile or sprite it came from.' },
      { target: 'panel-code', title: 'The program', text: 'The next instructions, decoded from memory as the CPU will read them. Step one instruction at a time, and back.' },
      { target: 'panel-cpu', title: 'CPU and timer', text: 'The registers, the flags, the interrupt switches and the timer. Values that just changed are marked.' },
      { target: 'panel-video', title: 'The picture processor', text: 'Its settings, palettes, every tile in video RAM and the sprites on screen. The picked pixel’s tile is outlined.' },
      { target: 'panel-grade', title: 'Graded for real', text: "Blargg's and Mooneye's test ROMs, dmg-acid2 and cgb-acid2, run headless on both machines. What fails is listed with the reason." },
    ],
    startButton: byId<HTMLButtonElement>('tour-start'),
    doneKey: 'glass-gameboy-tour-done',
  });

  await loadCart(CARTS[0]!.id, !prefersReducedMotion());
  if (prefersReducedMotion()) {
    gb.frames(60);
    refresh();
  }
  Object.defineProperty(window, '__glass', { value: { get state() { return state; }, gb } });
}

void start();
