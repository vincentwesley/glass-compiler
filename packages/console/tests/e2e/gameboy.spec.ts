import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';

const recorded: { results: { name: string; outcome: string }[] } = JSON.parse(readFileSync(new URL('../../results.json', import.meta.url), 'utf8')).gameboy;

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
    localStorage.setItem('glass-gameboy-tour-done', '1');
    if (theme) localStorage.setItem('glass-theme', theme);
  }, opts.theme);
  await page.goto('gameboy/');
  await expect(page.locator('#machine-status')).toContainText("Conway's Life");
}
type S = { pc: number; frame: number; steps: number; cycles: number; ly: number };
const state = (page: Page) => page.evaluate(() => (window as unknown as { __glass: { state: S } }).__glass.state);
const pause = async (page: Page) => {
  if ((await page.getByTestId('run').textContent()) === 'Pause') await page.getByTestId('run').click();
  await expect(page.locator('#machine-status')).toContainText('Paused');
};

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: the Game Boy runs, no errors, no other origins, no overflow, axe clean`, async ({ page }) => {
    const problems = watch(page);
    await open(page, { theme: theme === 'light' ? 'light' : undefined });
    await expect.poll(async () => (await state(page)).frame).toBeGreaterThan(20);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    const r = await new AxeBuilder({ page }).analyze();
    expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    expect(problems).toEqual([]);
  });
}

test('dmg-acid2 draws, and a pixel is traced to its layer and tile', async ({ page }) => {
  await open(page);
  await page.locator('#rom').selectOption('acid2');
  await expect.poll(async () => (await state(page)).frame).toBeGreaterThan(30);
  await pause(page);
  const canvas = page.locator('#screen');
  const box = (await canvas.boundingBox())!;
  // The nose is a sprite.
  await canvas.click({ position: { x: (box.width / 160) * 80.5, y: (box.height / 144) * 64.5 } });
  await expect(page.locator('#pixel-explain')).toContainText('It comes from the sprite');
  await expect(page.locator('#tile-note')).toContainText('Outlined');
  // The light surround is background.
  await canvas.click({ position: { x: (box.width / 160) * 4.5, y: (box.height / 144) * 40.5 } });
  await expect(page.locator('#pixel-explain')).toContainText(/background|window/);
  await expect(page.locator('#oam')).toContainText('X-flip');
});

test('cgb-acid2 runs on a Game Boy Color: colours, palettes and two VRAM banks', async ({ page }) => {
  await open(page);
  await page.locator('#rom').selectOption('cgb-acid2');
  await expect.poll(async () => (await state(page)).frame).toBeGreaterThan(30);
  await pause(page);
  await expect(page.locator('.cgb-pals')).toBeVisible();
  await expect(page.locator('#tile-note')).toContainText('bank 0 above bank 1');
  const canvas = page.locator('#screen');
  const box = (await canvas.boundingBox())!;
  await canvas.click({ position: { x: (box.width / 160) * 80.5, y: (box.height / 144) * 72.5 } });
  await expect(page.locator('#pixel-explain')).toContainText(/palette \d turns into #[0-9a-f]{6}/);
});

test('steps one instruction and back, exactly', async ({ page }) => {
  await open(page);
  await pause(page);
  const before = await state(page);
  await page.getByRole('button', { name: 'Step', exact: true }).click();
  const after = await state(page);
  expect(after.steps).toBe(before.steps + 1);
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  expect(await state(page)).toMatchObject({ pc: before.pc, steps: before.steps, cycles: before.cycles });
  await expect(page.locator('.crow.is-exec')).toBeVisible();
});

test('buttons from the keyboard and the pad', async ({ page }) => {
  await open(page);
  await page.keyboard.down('ArrowRight');
  await expect(page.locator('.gbkey-right')).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.up('ArrowRight');
  await expect(page.locator('.gbkey-right')).toHaveAttribute('aria-pressed', 'false');
  const start = page.locator('.gbkey-enter');
  await start.dispatchEvent('pointerdown', { pointerId: 1 });
  await expect(start).toHaveAttribute('aria-pressed', 'true');
  await start.dispatchEvent('pointerup', { pointerId: 1 });
});

test('a cartridge with a missing opcode stops with the reason', async ({ page }) => {
  await open(page);
  const rom = Buffer.alloc(0x8000);
  rom[0x100] = 0xdd;
  await page.locator('#rom-file').setInputFiles({ name: 'bad.gb', mimeType: 'application/octet-stream', buffer: rom });
  await expect(page.locator('#machine-error')).toContainText('opcode DD at 0100 does not exist');
});

test('the grade shows without JavaScript, with every failure explained', async ({ browser }) => {
  const ctx = await browser.newContext({ javaScriptEnabled: false });
  const page = await ctx.newPage();
  await page.goto('gameboy/');
  await expect(page.locator('.grade-summary').first()).toContainText('graded tests pass');
  await expect(page.locator('.grade-summary').nth(1)).toContainText('on the Game Boy Color');
  await expect(page.locator('.grade-folders table')).toContainText('sprites');
  await expect(page.locator('.grade-table').first()).toContainText("Blargg's tests");
  // Every test that doesn't pass is listed with its reason; today there are none.
  const failing = recorded.results.filter((r) => r.outcome !== 'pass');
  const first = failing[0];
  if (first) await expect(page.locator('.grade-table').nth(1)).toContainText(first.name);
  else await expect(page.locator('.grade-none')).toContainText('Every graded test passes');
  if (first) await expect(page.locator('.grade-fails summary')).toContainText(`The ${failing.length} tests that do not pass`);
  await expect(page.locator('.grade-passes:not(.grade-folders, .grade-fails) summary')).toContainText(`The ${recorded.results.length - failing.length} tests that pass`);
  await ctx.close();
});

test('the CHIP-8 page and the Game Boy link to each other', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('glass-console-tour-done', '1');
    localStorage.setItem('glass-gameboy-tour-done', '1');
  });
  await page.goto('./');
  await page.getByRole('link', { name: 'Game Boy' }).first().click();
  await expect(page).toHaveURL(/\/console\/gameboy\/$/);
  await page.getByRole('link', { name: 'CHIP-8' }).click();
  await expect(page).toHaveURL(/\/console\/$/);
});
