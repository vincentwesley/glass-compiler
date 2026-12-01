// The recorded grade, rendered into the page at build time (it shows without JavaScript).

export interface Grade {
  member: string;
  testsuite: string;
  suites: { name: string; passed: number; failed: number; skipped: number; total: number }[];
  tests: { name: string; what?: string; outcome: 'pass' | 'fail' | 'skip'; reason?: string }[];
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
    .slice(1)
    .map((x) => `${esc(x.name)}: ${x.passed} / ${x.total}.`)
    .join(' ')}</p>`;
}
