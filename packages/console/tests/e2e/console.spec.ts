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

async function open(page: Page, opts: { theme?: 'light' } = {}) {
  await page.addInitScript((theme) => {
    localStorage.setItem('glass-console-tour-done', '1');
    if (theme) localStorage.setItem('glass-theme', theme);
  }, opts.theme);
  await page.goto('./');
  await expect(page.locator('#machine-status')).toContainText('Br8kout');
}
const pause = async (page: Page) => {
  if ((await page.getByTestId('run').textContent()) === 'Pause') await page.getByTestId('run').click();
  await expect(page.locator('#machine-status')).toContainText('Paused');
};
const state = (page: Page) => page.evaluate(() => (window as unknown as { __glass: { state: { pc: number; frame: number; v: number[]; steps: number } } }).__glass.state);

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: loads and runs, no errors, no other origins, no overflow, axe clean`, async ({ page }) => {
    const problems = watch(page);
    await open(page, { theme: theme === 'light' ? 'light' : undefined });
    await expect(page.locator('#machine-status')).toContainText('Running');
    await expect.poll(async () => (await state(page)).frame).toBeGreaterThan(30);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    const r = await new AxeBuilder({ page }).analyze();
    expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    expect(problems).toEqual([]);
  });
}

test('steps one instruction, and goes back', async ({ page }) => {
  await open(page);
  await pause(page);
  const before = await state(page);
  await page.getByRole('button', { name: 'Step', exact: true }).click();
  const after = await state(page);
  expect(after.steps + after.frame).toBeGreaterThan(before.steps + before.frame);
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  expect(await state(page)).toMatchObject({ pc: before.pc, steps: before.steps, frame: before.frame });
});

test('clicking a lit pixel names the instruction that drew it', async ({ page }) => {
  await open(page);
  // Br8kout draws its bricks over its first frames: wait for them, then pause.
  await expect.poll(async () => (await state(page)).frame).toBeGreaterThan(90);
  await pause(page);
  const canvas = page.locator('#screen');
  const box = (await canvas.boundingBox())!;
  await canvas.click({ position: { x: (box.width / 64) * 8.5, y: (box.height / 32) * 2.5 } });
  await expect(page.locator('#pixel-explain')).toContainText('It was last flipped by DRW');
  await expect(page.locator('.crow.is-selected')).toContainText('DRW');
  await canvas.press('ArrowRight');
  await expect(page.locator('#pixel-explain')).toContainText('Pixel (9, 2)');
});

test('the keyboard and the keypad press CHIP-8 keys', async ({ page }) => {
  await open(page);
  await page.keyboard.down('d');
  await expect(page.locator('.key[data-key="9"]')).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.up('d');
  await expect(page.locator('.key[data-key="9"]')).toHaveAttribute('aria-pressed', 'false');
  const key = page.locator('.key[data-key="7"]');
  await key.dispatchEvent('pointerdown', { pointerId: 1 });
  await expect(key).toHaveAttribute('aria-pressed', 'true');
  await key.dispatchEvent('pointerup', { pointerId: 1 });
  await expect(key).toHaveAttribute('aria-pressed', 'false');
});

test('every bundled program loads and runs without stopping', async ({ page }) => {
  await open(page);
  const ids = await page.locator('#rom option').evaluateAll((os) => os.map((o) => (o as HTMLOptionElement).value).filter(Boolean));
  expect(ids).toHaveLength(7);
  for (const id of ids) {
    await page.locator('#rom').selectOption(id);
    await expect(page.locator('#machine-status')).toContainText('Running');
    await page.waitForTimeout(300);
    await expect(page.locator('#machine-error')).toBeHidden();
  }
});

test('a broken program stops with the reason, and the quirks can be changed', async ({ page }) => {
  await open(page);
  await page.locator('#rom-file').setInputFiles({ name: 'bad.ch8', mimeType: 'application/octet-stream', buffer: Buffer.from([0x00, 0xee]) });
  await expect(page.locator('#machine-error')).toContainText('return with an empty stack');
  await expect(page.locator('#machine-status')).toContainText('Stopped');
  await page.locator('.settings summary').click();
  await page.getByRole('button', { name: "Use the COSMAC VIP's" }).click();
  for (const id of ['q-vfReset', 'q-displayWait', 'q-clipping']) await expect(page.locator(`#${id}`)).toBeChecked();
});

test('the same file can be opened again after picking an example', async ({ page }) => {
  await open(page);
  const file = { name: 'bad.ch8', mimeType: 'application/octet-stream', buffer: Buffer.from([0x00, 0xee]) };
  await page.locator('#rom-file').setInputFiles(file);
  await expect(page.locator('#machine-error')).toContainText('return with an empty stack');
  // The picker is cleared after reading, so the browser fires a change for the same file next time.
  expect(await page.locator('#rom-file').inputValue()).toBe('');
  const first = await page.locator('#rom option[value]:not([value=""])').first().getAttribute('value');
  await page.locator('#rom').selectOption(first!);
  await expect(page.locator('#machine-error')).toBeHidden();
  await page.locator('#rom-file').setInputFiles(file);
  await expect(page.locator('#machine-error')).toContainText('return with an empty stack');
});

test('the grade shows the recorded results, even without JavaScript', async ({ browser }) => {
  const ctx = await browser.newContext({ javaScriptEnabled: false });
  const page = await ctx.newPage();
  await page.goto('./');
  await expect(page.locator('.noscript')).toContainText('JavaScript is needed');
  await expect(page.locator('.grade-summary')).toContainText('9 / 9');
  await expect(page.locator('.grade-table')).toContainText('8-scrolling');
  await ctx.close();
});
