// The recorded grade, rendered into the page at build time (it shows without JavaScript).

export interface Grade {
  member: string;
  testsuite: string;
  results: { suite: string; name: string; outcome: 'pass' | 'fail' | 'skip'; reason?: string }[];
  /** Glass OS booted headless (scripts/record-results.mjs). */
  os?: { systest: Outcome[]; examples: Outcome[] };
}

interface Outcome {
  name: string;
  outcome: 'pass' | 'fail';
}

function osHtml(os: NonNullable<Grade['os']>): string {
  const part = (title: string, what: string, list: Outcome[]) => {
    const p = list.filter((x) => x.outcome === 'pass').length;
    const items = list.map((x) => `<li>${x.outcome === 'pass' ? '' : '<strong>not passing:</strong> '}${esc(x.name)}</li>`).join('');
    return `<h3 class="pixel-label grade-sub">${esc(title)}: ${p} / ${list.length}</h3><p class="small">${what}</p><details class="grade-passes"><summary>Every check</summary><ul>${items}</ul></details>`;
  };
  return `<h3 class="grade-os">Glass OS, booted headless from the committed kernel and disk</h3>
${part('Every system call', 'The <code>systest</code> program: fork, exit, wait, pipe, read, write, open, close, dup, fstat, unlink, exec, sbrk, kill, sleep, uptime, ps and trace, with bad pointers, bad descriptors and faults.', os.systest)}
${part('Programs from the other pages', 'Each Pane and C example, compiled to WebAssembly by Glass Compiler or Small C, run on Glass OS by Glass Wasm compiled for RISC-V, prints exactly what its own page says it does.', os.examples)}`;
}

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** What each riscv-tests suite checks. */
export const SUITES: Record<string, string> = {
  'rv32ui-p': 'Base integer instructions (RV32I), in machine mode with physical addresses',
  'rv32ui-v': 'The same, in user mode under a small kernel that pages memory in on demand (Sv32)',
  'rv32um-p': 'Multiply and divide (M)',
  'rv32um-v': 'Multiply and divide, in user mode with paging',
  'rv32ua-p': 'Atomics (A): load-reserved, store-conditional and the AMOs',
  'rv32ua-v': 'Atomics, in user mode with paging',
  'rv32mi-p': 'Machine mode: CSRs, traps, illegal instructions, misaligned accesses, counters',
  'rv32si-p': 'Supervisor mode: CSRs, delegation, system calls, accessed and dirty bits, WFI',
};

export function gradeHtml(g: Grade | null): string {
  if (!g) return '<p class="muted">No recorded results yet.</p>';
  const suites = [...new Set(g.results.map((r) => r.suite))];
  const passed = g.results.filter((r) => r.outcome === 'pass').length;
  const skipped = g.results.filter((r) => r.outcome === 'skip');
  const rows = suites
    .map((s) => {
      const rs = g.results.filter((r) => r.suite === s);
      const p = rs.filter((r) => r.outcome === 'pass').length;
      const graded = rs.filter((r) => r.outcome !== 'skip').length;
      const all = p === graded;
      return `<tr><th scope="row"><code>${esc(s)}</code></th><td>${esc(SUITES[s] ?? '')}</td><td class="num">${p} / ${graded}</td><td><span class="badge ${all ? 'badge-done' : 'badge-err'}">${all ? 'all pass' : `${graded - p} not passing`}</span></td></tr>`;
    })
    .join('');
  const notPassing = g.results
    .filter((r) => r.outcome !== 'pass')
    .map((r) => `<tr><th scope="row"><code>${esc(r.suite)}-${esc(r.name)}</code></th><td><span class="badge ${r.outcome === 'skip' ? 'badge-off' : 'badge-err'}">${r.outcome === 'skip' ? 'skipped' : 'fail'}</span></td><td>${esc(r.reason ?? '')}</td></tr>`)
    .join('');
  return `<p class="grade-summary"><span class="grade-big">${passed} / ${g.results.length - skipped.length}</span> tests pass${skipped.length ? `, ${skipped.length} skipped with the reason below` : ''}.</p>
<div class="table-wrap" role="region" aria-label="riscv-tests results by suite" tabindex="0"><table class="grade-table"><thead><tr><th scope="col">Suite</th><th scope="col">What it checks</th><th scope="col">Passed</th><th scope="col">Status</th></tr></thead><tbody>${rows}</tbody></table></div>
${notPassing ? `<h3 class="pixel-label grade-sub">Not passing or skipped, with the reason</h3><div class="table-wrap" role="region" aria-label="Tests that do not pass" tabindex="0"><table class="grade-table"><thead><tr><th scope="col">Test</th><th scope="col">Result</th><th scope="col">Why</th></tr></thead><tbody>${notPassing}</tbody></table></div>` : ''}
<p class="small muted">${esc(g.testsuite)}. Every test is assembled with clang and run headless; it passes when it writes 1 to its <code>tohost</code> word.</p>
${g.os ? osHtml(g.os) : ''}`;
}
