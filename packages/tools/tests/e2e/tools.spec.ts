import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

function watch(page: Page) {
  const problems: string[] = [];
  page.on('console', (m) => {
    if (m.type() === 'error' || m.type() === 'warning') problems.push(m.text());
  });
  page.on('pageerror', (e) => problems.push(e.message));
  page.on('request', (r) => {
    if (!r.url().startsWith('http://localhost:')) problems.push(`off-origin request: ${r.url()}`);
  });
  return problems;
}

async function open(page: Page, theme?: 'light') {
  await page.addInitScript((t) => {
    localStorage.setItem('glass-tools-tour-done', '1');
    if (t) localStorage.setItem('glass-theme', t);
  }, theme);
  await page.goto('./');
  await expect(page.locator('#problems')).toContainText('totl');
}

/** The editor is CodeMirror in a shadow root. */
const content = (page: Page) => page.locator('#editor .cm-content');

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: the server reports the mistakes and keeps going; no errors, no other origins, no overflow, axe clean`, async ({ page }) => {
    const problems = watch(page);
    await open(page, theme === 'light' ? 'light' : undefined);
    const list = page.locator('#problems');
    await expect(list).toContainText('Expected ";" after the variable\'s value');
    await expect(list).toContainText('total() takes 1 argument (n), but this call gives 2');
    await expect(list).toContainText('Nothing declares "totl"');
    await expect(list).toContainText('Expected ")" to close the bracket');
    await expect(page.locator('#outline')).toContainText('total');
    await expect(page.locator('#messages')).toContainText('textDocument/publishDiagnostics');
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    const r = await new AxeBuilder({ page }).analyze();
    expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    expect(problems).toEqual([]);
  });
}

test('hover, go to definition and references follow the cursor', async ({ page }) => {
  await open(page);
  // Click a problem to put the cursor on "total(10, 20)".
  await page.locator('.problem', { hasText: 'total() takes 1 argument' }).click();
  await expect(page.locator('#cursor')).toContainText('fn total(n)');
  await expect(page.locator('#cursor')).toContainText('Adds up the numbers from 1 to n.');
  await expect(page.locator('#cursor')).not.toContainText('A program with mistakes');
  await page.getByRole('button', { name: 'Find references' }).click();
  await expect(page.locator('#cursor')).toContainText('2 references');
  await page.getByRole('button', { name: 'Go to definition' }).click();
  await expect(page.locator('#cursor-meta')).toContainText('line 4');
});

test('typing fixes a problem, and rename refuses to capture another name', async ({ page }) => {
  await open(page);
  await page.locator('.problem', { hasText: 'Nothing declares "totl"' }).click();
  await page.keyboard.press('End');
  // "print totl(5);" -> select the name and type the right one.
  await page.locator('.problem', { hasText: 'Nothing declares "totl"' }).click();
  await page.keyboard.type('total');
  await expect(page.locator('#problems')).not.toContainText('totl');
  await expect(page.locator('#messages')).toContainText('textDocument/didChange');
  // Put the cursor on the parameter n, then try to rename it to i, which the function already uses.
  await page.evaluate(() => {
    const g = (window as unknown as { __glass: { editor: { text(): string; select(o: number): void } } }).__glass;
    g.editor.select(g.editor.text().indexOf('total(n)') + 6);
  });
  await expect(page.locator('#rename-to')).toHaveValue('n');
  await page.locator('#rename-to').fill('i');
  await page.getByRole('button', { name: 'Rename', exact: true }).click();
  await expect(page.locator('#rename-result')).toContainText('would change what another name refers to');
  await page.locator('#rename-to').fill('limit');
  await page.getByRole('button', { name: 'Rename', exact: true }).click();
  await expect(page.locator('#rename-result')).toContainText('Renamed 2 places');
  await expect(content(page)).toContainText('fn total(limit)');
});

test('formats an example program and serves the VS Code extension', async ({ page }) => {
  await open(page);
  await page.locator('#example').selectOption('fizzbuzz');
  await expect(page.locator('#problems')).toContainText('No problems');
  await page.getByRole('button', { name: 'Format' }).click();
  await expect(page.locator('#editor-meta')).toHaveText('already formatted');
  const res = await page.request.get('pane-language-1.0.0.vsix');
  expect(res.status()).toBe(200);
  expect((await res.body()).subarray(0, 2).toString()).toBe('PK');
});
