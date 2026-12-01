// The recorded grade, rendered into the page at build time (it shows without JavaScript).

export interface Grade {
  member: string;
  suites: { name: string; passed: number; total: number }[];
  results: { suite: string; name: string; about?: string; outcome: 'pass' | 'fail'; reason?: string }[];
}

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

export function gradeHtml(g: Grade | null): string {
  if (!g) return '<p class="muted">No recorded results yet.</p>';
  const lsp = g.results.filter((r) => r.suite === 'lsp');
  const passed = lsp.filter((r) => r.outcome === 'pass').length;
  const rows = lsp
    .map((r) => `<tr><th scope="row"><code>${esc(r.name)}</code></th><td>${esc(r.about ?? '')}</td><td><span class="badge ${r.outcome === 'pass' ? 'badge-done' : 'badge-err'}">${r.outcome === 'pass' ? 'pass' : 'fail'}</span></td></tr>`)
    .join('');
  return `<p class="grade-summary"><span class="grade-big">${passed} / ${lsp.length}</span> LSP sessions give their known answers.</p>
<p class="small">Each session is real Language Server Protocol traffic: the bundled server is started as an editor starts it, over standard input and output, and every message it sends back (and its exit code) must equal the answer recorded and checked by hand.</p>
<div class="table-wrap" role="region" aria-label="LSP known-answer sessions" tabindex="0"><table class="grade-table"><thead><tr><th scope="col">Session</th><th scope="col">What it checks</th><th scope="col">Result</th></tr></thead><tbody>${rows}</tbody></table></div>
<p class="small muted">${g.suites.map((s) => `${esc(s.name)}: ${s.passed} / ${s.total}`).join(' · ')}. Recorded by <code>scripts/record-results.mjs</code>.</p>`;
}
