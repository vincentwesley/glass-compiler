// The recorded grade, rendered into the page at build time (it shows without JavaScript).

export interface Grade {
  member: string;
  testsuite: string;
  suites: { name: string; passed: number; failed: number; skipped: number; total: number }[];
  tests: { name: string; what?: string; outcome: 'pass' | 'fail' | 'skip'; reason?: string }[];
  gameboy?: {
    testsuite: string;
    /** Mooneye tests written for other models, not graded. */
    notForDmg: number;
    notForCgb?: number;
    results: { suite: string; name: string; outcome: 'pass' | 'fail'; reason?: string }[];
    /** Gambatte's hardware tests, counted by folder: [passed, total] on each machine. */
    gambatte?: {
      commit: string;
      dmg: { passed: number; total: number };
      cgb: { passed: number; total: number };
      groups: { dir: string; dmg: [number, number]; cgb: [number, number] }[];
    };
  };
}

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

export function gradeHtml(g: Grade | null): string {
  if (!g) return '<p class="muted">No recorded results yet.</p>';
  const rows = g.tests
    .map(
      (t) =>
        `<tr><th scope="row"><code>${esc(t.name)}</code></th><td><span class="badge ${t.outcome === 'pass' ? 'badge-done' : t.outcome === 'skip' ? 'badge-off' : 'badge-err'}">${t.outcome === 'pass' ? 'pass' : t.outcome === 'skip' ? 'skipped' : 'fail'}</span></td><td>${esc(t.outcome === 'pass' ? (t.what ?? '') : (t.reason ?? ''))}</td></tr>`,
    )
    .join('');
  const s = g.suites[0]!;
  return `<p class="grade-summary"><span class="grade-big">${s.passed} / ${s.total - s.skipped}</span> tests pass, ${s.skipped} skipped because ${s.skipped === 1 ? 'it needs' : 'they need'} a different machine.</p>
<div class="table-wrap" role="region" aria-label="CHIP-8 test suite results" tabindex="0"><table class="grade-table"><thead><tr><th scope="col">Test</th><th scope="col">Result</th><th scope="col">What it checks, or why it is skipped</th></tr></thead><tbody>${rows}</tbody></table></div>
<p class="small muted">${esc(g.testsuite)}. Each test runs headless; its final screen must equal the suite's own reference picture pixel for pixel. ${g.suites
    .filter((x) => x.name.startsWith('Unit'))
    .map((x) => `${esc(x.name)}: ${x.passed} / ${x.total}.`)
    .join(' ')}</p>`;
}

const SUITE_NAMES: Record<string, string> = {
  blargg: "Blargg's tests (DMG)",
  mooneye: 'Mooneye test suite (DMG tests)',
  acid2: 'dmg-acid2',
  'cgb-blargg': "Blargg's tests (Game Boy Color)",
  'cgb-mooneye': 'Mooneye test suite (Game Boy Color tests)',
  'cgb-acid2': 'cgb-acid2',
  wilbertpol: "wilbertpol's Mooneye fork (DMG tests)",
  pictures: 'Picture tests (DMG)',
  'cgb-wilbertpol': "wilbertpol's Mooneye fork (Game Boy Color tests)",
  'cgb-pictures': 'Picture tests (Game Boy Color)',
  mealybug: 'Mealybug Tearoom (DMG)',
  'cgb-mealybug': 'Mealybug Tearoom (Game Boy Color)',
  cartridges: 'Cartridge tests: the MBC3 clock and banks (DMG)',
  'cgb-cartridges': 'Cartridge tests: the MBC3 clock (Game Boy Color)',
};

