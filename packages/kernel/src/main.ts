import '@glass/ui/fonts';
import '@glass/ui/styles/tokens.css';
import '@glass/ui/styles/base.css';
import '@glass/ui/styles/components.css';
import '@glass/ui/styles/panel.css';
import '@glass/ui/styles/debugger.css';
import './kernel.css';
import '@glass/ui/styles/credits.css';
import '@glass/ui/brand/logo.css';
import '@glass/ui/brand/logo-resize';
import '@glass/ui/credits';

import { byId, h, prefersReducedMotion } from '@glass/ui/dom';
import { mountThemeToggle } from '@glass/ui/theme';
import { mountTour } from '@glass/ui/tour';
import wasmUrl from '../generated/glass_kernel.wasm?url';
import { Machine, Stop, type KState, type TrapRecord, type WalkRecord } from './machine';
import { causeName, hex, irqBits, isInterrupt, MODE_NAMES, MODES, mstatusFields, pteFlags, REGS } from './riscv';

interface Program {
  id: string;
  title: string;
  blurb: string;
}

const PROGRAMS: Program[] = [
  {
    id: 'traps',
    title: 'Traps',
    blurb:
      'Starts in machine mode, sets a timer and a trap handler, and drops to user mode. The user program makes system calls, gets interrupted by the timer, and runs an instruction it is not allowed to. Every one of those is a trap back to machine mode: watch them arrive in the Traps panel.',
  },
  {
    id: 'paging',
    title: 'Paging',
    blurb:
      'A tiny kernel in supervisor mode builds a two-level Sv32 page table, turns translation on and runs a user program at virtual address 0x00400000. The program writes to pages nobody has mapped yet; each first touch is a page fault, and the kernel maps a free page and retries. Use the Paging panel to follow any address to its physical home.',
  },
];

/** Steps per animation frame at each speed (60 frames a second). */
const BACK_LIMIT_NOTE = 'Back goes as far as the last 32 snapshots (every 20 000 steps).';

