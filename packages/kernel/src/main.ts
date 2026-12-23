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
import { encodeBytes, encodeSource } from '@glass/ui/share';
import { mountThemeToggle } from '@glass/ui/theme';
import { mountTour } from '@glass/ui/tour';
import wasmUrl from '../generated/glass_kernel.wasm?url';
import { Disk, T_DEV, T_DIR } from './disk';
import { Machine, Stop, type KState, type TrapRecord, type WalkRecord } from './machine';
import { readProcs, regions, type Proc } from './os';
import { causeName, hex, irqBits, isInterrupt, MODE_NAMES, MODES, mstatusFields, pteFlags, REGS } from './riscv';

interface Program {
  id: string;
  title: string;
  blurb: string;
  /** Glass OS: the kernel in public/os/ with its disk, not one ELF file. */
  os?: boolean;
}

/** A program on Glass OS's disk compiled from another member's example (public/os/programs.json). */
interface DiskProgram {
  id: string;
  lang: 'pane' | 'c';
  title: string;
  blurb: string;
  expected: string;
}

const PROGRAMS: Program[] = [
  {
    id: 'os',
    title: 'Glass OS',
    blurb:
      'A small Unix-like kernel in C, in the spirit of xv6: processes, a scheduler, a page table per process, system calls, a file system and a shell. When it waits at the $ prompt, click the console and type: ls, ps, cat README, or the name of a program, such as fizzbuzz.',
    os: true,
  },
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

  let program: Program | null = null;
  let running = false;
  let stop: Stop = Stop.Done;
  let state: KState | null = null;
  let prev: KState | null = null;
  let symbols: [string, number][] = [];
  let labelAt = new Map<number, string>();
  const breakpoints = new Set<number>();
  let uartShown = 0;
  let walkTarget: { va: number; kind: number } | null = null;
  let symMap = new Map<string, number>();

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
  /** Types bytes on the UART; if the machine stopped to wait for them, it carries on. */
  function type(bytes: Iterable<number>) {
    for (const b of bytes) m.key(b);
    if (stop === Stop.Idle && !running) setRunning(true);
    else refresh(false);
  }
  byId('type-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const input = byId<HTMLInputElement>('type-input');
    type(new TextEncoder().encode(input.value + '\n'));
    input.value = '';
  });
  // The console takes keys directly: letters, Enter, Backspace, Control-C and Control-D.
  term.addEventListener('keydown', (e) => {
    if (e.metaKey || e.altKey) return;
    let bytes: number[] | null = null;
    if (e.ctrlKey && (e.key === 'c' || e.key === 'd')) bytes = [e.key === 'c' ? 3 : 4];
    else if (e.ctrlKey) return;
    else if (e.key === 'Enter') bytes = [10];
    else if (e.key === 'Backspace') bytes = [127];
    else if (e.key.length === 1) bytes = [...new TextEncoder().encode(e.key)];
    if (!bytes) return;
    e.preventDefault();
    type(bytes);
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

  // ------------------------------------------------------------ processes
  const procsEl = byId('procs');
  let procsSig = '';
  let pickedPid = 0;
  let procs: Proc[] = [];
  const noOs = (what: string) => {
    const b = h('button', { type: 'button', class: 'btn btn-small' }, 'Boot Glass OS');
    b.addEventListener('click', () => {
      select.value = 'os';
      void loadProgram('os', true);
    });
    return [h('p', { class: 'small muted' }, `${what} Glass OS is not running: this program runs on the bare machine.`), b];
  };
  function renderProcs() {
    if (!program?.os) {
      if (procsSig !== 'none') procsEl.replaceChildren(...noOs('The kernel keeps a table of processes in RAM.'));
      procsSig = 'none';
      return;
    }
    procs = readProcs(m, symMap);
    const sig = JSON.stringify([procs, pickedPid]);
    if (sig === procsSig) return;
    procsSig = sig;
    if (!procs.length) {
      procsEl.replaceChildren(h('p', { class: 'small muted' }, 'No processes yet: the kernel is still booting.'));
      return;
    }
    const picked = procs.find((p) => p.pid === pickedPid) ?? procs.find((p) => p.current) ?? procs.at(-1)!;
    const rows = procs.map((p) => {
      const pick = h('button', { type: 'button', class: 'linkish', 'aria-pressed': String(p === picked), title: 'Show its address space' }, p.name || '(new)');
      pick.addEventListener('click', () => {
        pickedPid = p.pid;
        renderProcs();
      });
      return h(
        'tr',
        { class: `${p.current ? 'is-current' : ''}${p === picked ? ' is-picked' : ''}` },
        h('td', { class: 'num' }, String(p.pid)),
        h('td', null, pick),
        h('td', null, h('span', { class: 'state-badge' }, p.current ? 'on the CPU' : p.state), p.waiting ? h('span', { class: 'small muted' }, ` ${p.waiting}`) : '', p.killed ? ' (killed)' : ''),
        h('td', { class: 'num' }, `${Math.round(p.size / 1024)}K`),
        h('td', { class: 'num' }, String(p.syscalls)),
      );
    });
    const regs = regions(m, picked);
    procsEl.replaceChildren(
      h(
        'div',
        { class: 'table-scroll' },
        h(
          'table',
          { class: 'os-table' },
          h('caption', { class: 'visually-hidden' }, 'Processes'),
          h('thead', null, h('tr', null, h('th', { scope: 'col' }, 'pid'), h('th', { scope: 'col' }, 'name'), h('th', { scope: 'col' }, 'state'), h('th', { scope: 'col' }, 'memory'), h('th', { scope: 'col' }, 'calls'))),
          h('tbody', null, ...rows),
        ),
      ),
      h('h3', { class: 'pixel-label hart-sub' }, `${picked.name} (pid ${picked.pid}): its address space`),
      h('p', { class: 'small' }, `Its own page table, root at physical ${hex(picked.pagetable)}. Above 0x10000000 every process also maps the devices and RAM for the kernel only, so a trap needs no change of tables.`),
      h('ul', { class: 'regions' }, ...regs.map((r) => h('li', null, h('span', null, `${hex(r.from)}–${hex(r.to - 1)}`), h('span', null, r.perm), h('span', null, `${r.what}, ${r.pages} page${r.pages === 1 ? '' : 's'}`)))),
    );
  }

  // ------------------------------------------------------------ files
  const filesEl = byId('files');
  let filesSig = '';
  let openFile = '';
  const disk = () => new Disk((b) => m.disk(b));
  function renderFiles() {
    if (!program?.os) {
      if (filesSig !== 'none') filesEl.replaceChildren(...noOs('The kernel keeps its files on a disk.'));
      filesSig = 'none';
      return;
    }
    const d = disk();
    const sb = d.superblock();
    if (!sb) return;
    const list = d.list();
    const sig = JSON.stringify([list.map((e) => [e.name, e.inode.size]), openFile]);
    if (sig === filesSig) return;
    filesSig = sig;
    byId('files-meta').textContent = `${list.length} files · ${d.used()} of ${sb.size} blocks in use`;
    const rows = list.map((e) => {
      const name = h('button', { type: 'button', class: 'linkish', 'aria-pressed': String(e.name === openFile) }, e.name);
      name.addEventListener('click', () => {
        openFile = openFile === e.name ? '' : e.name;
        renderFiles();
      });
      const kind = e.inode.type === T_DEV ? 'device' : e.inode.type === T_DIR ? 'directory' : '';
      return h('tr', null, h('td', null, name), h('td', { class: 'num' }, e.inode.size.toLocaleString('en-GB')), h('td', { class: 'num' }, String(e.inode.inum)), h('td', { class: 'small muted nowrap' }, kind || `${e.inode.blocks.length} block${e.inode.blocks.length === 1 ? '' : 's'}`));
    });
    const parts: (HTMLElement | string)[] = [
      h(
        'div',
        { class: 'table-scroll' },
        h(
          'table',
          { class: 'os-table' },
          h('caption', { class: 'visually-hidden' }, 'Files'),
          h('thead', null, h('tr', null, h('th', { scope: 'col' }, 'name'), h('th', { scope: 'col' }, 'bytes'), h('th', { scope: 'col' }, 'inode'), h('th', { scope: 'col' }, 'where'))),
          h('tbody', null, ...rows),
        ),
      ),
    ];
    const f = list.find((e) => e.name === openFile);
    if (f) {
      const bytes = d.contents(f.inode, 4096);
      const elf = bytes[0] === 0x7f && bytes[1] === 0x45;
      const wasm = bytes[0] === 0 && bytes[1] === 0x61 && bytes[2] === 0x73;
      const text = elf ? `A RISC-V program (ELF), ${f.inode.size.toLocaleString('en-GB')} bytes: run it by typing ${f.name} at the shell.` : wasm ? `A WebAssembly module, ${f.inode.size.toLocaleString('en-GB')} bytes: the shell runs it with wasm, Glass Wasm compiled for this machine.` : new TextDecoder().decode(bytes) + (f.inode.size > 4096 ? '\n…' : '');
      parts.push(h('pre', { class: 'file-view', tabindex: '0', 'aria-label': `The file ${f.name}` }, text), h('p', { class: 'small muted' }, `Blocks on disk: ${f.inode.blocks.slice(0, 16).join(', ') || 'none'}${f.inode.blocks.length > 16 ? ', …' : ''}.`));
    }
    filesEl.replaceChildren(...parts);
  }

  // ------------------------------------------------------------ follow a program
  const followEl = byId('follow');
  const followPick = byId<HTMLSelectElement>('follow-pick');
  let diskPrograms: DiskProgram[] = [];
  /** Where in the UART output the followed program's run started. */
  let followFrom: { id: string; at: number } | null = null;
  let followSig = '';
  function renderFollow(force = false) {
    const p = diskPrograms.find((x) => x.id === followPick.value);
    if (!p) return;
    const live = program?.os ? procs.find((x) => x.name === 'wasm' && x.state !== 'zombie') : undefined;
    const s = state;
    let out = '';
    if (followFrom && followFrom.id === p.id && s) out = m.uart(followFrom.at);
    const sig = JSON.stringify([p.id, live, out, !!program?.os]);
    if (sig === followSig && !force) return;
    followSig = sig;
    const d = program?.os ? disk() : null;
    const ext = p.lang === 'pane' ? 'pane' : 'c';
    const src = d?.file(`${p.id}.${ext}`);
    const wasmBytes = d?.file(`${p.id}.wasm`);
    const runner = d?.list().find((e) => e.name === 'wasm');
    const source = src ? new TextDecoder().decode(src) : '';
    const home = p.lang === 'pane' ? { name: 'Glass Compiler', href: `../#code=${encodeSource(source)}` } : { name: 'Small C', href: `../small-c/#code=${encodeSource(source)}` };
    const stage = (n: string, title: string, body: (HTMLElement | string)[], isLive = false) => h('li', { class: `stage${isLive ? ' is-live' : ''}` }, h('h3', null, h('span', { class: 'pixel-label' }, n), ` ${title}`), h('p', { class: 'small' }, ...body));
    // Its run is what follows the echoed command, up to the shell's next prompt.
    const rest = out.slice(out.indexOf('\n') + 1);
    const prompt = out.includes('\n') ? rest.search(/(^|\n)\$ /) : -1;
    const done = prompt >= 0;
    const shown = done ? rest.slice(0, prompt + (rest[prompt] === '\n' ? 1 : 0)) : out.includes('\n') ? rest : '';
    followEl.replaceChildren(
      h('p', { class: 'small' }, h('strong', null, p.title), ` (${p.lang === 'pane' ? 'Pane' : 'C'}). ${p.blurb}`),
      h(
        'ol',
        { class: 'stages' },
        stage('1', `${p.id}.${ext}: the source`, [src ? `${src.length} bytes on the disk. ` : '', h('a', { href: home.href }, `Open it in ${home.name}`), `, which compiled it to WebAssembly.`]),
        stage('2', `${p.id}.wasm: WebAssembly`, [wasmBytes ? `${wasmBytes.length.toLocaleString('en-GB')} bytes. ` : '', wasmBytes ? h('a', { href: `../wasm/#wasm=${encodeBytes(wasmBytes)}` }, 'Step through it in Glass Wasm') : 'Boot Glass OS to read it from the disk', '.']),
        stage('3', 'wasm: Glass Wasm, for RISC-V', [`The same interpreter as Glass Wasm's page, written in Rust and compiled for this machine (${runner ? `${runner.inode.size.toLocaleString('en-GB')} bytes` : 'on the disk'}). The shell runs it as a process with the module's name.`, live ? ` Running now as pid ${live.pid}: ${Math.round(live.size / 1024)}K of memory, ${live.syscalls} system calls so far.` : ''], !!live),
        stage('4', 'Glass OS on Glass Kernel', ['A process with its own page table; every line it prints is a write system call to the console. The machine itself is Rust compiled to WebAssembly, in your browser.'], !!live),
      ),
      ...(followFrom && followFrom.id === p.id
        ? [h('div', { class: 'follow-out' }, h('p', { class: 'pixel-label' }, done ? (shown === p.expected ? 'Output: the same as its own page' : 'Output: different from its own page') : 'Output so far'), h('pre', { class: 'file-view', tabindex: '0', 'aria-label': 'What it printed' }, shown || ' '))]
        : []),
    );
  }
  followPick.addEventListener('change', () => renderFollow(true));
  byId('follow-run').addEventListener('click', async () => {
    const id = followPick.value;
    if (!program?.os) {
      select.value = 'os';
      await loadProgram('os', false);
    }
    followFrom = { id, at: state?.uart ?? 0 };
    speed.value = 'max';
    for (const b of new TextEncoder().encode(`${id}\n`)) m.key(b);
    setRunning(true);
  });
  void (async () => {
    try {
      diskPrograms = (await (await fetch('os/programs.json')).json()) as DiskProgram[];
    } catch {
      diskPrograms = [];
    }
    for (const p of diskPrograms) followPick.append(h('option', { value: p.id }, `${p.title} (${p.lang === 'pane' ? 'Pane' : 'C'})`));
    // #follow=<id>, from the other pages' "Run it on Glass OS": pick that program and show the panel.
    const asked = /^#follow=([\w-]+)$/.exec(window.location.hash)?.[1];
    const wanted = diskPrograms.find((p) => p.id === asked);
    followPick.value = wanted?.id ?? diskPrograms.find((p) => p.id === 'fizzbuzz')?.id ?? diskPrograms[0]?.id ?? '';
    renderFollow(true);
    if (wanted) byId('panel-follow').scrollIntoView({ block: 'start' });
  })();

  // ------------------------------------------------------------ status and the loop
  function renderStatus() {
    const s = state;
    const off = s && (s.off !== null || s.tohost !== 0);
    const label = off ? 'Switched off' : running ? 'Running' : stop === Stop.Breakpoint ? 'At a breakpoint' : stop === Stop.Idle ? 'Waiting for input' : 'Paused';
    const hint = stop === Stop.Idle && program?.os ? ' · click the console and type' : '';
    status.replaceChildren(
      h('span', { class: `badge ${off ? 'badge-done' : running ? 'badge-run' : 'badge-off'}` }, label),
      ' ',
      program ? program.title : 'Your program',
      s ? ` · ${MODE_NAMES[s.prv]} mode` : '',
      off && s?.off ? ` · failure code ${s.off}` : '',
      hint,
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
      renderProcs();
      renderFiles();
    }
    renderFollow();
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
    let n = Number(speed.value);
    if (speed.value === 'max') {
      // As much as fits in about 12 ms of each frame.
      const t0 = performance.now();
      n = 0;
      do {
        stop = m.run(50_000);
        n += 50_000;
      } while (stop === Stop.Done && performance.now() - t0 < 12);
    } else stop = m.run(n);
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
  function load(elf: Uint8Array, p: Program | null, autoplay: boolean, disk?: Uint8Array) {
    running = false;
    program = p;
    const err = disk ? m.loadOs(elf, disk) : m.load(elf);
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
    symMap = new Map(symbols);
    labelAt = new Map(symbols.filter(([n]) => !n.startsWith('msg_')).map(([n, a]) => [a, n]));
    filesSig = '';
    procsSig = '';
    followFrom = null;
    if (p?.os) about.replaceChildren(h('strong', null, p.title), ` ${p.blurb} `, h('a', { href: 'https://github.com/vincentwesley/glass-compiler/tree/main/packages/kernel/os' }, 'Read the source'), '.');
    else if (p) about.replaceChildren(h('strong', null, p.title), ` ${p.blurb} `, h('a', { href: `programs/${p.id}.S` }, 'Read the source'), '.');
    else about.textContent = `Your own program: ${elf.length.toLocaleString('en-GB')} bytes. It runs from its ELF entry point in machine mode, with 1 MiB of RAM at 0x80000000.`;
    stop = Stop.Done;
    if (p?.os && !autoplay) {
      // With reduced motion, boot to the prompt in one go: nothing streams past.
      for (let i = 0; i < 100 && stop === Stop.Done; i++) stop = m.run(50_000);
    }
    setRunning(autoplay);
  }
  const bytesOf = async (url: string) => new Uint8Array(await (await fetch(url)).arrayBuffer());
  async function loadProgram(id: string, autoplay: boolean) {
    const p = PROGRAMS.find((x) => x.id === id)!;
    if (p.os) {
      const [elf, disk] = await Promise.all([bytesOf('os/kernel.elf'), bytesOf('os/disk.img')]);
      // Booting takes half a million steps: run it as fast as the browser can.
      speed.value = 'max';
      load(elf, p, autoplay, disk);
    } else load(await bytesOf(`programs/${p.id}.elf`), p, autoplay);
  }
  select.addEventListener('change', () => {
    if (select.value) void loadProgram(select.value, !prefersReducedMotion());
  });
  byId<HTMLInputElement>('program-file').addEventListener('change', async (e) => {
    const input = e.target as HTMLInputElement;
    const f = input.files?.[0];
    if (!f) return;
    // Clear the picker, or choosing the same file again later (say after an example) does nothing.
    input.value = '';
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
      { target: 'panel-procs', title: 'Glass OS, from the inside', text: "The kernel's process table, decoded straight from RAM: who is on the CPU, who waits and why, and each process's own address space." },
      { target: 'panel-follow', title: 'Follow a program', text: 'A Pane or C program from the other Glass pages, compiled to WebAssembly, run by Glass Wasm compiled for RISC-V, as a process on Glass OS.' },
      { target: 'panel-grade', title: 'Graded for real', text: 'The official riscv-tests, assembled with clang and run headless: instructions, atomics, machine and supervisor mode, and user programs under paging.' },
    ],
    startButton: byId<HTMLButtonElement>('tour-start'),
    doneKey: 'glass-kernel-tour-done',
  });

  await loadProgram(PROGRAMS[0]!.id, !prefersReducedMotion());
  Object.defineProperty(window, '__glass', { value: { get state() { return state; }, m } });
}

void start();