/** The Game Boy's grade: pass counts per suite, and every test that does not pass with the reason. */
export function gameBoyGradeHtml(g: Grade | null): string {
  const gb = g?.gameboy;
  if (!gb) return '<p class="muted">No recorded results yet.</p>';
  const suites = [...new Set(gb.results.map((r) => r.suite))];
  const passed = gb.results.filter((r) => r.outcome === 'pass').length;
  const rows = suites
    .map((s) => {
      const rs = gb.results.filter((r) => r.suite === s);
      const p = rs.filter((r) => r.outcome === 'pass').length;
      return `<tr><th scope="row">${esc(SUITE_NAMES[s] ?? s)}</th><td class="num">${p} / ${rs.length}</td><td><span class="badge ${p === rs.length ? 'badge-done' : 'badge-err'}">${p === rs.length ? 'all pass' : `${rs.length - p} not passing`}</span></td></tr>`;
    })
    .join('');
  const fails = gb.results
    .filter((r) => r.outcome !== 'pass')
    .map((r) => `<tr><th scope="row"><code>${esc(r.name)}</code></th><td>${esc(SUITE_NAMES[r.suite] ?? r.suite)}</td><td>${esc(r.reason ?? '')}</td></tr>`)
    .join('');
  const failing = gb.results.length - passed;
  // Folded: the list is long, and the table by suite above already says where.
  const failTable = fails
    ? `<details class="grade-passes grade-fails"><summary>The ${failing} tests that do not pass, with the reason</summary>
<div class="table-wrap" role="region" aria-label="Game Boy tests that do not pass" tabindex="0"><table class="grade-table"><thead><tr><th scope="col">Test</th><th scope="col">Suite</th><th scope="col">What happened</th></tr></thead><tbody>${fails}</tbody></table></div></details>`
    : '<p class="grade-none">Every graded test passes on both machines.</p>';
  const passes = gb.results
    .filter((r) => r.outcome === 'pass')
    .map((r) => `<li><code>${esc(r.name)}</code></li>`)
    .join('');
  return `<p class="grade-summary"><span class="grade-big">${passed} / ${gb.results.length}</span> graded tests pass.</p>
<div class="table-wrap" role="region" aria-label="Game Boy results by suite" tabindex="0"><table class="grade-table"><thead><tr><th scope="col">Suite</th><th scope="col">Passed</th><th scope="col">Status</th></tr></thead><tbody>${rows}</tbody></table></div>
${failTable}
<details class="grade-passes"><summary>The ${passed} tests that pass</summary><ul>${passes}</ul></details>
${gambatteHtml(gb.gambatte)}
<p class="small muted">${esc(gb.testsuite)}, run headless. Blargg's tests report over the serial port, in cartridge RAM, or on screen (compared with their reference picture); Mooneye's end with LD B,B and pass with 3 5 8 13 21 34 in B C D E H L; dmg-acid2, cgb-acid2 and the picture tests (Bully, Strikethrough, TurtleTests, Scribbltests, little-things firstwhite, cgb-acid-hell) must equal their reference pictures pixel for pixel. Each machine runs the tests written for it: ${gb.notForDmg} Mooneye tests (counting wilbertpol's fork) are for other models than the DMG${gb.notForCgb === undefined ? '' : `, and ${gb.notForCgb} for other models than the Game Boy Color`}.</p>`;
}

/** Gambatte's hardware tests, by the folder (the part of the chip) they test. */
function gambatteHtml(g: NonNullable<Grade['gameboy']>['gambatte']): string {
  if (!g) return '';
  const cell = ([p, t]: [number, number]) => (t === 0 ? '<td class="num muted">none</td>' : `<td class="num">${p} / ${t}</td>`);
  const rows = g.groups.map((r) => `<tr><th scope="row"><code>${esc(r.dir)}</code></th>${cell(r.dmg)}${cell(r.cgb)}</tr>`).join('');
  return `<h3 class="pixel-label grade-sub">Gambatte's hardware tests</h3>
<p class="grade-summary"><span class="grade-big">${g.dmg.passed} / ${g.dmg.total}</span> on the DMG and <span class="grade-big">${g.cgb.passed} / ${g.cgb.total}</span> on the Game Boy Color.</p>
<details class="grade-passes grade-folders"><summary>By folder</summary><div class="table-wrap" role="region" aria-label="Gambatte's tests by folder" tabindex="0"><table class="grade-table"><thead><tr><th scope="col">Folder</th><th scope="col">DMG</th><th scope="col">Game Boy Color</th></tr></thead><tbody>${rows}</tbody></table></div></details>
<p class="small muted">${esc(g.commit)}, graded by the rules of Gambatte's own test runner: each ROM runs 15 frames' time from power on, then must print the hex digits its file name gives, keep the sound silent or changing as the name says, or equal its reference picture. Thousands of these tests each time one register access to the clock cycle, so the counts move a little with every timing change.</p>`;
}