async function start() {
  document.documentElement.classList.add('js');
  const status = byId('machine-status');
  let m: Machine;
  try {
    m = await Machine.fromBytes(await (await fetch(wasmUrl)).arrayBuffer());
  } catch (e) {
    status.textContent = `The machine could not start: ${(e as Error).message}`;
    return;
  }

  let program: Program | null = PROGRAMS[0]!;
  let running = false;
  let stop: Stop = Stop.Done;
  let state: KState | null = null;
  let prev: KState | null = null;
  let symbols: [string, number][] = [];
  let labelAt = new Map<number, string>();
  const breakpoints = new Set<number>();
  let uartShown = 0;
  let walkTarget: { va: number; kind: number } | null = null;

  /** The nearest label at or before an address, as "name+offset". */
  function where(a: number): string {
    let best: [string, number] | null = null;
    for (const s of symbols) {
      if (s[1] <= a) best = s;
      else break;
    }
    if (!best || a - best[1] > 0x1000) return '';
    return a === best[1] ? best[0] : `${best[0]}+${a - best[1]}`;
  }

  // ------------------------------------------------------------ console
  const term = byId('terminal');
  function renderTerminal() {
    const s = state!;
    if (s.uart < uartShown) {
      term.textContent = '';
      uartShown = 0;
    }
    if (s.uart > uartShown) {
      term.append(m.uart(uartShown));
      uartShown = s.uart;
      term.scrollTop = term.scrollHeight;
    }
  }
  byId('type-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const input = byId<HTMLInputElement>('type-input');
    for (const b of new TextEncoder().encode(input.value + '\n')) m.key(b);
    input.value = '';
    refresh();
  });

  // ------------------------------------------------------------ code
  const codeEl = byId('code');
  const helpEl = byId('code-help');
  function renderCode() {
    const s = state!;
    const lines = m.code(s.pc - 6 * 4, 22);
    const rows: HTMLElement[] = [];
    for (const l of lines) {
      const label = labelAt.get(l.a);
      if (label) rows.push(h('div', { class: 'crow crow-label' }, h('span', { class: 'label' }, `${label}:`)));
      const isPc = l.a === s.pc;
      const bp = breakpoints.has(l.a);
      const bpBtn = h('button', { type: 'button', class: `bp${bp ? ' is-on' : ''}`, 'aria-pressed': String(bp), 'aria-label': `Breakpoint at ${hex(l.a)}` });
      bpBtn.addEventListener('click', () => {
        if (breakpoints.has(l.a)) breakpoints.delete(l.a);
        else breakpoints.add(l.a);
        m.breakpoints([...breakpoints]);
        renderCode();
      });
      rows.push(
        h(
          'div',
          { class: `crow${isPc ? ' is-exec' : ''}`, ...(isPc ? { 'aria-current': 'step' } : {}) },
          bpBtn,
          h('span', { class: 'addr' }, hex(l.a)),
          h('span', { class: 'bytes' }, l.w === null ? '········' : hex(l.w)),
          h('span', { class: 'op' }, l.w === null ? 'not mapped' : l.t),
        ),
      );
    }
    codeEl.replaceChildren(...rows);
    const next = lines.find((l) => l.a === s.pc);
    const last = s.last;
    helpEl.replaceChildren(
      h('strong', null, 'Next: '),
      h('code', null, !next || next.w === null ? 'a fetch that will fault' : next.t),
      where(s.pc) ? ` in ${where(s.pc)}` : '',
      last ? ` · last memory access: ${last.write ? 'wrote' : 'read'} ${hex(last.value)} ${last.write ? 'to' : 'from'} physical ${hex(last.addr)}` : '',
    );
  }

  // ------------------------------------------------------------ hart
  const hartEl = byId('hart');
  const cell = (name: string, value: string, changed = false, title = '') =>
    h('div', { class: `reg${changed ? ' is-changed' : ''}`, ...(title ? { title } : {}) }, h('span', { class: 'reg-name' }, name), h('span', { class: 'reg-val' }, value));
  function renderHart() {
    const s = state!;
    const p = prev;
    const ch = (k: keyof KState) => !!p && p[k] !== s[k];
    const csr = (k: keyof KState, title: string) => cell(k, hex(s[k] as number), ch(k), title);
    const mode = h('p', { class: 'mode-line' }, h('span', { class: `mode-badge mode-${MODES[s.prv]}` }, MODES[s.prv] ?? '?'), ` ${MODE_NAMES[s.prv] ?? '?'} mode`, s.wfi ? ' · waiting for an interrupt (WFI)' : '');
    const fields = mstatusFields(s.mstatus).map(([n, v, t]) => h('span', { class: `flag${v ? ' is-on' : ''}`, title: t }, `${n}${n.endsWith('PP') ? `=${v}` : ''}`));
    hartEl.replaceChildren(
      mode,
      h('div', { class: 'reg-grid' }, cell('pc', hex(s.pc)), ...REGS.slice(1).map((r, i) => cell(r, hex(s.x[i + 1]!), !!p && p.x[i + 1] !== s.x[i + 1], `x${i + 1}`))),
      h('h3', { class: 'pixel-label hart-sub' }, 'machine mode'),
      h('p', { class: 'flags' }, h('span', { class: 'pixel-label' }, 'mstatus'), ' ', ...fields),
      h(
        'div',
        { class: 'reg-grid' },
        csr('mtvec', 'where traps to machine mode go'),
        csr('mepc', 'where the last trap to machine mode happened'),
        cell('mcause', hex(s.mcause), ch('mcause'), causeName(s.mcause)),
        csr('mtval', 'the bad address or instruction of the last trap'),
        csr('mscratch', 'a spare register for the trap handler'),
        cell('medeleg', hex(s.medeleg), ch('medeleg'), 'exceptions handed to supervisor mode'),
      ),
      h('p', { class: 'small' }, `mcause: ${s.mcause || s.mepc ? causeName(s.mcause) : 'no trap yet'} · interrupts on (mie): ${irqBits(s.mie)} · pending (mip): ${irqBits(s.mip)}`),
      h('h3', { class: 'pixel-label hart-sub' }, 'supervisor mode'),
      h(
        'div',
        { class: 'reg-grid' },
        csr('stvec', 'where traps to supervisor mode go'),
        csr('sepc', 'where the last trap to supervisor mode happened'),
        cell('scause', hex(s.scause), ch('scause'), causeName(s.scause)),
        csr('stval', 'the bad address or instruction of the last trap'),
        csr('satp', 'paging: mode (top bit) and the root page table'),
        cell('mideleg', hex(s.mideleg), ch('mideleg'), 'interrupts handed to supervisor mode'),
      ),
      h('p', { class: 'small' }, `Timer: mtime ${s.mtime.toLocaleString('en-GB')}, next interrupt at ${s.mtimecmp === null ? 'never (not set)' : s.mtimecmp.toLocaleString('en-GB')}.`),
    );
    byId('tick-meta').textContent = `${s.ticks.toLocaleString('en-GB')} steps · ${s.steps.toLocaleString('en-GB')} instructions`;
  }

  // ------------------------------------------------------------ traps
  const trapsEl = byId('traps');
  function renderTraps() {
    const s = state!;
    if (!s.traps.length) {
      trapsEl.replaceChildren(h('p', { class: 'small muted' }, 'No traps yet. A trap is any jump into the trap handler: a system call, a fault, or an interrupt.'));
      return;
    }
    trapsEl.replaceChildren(
      h(
        'ol',
        { class: 'trap-items' },
        ...s.traps.map((t: TrapRecord) => {
          const go = h('button', { type: 'button', class: 'btn btn-small btn-ghost', title: 'Go back to just after this trap' }, 'Go');
          go.addEventListener('click', () => {
            running = false;
            m.back(state!.ticks - t.tick);
            setRunning(false);
          });
          const kind = isInterrupt(t.cause) ? 'interrupt' : 'exception';
          return h(
            'li',
            { class: `trap trap-${kind}` },
            h('span', { class: 'trap-tick mono' }, `#${t.tick.toLocaleString('en-GB')}`),
            h('span', { class: 'trap-what' }, h('strong', null, causeName(t.cause)), ` · ${MODES[t.from]} → ${MODES[t.to]}`, h('br'), h('span', { class: 'small muted mono' }, `at ${hex(t.pc)}${where(t.pc) ? ` (${where(t.pc)})` : ''}${t.tval ? ` · tval ${hex(t.tval)}` : ''}`)),
            go,
          );
        }),
      ),
    );
  }

  // ------------------------------------------------------------ paging
  const walkEl = byId('walk');
  function walkView(w: WalkRecord, ok: boolean, fault: number | null, note: string): HTMLElement[] {
    const va = w.vaddr >>> 0;
    const parts: HTMLElement[] = [
      h('p', { class: 'small' }, note),
      h(
        'p',
        { class: 'va-split mono', 'aria-label': `Virtual address ${hex(va)}: VPN[1] ${va >>> 22}, VPN[0] ${(va >>> 12) & 0x3ff}, offset ${va & 0xfff}` },
        h('span', { class: 'va-part va-vpn1', title: 'VPN[1]: the entry in the root table' }, `VPN[1] ${hex(va >>> 22, 3)}`),
        h('span', { class: 'va-part va-vpn0', title: 'VPN[0]: the entry in the second-level table' }, `VPN[0] ${hex((va >>> 12) & 0x3ff, 3)}`),
        h('span', { class: 'va-part va-off', title: 'The offset inside the page' }, `offset ${hex(va & 0xfff, 3)}`),
      ),
    ];
    if (!w.ptes.length && w.paddr !== null) parts.push(h('p', { class: 'small' }, `No translation: the address is physical. → ${hex(w.paddr)}`));
    const steps = w.ptes.map(([level, addr, pte]) => {
      const leaf = (pte & 0xe) !== 0;
      const valid = (pte & 1) === 1;
      return h(
        'li',
        { class: 'walk-step' },
        h('span', { class: 'pixel-label' }, level === 1 ? 'root' : 'level 0'),
        ` entry at ${hex(addr)} = `,
        h('code', null, hex(pte)),
        ' ',
        h('span', { class: 'pte-flags mono', title: 'V valid, R read, W write, X execute, U user, G global, A accessed, D dirty' }, pteFlags(pte)),
        ` · ${!valid ? 'not valid: page fault' : leaf ? `a ${level === 1 ? '4 MiB superpage' : '4 KiB page'} at ${hex((pte >>> 10) << 12)}` : `points at the table at ${hex((pte >>> 10) << 12)}`}`,
      );
    });
    if (steps.length) parts.push(h('ol', { class: 'walk-steps' }, ...steps));
    let why = '';
    const leaf = w.ptes.at(-1)?.[2] ?? 0;
    if (!ok && leaf & 1 && leaf & 0xe) {
      const user = (leaf & 16) !== 0;
      const prv = state?.prv ?? 0;
      if (user && prv === 1) why = fault === 12 ? ': supervisor mode may never run code from a user page' : ': supervisor mode may touch user pages only with mstatus.SUM set';
      else if (!user && prv === 0) why = ': user mode may not touch a page without the U flag';
      else why = ': the page does not allow this kind of access';
    }
    parts.push(h('p', { class: `walk-result ${ok ? 'is-ok' : 'is-fault'}` }, ok ? h('span', null, 'Physical address ', h('strong', { class: 'mono' }, hex(w.paddr ?? 0))) : `Fault: ${causeName(fault ?? 0)}${why}`));
    return parts;
  }
  function renderPaging() {
    const s = state!;
    byId('satp-meta').textContent = s.satp >>> 31 ? `Sv32 · root table at ${hex((s.satp & 0x3fffff) * 4096)}` : 'satp: bare (no translation)';
    if (walkTarget) {
      const r = m.walk(walkTarget.va, walkTarget.kind);
      const kind = ['fetch', 'load', 'store'][walkTarget.kind];
      const note = s.prv === 3 ? 'The hart is in machine mode, which never translates: addresses are physical.' : `A ${kind} at ${hex(walkTarget.va)} from ${MODE_NAMES[s.prv]} mode, walked now:`;
      walkEl.replaceChildren(...walkView(r.walk, r.ok, r.fault, note));
    } else if (s.walk) {
      walkEl.replaceChildren(...walkView(s.walk, s.walk.paddr !== null, null, `The hart's last walk, for ${hex(s.walk.vaddr)}:`));
    } else {
      walkEl.replaceChildren(h('p', { class: 'small muted' }, 'No page-table walk yet. Translation starts when supervisor or user code runs with satp set; until then addresses are physical.'));
    }
  }
  byId('walk-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const v = byId<HTMLInputElement>('walk-addr').value.trim();
    const n = Number(v.startsWith('0x') || /[a-f]/i.test(v) ? `0x${v.replace(/^0x/i, '')}` : v);
    if (!Number.isFinite(n) || n < 0 || n > 0xffffffff) {
      walkEl.replaceChildren(h('p', { class: 'diag' }, `"${v}" is not a 32-bit address.`));
      return;
    }
    walkTarget = { va: n >>> 0, kind: Number(byId<HTMLSelectElement>('walk-kind').value) };
    renderPaging();
  });
  byId('walk-last').addEventListener('click', () => {
    walkTarget = null;
    renderPaging();
  });

  // ------------------------------------------------------------ memory
  const memEl = byId('memory');
  let memView: 'pc' | 'sp' | 'last' = 'sp';
  let virt = true;
  function renderMemory() {
    const s = state!;
    const lastPhys = s.last?.addr ?? s.pc;
    const base = memView === 'pc' ? s.pc : memView === 'sp' ? s.x[2]! : lastPhys;
    const useVirt = memView === 'last' ? false : virt;
    const from = Math.max(0, (((base & ~0xf) >>> 0) - 32));
    const bytes = m.memory(from, 128, useVirt);
    const rows: HTMLElement[] = [];
    for (let r = 0; r < 128; r += 16) {
      const cells: HTMLElement[] = [];
      for (let k = 0; k < 16; k++) {
        const addr = from + r + k;
        const v = bytes[r + k];
        const cls = ['mb'];
        if (addr === base >>> 0) cls.push('is-i');
        if (!useVirt && s.last && s.last.addr === addr) cls.push(s.last.write ? 'is-write' : 'is-read');
        cells.push(h('span', { class: cls.join(' ') }, v === null || v === undefined ? '··' : hex(v, 2)));
      }
      rows.push(h('div', { class: 'mrow' }, h('span', { class: 'addr' }, hex(from + r)), ...cells));
    }
    memEl.replaceChildren(...rows);
  }
  const memButtons = ['pc', 'sp', 'last'] as const;
  for (const v of memButtons) {
    byId(`mem-${v}`).addEventListener('click', () => {
      memView = v;
      for (const b of memButtons) byId(`mem-${b}`).setAttribute('aria-pressed', String(b === v));
      renderMemory();
    });
  }
  byId('mem-virt').addEventListener('click', () => {
    virt = !virt;
    byId('mem-virt').setAttribute('aria-pressed', String(virt));
    byId('mem-virt').textContent = virt ? 'Virtual' : 'Physical';
    renderMemory();
  });

  // ------------------------------------------------------------ status and the loop
  function renderStatus() {
    const s = state;
    const off = s && (s.off !== null || s.tohost !== 0);
    const label = off ? 'Switched off' : running ? 'Running' : stop === Stop.Breakpoint ? 'At a breakpoint' : stop === Stop.Idle ? 'Waiting for input' : 'Paused';
    status.replaceChildren(
      h('span', { class: `badge ${off ? 'badge-done' : running ? 'badge-run' : 'badge-off'}` }, label),
      ' ',
      program ? program.title : 'Your program',
      s ? ` · ${MODE_NAMES[s.prv]} mode` : '',
      off && s?.off ? ` · failure code ${s.off}` : '',
    );
    const atStart = !s || s.ticks <= s.oldest;
    byId<HTMLButtonElement>('back').disabled = atStart;
    byId<HTMLButtonElement>('back-100').disabled = atStart;
    byId('back-100').title = BACK_LIMIT_NOTE;
  }
  function refresh(full = true) {
    prev = state;
    state = m.state();
    renderTerminal();
    if (full) {
      renderCode();
      renderHart();
      renderTraps();
      renderPaging();
      renderMemory();
    }
    renderStatus();
  }
  const runBtn = byId<HTMLButtonElement>('run');
  const speed = byId<HTMLSelectElement>('speed');
  function setRunning(on: boolean) {
    const off = state && (state.off !== null || state.tohost !== 0);
    running = on && !off;
    runBtn.textContent = running ? 'Pause' : 'Run';
    if (running) {
      stop = Stop.Done;
      requestAnimationFrame(tick);
    }
    refresh();
  }
  let frameNo = 0;
  function tick() {
    if (!running) return;
    const n = Number(speed.value);
    stop = m.run(n);
    // At full speed the panels redraw a few times a second; slower, every frame.
    refresh(n < 1000 || ++frameNo % 8 === 0);
    if (stop !== Stop.Done) {
      setRunning(false);
      return;
    }
    requestAnimationFrame(tick);
  }
  runBtn.addEventListener('click', () => setRunning(!running));
  const stepBy = (n: number) => () => {
    running = false;
    stop = m.run(n);
    setRunning(false);
  };
  byId('step').addEventListener('click', stepBy(1));
  byId('step-100').addEventListener('click', stepBy(100));
  const backBy = (n: number) => () => {
    running = false;
    m.back(n);
    stop = Stop.Done;
    setRunning(false);
  };
  byId('back').addEventListener('click', backBy(1));
  byId('back-100').addEventListener('click', backBy(100));
  byId('reset').addEventListener('click', () => {
    running = false;
    m.reset();
    stop = Stop.Done;
    setRunning(false);
  });

  // ------------------------------------------------------------ programs
  const select = byId<HTMLSelectElement>('program');
  const about = byId('program-about');
  for (const p of PROGRAMS) select.append(h('option', { value: p.id }, p.title));
  function load(elf: Uint8Array, p: Program | null, autoplay: boolean) {
    running = false;
    program = p;
    const err = m.load(elf);
    state = null;
    prev = null;
    uartShown = 0;
    term.textContent = '';
    walkTarget = null;
    breakpoints.clear();
    if (err) {
      about.textContent = err;
      return;
    }
    symbols = m.symbols();
    labelAt = new Map(symbols.filter(([n]) => !n.startsWith('msg_')).map(([n, a]) => [a, n]));
    if (p) about.replaceChildren(h('strong', null, p.title), ` ${p.blurb} `, h('a', { href: `programs/${p.id}.S` }, 'Read the source'), '.');
    else about.textContent = `Your own program: ${elf.length.toLocaleString('en-GB')} bytes. It runs from its ELF entry point in machine mode, with 1 MiB of RAM at 0x80000000.`;
    stop = Stop.Done;
    setRunning(autoplay);
  }
  async function loadProgram(id: string, autoplay: boolean) {
    const p = PROGRAMS.find((x) => x.id === id)!;
    load(new Uint8Array(await (await fetch(`programs/${p.id}.elf`)).arrayBuffer()), p, autoplay);
  }
  select.addEventListener('change', () => {
    if (select.value) void loadProgram(select.value, !prefersReducedMotion());
  });
  byId<HTMLInputElement>('program-file').addEventListener('change', async (e) => {
    const f = (e.target as HTMLInputElement).files?.[0];
    if (!f) return;
    const own = select.querySelector('option[value=""]') ?? h('option', { value: '' }, 'Your file');
    if (!own.isConnected) select.prepend(own);
    select.value = '';
    load(new Uint8Array(await f.arrayBuffer()), null, false);
  });

  mountThemeToggle(byId<HTMLButtonElement>('theme-toggle'));
  mountTour({
    steps: [
      { target: 'panel-console', title: 'A RISC-V computer', text: 'One processor core (a "hart") with RAM, a timer and a serial port, like a tiny board. Pick a program and run it slowly, or step one instruction at a time, forwards and back.' },
      { target: 'panel-code', title: 'The program', text: 'The instructions around the program counter, fetched exactly as the hart would, through the page table. Click the dot beside an address to stop there.' },
      { target: 'panel-hart', title: 'Privilege modes', text: 'Machine mode (M) can do anything; supervisor mode (S) is where a kernel runs; user mode (U) is for programs. The control registers say where traps go and why the last one happened.' },
      { target: 'panel-traps', title: 'Every trap', text: 'System calls, faults and timer interrupts, with the mode they came from and went to. Go jumps back in time to just after one.' },
      { target: 'panel-paging', title: 'Virtual memory', text: 'Sv32 page tables: follow any address through the root table and the second-level table to its physical page, or see why it faults.' },
      { target: 'panel-grade', title: 'Graded for real', text: 'The official riscv-tests, assembled with clang and run headless: instructions, atomics, machine and supervisor mode, and user programs under paging.' },
    ],
    startButton: byId<HTMLButtonElement>('tour-start'),
    doneKey: 'glass-kernel-tour-done',
  });

  await loadProgram(PROGRAMS[0]!.id, !prefersReducedMotion());
  Object.defineProperty(window, '__glass', { value: { get state() { return state; }, m } });
}

void start();
