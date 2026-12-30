import '@glass/ui/fonts';
import '@glass/ui/styles/tokens.css';
import '@glass/ui/styles/base.css';
import '@glass/ui/styles/components.css';
import '@glass/ui/styles/panel.css';
import '@glass/ui/styles/debugger.css';
import './console.css';
import '@glass/ui/styles/credits.css';
import '@glass/ui/brand/logo.css';
import '@glass/ui/brand/logo-resize';
import '@glass/ui/credits';

import { byId, h, prefersReducedMotion } from '@glass/ui/dom';
import { mountThemeToggle } from '@glass/ui/theme';
import { mountTour } from '@glass/ui/tour';
import wasmUrl from '../generated/glass_console.wasm?url';
import { decode, hex } from './disasm';
import { GAMES, KEYPAD, quirkBits, VIP, type Game, type Quirks } from './games';
import { Machine, type MachineState, type PixelOrigin } from './machine';

const W = 64;
const H = 32;
const FRAME_MS = 1000 / 60;
const QUIRK_LABELS: [keyof Quirks, string, string][] = [
  ['vfReset', 'VF reset', '8xy1, 8xy2 and 8xy3 set VF to 0'],
  ['memoryIncrement', 'Memory', 'Fx55 and Fx65 move I past the registers'],
  ['displayWait', 'Display wait', 'Dxyn waits for the next frame'],
  ['clipping', 'Clipping', 'sprites stop at the screen edge instead of wrapping'],
  ['shiftUsesVy', 'Shift VY', '8xy6 and 8xyE shift VY into VX'],
  ['jumpV0', 'Jump V0', 'Bnnn adds V0 (not VX)'],
];

