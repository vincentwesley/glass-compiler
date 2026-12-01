import { test } from '@playwright/test';

// Regenerates the hub's Glass Console screenshot. Run with: SCREENSHOTS=1 npm run test:e2e -w @glass/console -- screenshots
test.skip(!process.env.SCREENSHOTS, 'Set SCREENSHOTS=1 to regenerate docs/screenshots.');

test('screenshot dark', async ({ page }, info) => {
  test.skip(info.project.name !== 'desktop', 'desktop only');
  await page.addInitScript(() => localStorage.setItem('glass-console-tour-done', '1'));
  await page.goto('./');
  await page.locator('#machine-status', { hasText: 'Running' }).waitFor();
  await page.waitForTimeout(3000);
  await page.getByTestId('run').click();
  const canvas = page.locator('#screen');
  const box = (await canvas.boundingBox())!;
  await canvas.click({ position: { x: (box.width / 64) * 8.5, y: (box.height / 32) * 2.5 } });
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({ path: '../../docs/screenshots/console-desktop-dark.png' });
});

test('screenshot Game Boy dark', async ({ page }, info) => {
  test.skip(info.project.name !== 'desktop', 'desktop only');
  await page.addInitScript(() => localStorage.setItem('glass-gameboy-tour-done', '1'));
  await page.goto('gameboy/');
  await page.locator('#rom').selectOption('acid2');
  await page.locator('#machine-status', { hasText: 'Running' }).waitFor();
  await page.waitForTimeout(1500);
  await page.getByTestId('run').click();
  const canvas = page.locator('#screen');
  const box = (await canvas.boundingBox())!;
  await canvas.click({ position: { x: (box.width / 160) * 80.5, y: (box.height / 144) * 64.5 } });
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({ path: '../../docs/screenshots/gameboy-desktop-dark.png' });
});
