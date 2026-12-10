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

interface S {
  pc: number;
  prv: number;
  ticks: number;
  off: number | null;
  traps: { cause: number }[];
}
const state = (page: Page) => page.evaluate(() => (window as unknown as { __glass: { state: S } }).__glass.state);

async function open(page: Page, opts: { theme?: 'light'; program?: string } = {}) {
  await page.addInitScript((theme) => {
    localStorage.setItem('glass-kernel-tour-done', '1');
    if (theme) localStorage.setItem('glass-theme', theme);
  }, opts.theme);
  await page.goto('./');
  await expect(page.locator('#machine-status')).toContainText('Glass OS');
  if (opts.program) {
    await page.getByTestId('program').selectOption(opts.program);
    await expect(page.locator('#machine-status')).toContainText(opts.program === 'paging' ? 'Paging' : 'Traps');
  }
}

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: Glass OS boots to its shell, takes typed commands, and the panels read the kernel; axe clean`, async ({ page }) => {
    const problems = watch(page);
    await open(page, { theme: theme === 'light' ? 'light' : undefined });
    await expect(page.locator('#machine-status')).toContainText('Waiting for input', { timeout: 20_000 });
    await expect(page.locator('#terminal')).toContainText('Glass OS is booting');
    await expect(page.locator('#procs')).toContainText('sh');
    await expect(page.locator('#procs')).toContainText('for a line from the console');
    await page.locator('#terminal').click();
    await page.keyboard.type('echo through glass > note');
    await page.keyboard.press('Enter');
    await expect(page.locator('#files')).toContainText('note', { timeout: 20_000 });
    await page.keyboard.type('ls');
    await page.keyboard.press('Enter');
    await expect(page.locator('#terminal')).toContainText('fizzbuzz.wasm', { timeout: 20_000 });
    await page.locator('#files').getByRole('button', { name: 'note' }).click();
    await expect(page.locator('#files .file-view')).toHaveText('through glass\n');
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    const r = await new AxeBuilder({ page }).analyze();
    expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    expect(problems).toEqual([]);
  });
}

test('follows a Pane program through WebAssembly and Glass Wasm into a Glass OS process', async ({ page }) => {
  const problems = watch(page);
  await open(page);
  await expect(page.locator('#machine-status')).toContainText('Waiting for input', { timeout: 20_000 });
  await page.locator('#follow-pick').selectOption('fizzbuzz');
  await page.getByRole('button', { name: 'Run it in the shell' }).click();
  await expect(page.locator('#follow')).toContainText('Output: the same as its own page', { timeout: 30_000 });
  await expect(page.locator('#terminal')).toContainText('FizzBuzz');
  await expect(page.locator('#follow a', { hasText: 'Step through it in Glass Wasm' })).toHaveAttribute('href', /^\.\.\/wasm\/#wasm=/);
  await expect(page.locator('#follow a', { hasText: 'Open it in Glass Compiler' })).toHaveAttribute('href', /^\.\.\/#code=/);
  expect(problems).toEqual([]);
});

test('#follow= picks the program that another page linked to', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('glass-kernel-tour-done', '1'));
  await page.goto('./#follow=qsort');
  await expect(page.locator('#follow-pick')).toHaveValue('qsort');
});

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: runs the traps program to the end, no errors, no other origins, no overflow, axe clean`, async ({ page }) => {
    const problems = watch(page);
    await open(page, { theme: theme === 'light' ? 'light' : undefined, program: 'traps' });
    await page.locator('#speed').selectOption('20000');
    await expect(page.locator('#machine-status')).toContainText('Switched off', { timeout: 15_000 });
    await expect(page.locator('#terminal')).toContainText('1 + 2 + ... + 2000 = 2001000');
    await expect(page.locator('#traps')).toContainText('illegal instruction');
    await expect(page.locator('#traps')).toContainText('machine timer interrupt');
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    const r = await new AxeBuilder({ page }).analyze();
    expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    expect(problems).toEqual([]);
  });
}

test('steps one instruction, and goes back', async ({ page }) => {
  await open(page, { program: 'traps' });
  if ((await page.getByTestId('run').textContent()) === 'Pause') await page.getByTestId('run').click();
  await page.getByRole('button', { name: 'Reset' }).click();
  const before = await state(page);
  expect(before).toMatchObject({ ticks: 0, pc: 0x80000000, prv: 3 });
  await page.getByRole('button', { name: 'Step', exact: true }).click();
  expect((await state(page)).ticks).toBe(1);
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  expect(await state(page)).toMatchObject({ ticks: 0, pc: before.pc });
});

test('walks a virtual address through the page table', async ({ page }) => {
  await open(page, { program: 'paging' });
  await page.locator('#speed').selectOption('20000');
  await expect(page.locator('#machine-status')).toContainText('Switched off', { timeout: 15_000 });
  await expect(page.locator('#terminal')).toContainText('Page fault at 0x00802000');
  // Go back to the first page fault: the user program is running in user mode, paging on.
  await page.locator('.trap', { hasText: 'store page fault' }).last().getByRole('button', { name: 'Go' }).click();
  expect((await state(page)).prv).toBe(1);
  await page.locator('#walk-addr').fill('0x00400000');
  await page.locator('#walk-kind').selectOption('0');
  await page.getByRole('button', { name: 'Walk', exact: true }).click();
  // The kernel (supervisor mode) may not run the user's code: the walk says why.
  await expect(page.locator('#walk')).toContainText('level 0');
  await expect(page.locator('#walk')).toContainText('supervisor mode may never run code from a user page');
  // Its own superpage over the UART translates.
  await page.locator('#walk-addr').fill('0x10000000');
  await page.locator('#walk-kind').selectOption('2');
  await page.getByRole('button', { name: 'Walk', exact: true }).click();
  await expect(page.locator('#walk')).toContainText('4 MiB superpage');
  await expect(page.locator('#walk')).toContainText('Physical address 10000000');
  await page.locator('#walk-addr').fill('0x00803000');
  await page.getByRole('button', { name: 'Walk', exact: true }).click();
  await expect(page.locator('#walk')).toContainText('not valid: page fault');
});

test('a breakpoint stops the run', async ({ page }) => {
  await open(page, { program: 'traps' });
  if ((await page.getByTestId('run').textContent()) === 'Pause') await page.getByTestId('run').click();
  await page.getByRole('button', { name: 'Reset' }).click();
  await page.getByRole('button', { name: 'Breakpoint at 80000004' }).click();
  await page.getByTestId('run').click();
  await expect(page.locator('#machine-status')).toContainText('At a breakpoint');
  expect((await state(page)).pc).toBe(0x80000004);
});