async function start() {
  document.documentElement.classList.add('js');
  const status = byId('machine-status');
  let machine: Machine;
  try {
    machine = await Machine.fromBytes(await (await fetch(wasmUrl)).arrayBuffer());
  } catch (e) {
    status.textContent = `The machine could not start: ${(e as Error).message}`;
    return;
  }

  // ------------------------------------------------------------ state
  let game: Game | null = GAMES[0]!;
  let quirks: Quirks = { ...game.quirks };
  let ipf = game.ipf;
  let running = false;
  // An empty machine until the first program arrives.
  machine.load(new Uint8Array(0), quirkBits(quirks), ipf);
  let state: MachineState = machine.state();
  let prevV: number[] = [];
  let picked: { x: number; y: number; origin: PixelOrigin | null } | null = null;
  let memView: 'pc' | 'i' | number = 'pc';

  // ------------------------------------------------------------ screen
  const canvas = byId<HTMLCanvasElement>('screen');
  const ctx = canvas.getContext('2d')!;
  canvas.width = W;
  canvas.height = H;
  const colours = () => {
    const css = getComputedStyle(document.documentElement);
    return { on: css.getPropertyValue('--accent').trim() || '#4fe0a0', off: css.getPropertyValue('--bg-deep').trim() || '#0b0e09', pick: css.getPropertyValue('--peach').trim() || '#e9a07f' };
  };
  let palette = colours();
  new MutationObserver(() => {
    palette = colours();
    draw();
  }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  const img = ctx.createImageData(W, H);
  const rgb = (c: string) => {
    const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})/i.exec(c);
    return m ? [parseInt(m[1]!, 16), parseInt(m[2]!, 16), parseInt(m[3]!, 16)] : [0, 0, 0];
  };
  function draw() {
    const d = machine.display();
    const on = rgb(palette.on);
    const off = rgb(palette.off);
    let lit = 0;
    for (let i = 0; i < W * H; i++) {
      const c = d[i] ? on : off;
      lit += d[i]!;
      img.data.set([c[0]!, c[1]!, c[2]!, 255], i * 4);
    }
    ctx.putImageData(img, 0, 0);
    if (picked) {
      ctx.strokeStyle = palette.pick;
      ctx.lineWidth = 0.25;
      ctx.strokeRect(picked.x + 0.125, picked.y + 0.125, 0.75, 0.75);
    }
    canvas.setAttribute('aria-label', `The 64 by 32 screen: ${lit} pixels lit. Use the arrow keys to pick a pixel, then Enter to explain it.`);
  }

  // Click a pixel (or move with the arrow keys): which instruction drew it?
  const explainEl = byId('pixel-explain');
  function pick(x: number, y: number) {
    picked = { x, y, origin: machine.pixel(x, y) };
    renderPick();
    draw();
    renderCode();
  }
  function renderPick() {
    if (!picked) {
      explainEl.replaceChildren(h('span', { class: 'muted' }, 'Click a pixel to see which instruction drew it.'));
      return;
    }
    const { x, y, origin: o } = picked;
    const lit = machine.display()[y * W + x] === 1;
    if (!o) {
      explainEl.replaceChildren(`Pixel (${x}, ${y}) is ${lit ? 'lit' : 'dark'} and no instruction has drawn it since the program started.`);
      return;
    }
    const mem = machine.memory();
    const bits = mem[(o.sprite + o.row) % 4096]!.toString(2).padStart(8, '0');
    explainEl.replaceChildren(
      `Pixel (${x}, ${y}) is ${lit ? 'lit' : 'dark'}. It was last flipped by `,
      h('code', null, decode(o.opcode).text),
      ` at ${hex(o.pc, 3)}, on frame ${o.frame} (instruction ${o.step}): row ${o.row} of the sprite at ${hex(o.sprite, 3)}, whose bits are `,
      h('code', null, bits),
      '.',
    );
  }
  canvas.addEventListener('click', (e) => {
    const r = canvas.getBoundingClientRect();
    pick(Math.min(W - 1, Math.floor(((e.clientX - r.left) / r.width) * W)), Math.min(H - 1, Math.floor(((e.clientY - r.top) / r.height) * H)));
  });
  canvas.addEventListener('keydown', (e) => {
    const p = picked ?? { x: 0, y: 0 };
    const moves: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    const m = moves[e.key];
    if (m) {
      e.preventDefault();
      e.stopPropagation();
      pick((p.x + m[0] + W) % W, (p.y + m[1] + H) % H);
    } else if (e.key === 'Enter') pick(p.x, p.y);
  });

  // ------------------------------------------------------------ keypad
  const keypad = byId('keypad');
  const keyButtons = new Map<number, HTMLButtonElement>();
  for (const k of KEYPAD) {
    const b = h('button', { type: 'button', class: 'key', 'aria-pressed': 'false', 'data-key': k.chip8, title: `CHIP-8 key ${hex(k.chip8)} (keyboard ${k.key.toUpperCase()})` }, h('span', { class: 'key-hex' }, hex(k.chip8)), h('span', { class: 'key-kbd' }, k.key.toUpperCase()));
    const press = (down: boolean) => {
      machine.key(k.chip8, down);
      b.setAttribute('aria-pressed', String(down));
    };
    b.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      b.setPointerCapture(e.pointerId);
      press(true);
    });
    b.addEventListener('pointerup', () => press(false));
    b.addEventListener('pointercancel', () => press(false));
    b.addEventListener('keydown', (e) => {
      if (e.key === ' ' || e.key === 'Enter') {
        e.preventDefault();
        press(true);
      }
    });
    b.addEventListener('keyup', (e) => {
      if (e.key === ' ' || e.key === 'Enter') press(false);
    });
    keyButtons.set(k.chip8, b);
    keypad.append(b);
  }
  const typing = (t: EventTarget | null) => t instanceof HTMLElement && (t.matches('input, select, textarea') || t.isContentEditable);
  const onKey = (down: boolean) => (e: KeyboardEvent) => {
    if (typing(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
    const k = KEYPAD.find((x) => x.key === e.key.toLowerCase());
    if (!k) return;
    e.preventDefault();
    machine.key(k.chip8, down);
    keyButtons.get(k.chip8)!.setAttribute('aria-pressed', String(down));
  };
  document.addEventListener('keydown', onKey(true));
  document.addEventListener('keyup', onKey(false));
  window.addEventListener('blur', () => {
    for (const k of KEYPAD) {
      machine.key(k.chip8, false);
      keyButtons.get(k.chip8)!.setAttribute('aria-pressed', 'false');
    }
  });

  // ------------------------------------------------------------ sound (off until asked for)
  const soundBtn = byId<HTMLButtonElement>('sound');
  let audio: { ctx: AudioContext; gain: GainNode } | null = null;
  let soundOn = false;
  soundBtn.addEventListener('click', () => {
    soundOn = !soundOn;
    soundBtn.setAttribute('aria-pressed', String(soundOn));
    soundBtn.textContent = soundOn ? 'Sound: on' : 'Sound: off';
    if (soundOn && !audio) {
      const ac = new AudioContext();
      const osc = ac.createOscillator();
      osc.type = 'square';
      osc.frequency.value = 440;
      const gain = ac.createGain();
      gain.gain.value = 0;
      osc.connect(gain).connect(ac.destination);
      osc.start();
      audio = { ctx: ac, gain };
    }
    updateSound();
  });
  const buzzer = byId('buzzer');
  function updateSound() {
    const on = state.sound > 0;
    buzzer.classList.toggle('is-on', on);
    buzzer.textContent = on ? 'Buzzer on' : 'Buzzer off';
    if (audio) audio.gain.gain.setTargetAtTime(soundOn && on && running ? 0.06 : 0, audio.ctx.currentTime, 0.005);
  }

  // ------------------------------------------------------------ code
  const codeEl = byId('code');
  const helpEl = byId('code-help');
  function renderCode() {
    const mem = machine.memory();
    const pc = state.pc;
    // A window of instructions around the PC (aligned with it), or around a picked pixel's instruction.
    const focus = picked?.origin?.pc ?? pc;
    const from = Math.max(focus % 2, focus - 16);
    const rows: HTMLElement[] = [];
    for (let a = from; a < Math.min(4095, from + 40); a += 2) {
      const op = (mem[a]! << 8) | mem[a + 1]!;
      const d = decode(op);
      const cls = ['crow'];
      if (a === pc) cls.push('is-exec');
      if (picked?.origin && a === picked.origin.pc) cls.push('is-selected');
      rows.push(
        h(
          'div',
          { class: cls.join(' '), ...(a === pc ? { 'aria-current': 'step' } : {}) },
          h('span', { class: 'addr' }, hex(a, 3)),
          h('span', { class: 'bytes' }, hex(op, 4)),
          h('span', { class: 'op' }, d.text),
        ),
      );
    }
    codeEl.replaceChildren(...rows);
    const op = (mem[pc]! << 8) | mem[(pc + 1) % 4096]!;
    const d = decode(op);
    helpEl.replaceChildren(h('strong', null, `Next, at ${hex(pc, 3)}: `), h('code', null, d.text), ' — ', d.help);
  }

  // ------------------------------------------------------------ registers
  const regsEl = byId('registers');
  function renderRegisters() {
    const s = state;
    const cell = (name: string, value: string, changed = false, title = '') => h('div', { class: `reg${changed ? ' is-changed' : ''}`, ...(title ? { title } : {}) }, h('span', { class: 'reg-name' }, name), h('span', { class: 'reg-val' }, value));
    regsEl.replaceChildren(
      h('div', { class: 'reg-grid' }, ...s.v.map((v, i) => cell(`V${hex(i)}`, hex(v, 2), prevV.length > 0 && prevV[i] !== v, `${v} decimal`))),
      h(
        'div',
        { class: 'reg-grid reg-grid-wide' },
        cell('PC', hex(s.pc, 3)),
        cell('I', hex(s.i, 3)),
        cell('DT', String(s.delay), false, 'delay timer, counts down 60 times a second'),
        cell('ST', String(s.sound), false, 'sound timer: the buzzer sounds while it is above 0'),
      ),
      h('p', { class: 'stack-line' }, h('span', { class: 'pixel-label' }, `stack ${s.stack.length}/16`), ' ', s.stack.length ? s.stack.map((a) => hex(a, 3)).join(' → ') : 'empty'),
    );
    byId('frame-meta').textContent = `frame ${s.frame} · ${s.steps.toLocaleString('en-GB')} instructions`;
  }

  // ------------------------------------------------------------ memory
  const memEl = byId('memory');
  function renderMemory() {
    const mem = machine.memory();
    const base = memView === 'pc' ? state.pc : memView === 'i' ? state.i : memView;
    const from = Math.max(0, Math.min(4096 - 128, (base & ~0xf) - 32));
    const lm = state.lastMem;
    const rows: HTMLElement[] = [];
    for (let r = from; r < from + 128; r += 16) {
      const cells: HTMLElement[] = [];
      for (let a = r; a < r + 16; a++) {
        const cls = ['mb'];
        if (a === state.pc || a === state.pc + 1) cls.push('is-pc');
        if (a === state.i) cls.push('is-i');
        if (lm && a >= lm.addr && a < lm.addr + lm.len) cls.push(lm.write ? 'is-write' : 'is-read');
        cells.push(h('span', { class: cls.join(' ') }, hex(mem[a]!, 2)));
      }
      rows.push(h('div', { class: 'mrow' }, h('span', { class: 'addr' }, hex(r, 3)), ...cells));
    }
    memEl.replaceChildren(...rows);
  }
  for (const [id, view] of [
    ['mem-pc', 'pc'],
    ['mem-i', 'i'],
    ['mem-font', 0x50],
  ] as const) {
    byId(id).addEventListener('click', () => {
      memView = view;
      for (const b of document.querySelectorAll('.mem-tools .btn')) b.setAttribute('aria-pressed', String(b.id === id));
      renderMemory();
    });
  }

  // ------------------------------------------------------------ status
  const errorEl = byId('machine-error');
  function renderStatus() {
    status.replaceChildren(
      h('span', { class: `badge ${state.error ? 'badge-err' : running ? 'badge-run' : 'badge-off'}` }, state.error ? 'Stopped' : running ? 'Running' : 'Paused'),
      ' ',
      game ? `${game.title} · ${ipf} instructions a frame` : 'Your program',
    );
    errorEl.hidden = !state.error;
    errorEl.textContent = state.error ? `The program did something CHIP-8 can't: ${state.error}` : '';
    byId<HTMLButtonElement>('back').disabled = state.back === 0;
    byId<HTMLButtonElement>('back-second').disabled = state.back === 0;
  }

  function refresh() {
    prevV = state.v;
    state = machine.state();
    draw();
    renderRegisters();
    renderCode();
    renderMemory();
    renderStatus();
    updateSound();
    if (picked) renderPick();
  }

  // ------------------------------------------------------------ the loop
  const runBtn = byId<HTMLButtonElement>('run');
  let last = 0;
  let carry = 0;
  function setRunning(on: boolean) {
    running = on && !state.error;
    runBtn.textContent = running ? 'Pause' : 'Run';
    last = performance.now();
    carry = 0;
    if (running) requestAnimationFrame(tick);
    renderStatus();
    updateSound();
  }
  function tick(now: number) {
    if (!running) return;
    carry += now - last;
    last = now;
    const n = Math.min(4, Math.floor(carry / FRAME_MS));
    carry -= n * FRAME_MS;
    if (carry > FRAME_MS * 4) carry = 0;
    if (n > 0) {
      machine.frames(n);
      refresh();
      if (state.error) setRunning(false);
    }
    requestAnimationFrame(tick);
  }
  runBtn.addEventListener('click', () => setRunning(!running));
  byId('step').addEventListener('click', () => {
    setRunning(false);
    machine.step();
    refresh();
  });
  byId('frame').addEventListener('click', () => {
    setRunning(false);
    machine.frames(1);
    refresh();
  });
  byId('back').addEventListener('click', () => {
    setRunning(false);
    machine.back(1);
    refresh();
  });
  byId('back-second').addEventListener('click', () => {
    setRunning(false);
    machine.back(60);
    refresh();
  });
  byId('reset').addEventListener('click', () => {
    machine.reset();
    picked = null;
    refresh();
    renderPick();
  });

  // ------------------------------------------------------------ programs and settings
  const select = byId<HTMLSelectElement>('rom');
  const about = byId('rom-about');
  for (const g of GAMES) select.append(h('option', { value: g.id }, g.title));
  const quirksEl = byId('quirks');
  const speed = byId<HTMLSelectElement>('speed');
  function renderSettings() {
    quirksEl.replaceChildren(
      ...QUIRK_LABELS.map(([k, label, what]) => {
        const box = h('input', { type: 'checkbox', id: `q-${k}` }) as HTMLInputElement;
        box.checked = quirks[k];
        box.addEventListener('change', () => {
          quirks = { ...quirks, [k]: box.checked };
          machine.configure(quirkBits(quirks), ipf);
        });
        return h('label', { class: 'quirk', for: `q-${k}` }, box, h('span', null, h('strong', null, label), ` ${what}`));
      }),
    );
    if (![...speed.options].some((o) => Number(o.value) === ipf)) speed.append(h('option', { value: String(ipf) }, `${ipf} (this program's)`));
    speed.value = String(ipf);
  }
  speed.addEventListener('change', () => {
    ipf = Number(speed.value);
    machine.configure(quirkBits(quirks), ipf);
    renderStatus();
  });
  byId('quirks-vip').addEventListener('click', () => {
    quirks = { ...VIP };
    machine.configure(quirkBits(quirks), ipf);
    renderSettings();
  });

  function load(rom: Uint8Array, g: Game | null, autoplay: boolean) {
    game = g;
    if (g) {
      quirks = { ...g.quirks };
      ipf = g.ipf;
    }
    const err = machine.load(rom, quirkBits(quirks), ipf);
    picked = null;
    prevV = [];
    if (err) {
      about.textContent = err;
      return;
    }
    if (g) {
      about.replaceChildren(
        h('strong', null, g.title),
        ` by ${g.authors.join(', ')} (${g.year}). ${g.blurb} `,
        h('span', { class: 'controls' }, h('span', { class: 'pixel-label' }, 'keys'), ' ', g.controls),
      );
    } else about.textContent = `Your own program: ${rom.length} bytes, loaded at 0x200.`;
    renderSettings();
    refresh();
    renderPick();
    setRunning(autoplay);
  }
  async function loadGame(id: string, autoplay: boolean) {
    const g = GAMES.find((x) => x.id === id)!;
    const res = await fetch(`roms/${g.id}.ch8`);
    load(new Uint8Array(await res.arrayBuffer()), g, autoplay);
  }
  select.addEventListener('change', () => {
    if (select.value) void loadGame(select.value, true);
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
      { target: 'panel-screen', title: 'A CHIP-8 machine', text: "A 1977 virtual machine: 64×32 pixels, sixteen keys, 4 KiB of memory. Pick a program and play with your keyboard or the keypad. Click any pixel to see which instruction drew it." },
      { target: 'panel-code', title: 'The program', text: 'Every instruction is two bytes. Peach marks the one that runs next; its meaning is written underneath.' },
      { target: 'panel-registers', title: 'Registers', text: 'Sixteen 8-bit registers, the I pointer, the program counter, the stack and two timers. Values that just changed are marked.' },
      { target: 'panel-memory', title: 'Memory', text: 'The 4 KiB the program lives in. Lavender bytes were just read, peach ones written. Step back up to ten seconds at any time.' },
      { target: 'panel-grade', title: 'Graded for real', text: "Timendus's CHIP-8 test suite, run headless: each test's final screen must match the suite's own picture, pixel for pixel." },
    ],
    startButton: byId<HTMLButtonElement>('tour-start'),
    doneKey: 'glass-console-tour-done',
  });

  // Motion only when asked for under reduced motion: start paused then.
  await loadGame(GAMES[0]!.id, !prefersReducedMotion());
  if (prefersReducedMotion()) {
    // No animation: run the first second at once, so the screen shows a still picture.
    machine.frames(60);
    refresh();
  }
  Object.defineProperty(window, '__glass', { value: { get state() { return state; }, machine } });
}

void start();
