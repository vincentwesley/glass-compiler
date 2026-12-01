import { test } from '@playwright/test';

// Regenerates the hub's Glass Kernel screenshot. Run with: SCREENSHOTS=1 npm run test:e2e -w @glass/kernel -- screenshots
test.skip(!process.env.SCREENSHOTS, 'Set SCREENSHOTS=1 to regenerate docs/screenshots.');

test('screenshot dark', async ({ page }, info) => {
  test.skip(info.project.name !== 'desktop', 'desktop only');
  await page.addInitScript(() => localStorage.setItem('glass-kernel-tour-done', '1'));
  await page.goto('./');
  // Glass OS at its shell, after running a Pane program and ps.
  await page.locator('#machine-status', { hasText: 'Waiting for input' }).waitFor();
  await page.locator('#follow-pick').selectOption('fizzbuzz');
  await page.getByRole('button', { name: 'Run it in the shell' }).click();
  await page.locator('#follow', { hasText: 'Output: the same' }).waitFor();
  await page.locator('#terminal').click();
  await page.keyboard.type('ps');
  await page.keyboard.press('Enter');
  await page.locator('#terminal', { hasText: 'running' }).waitFor();
  await page.locator('#machine-status', { hasText: 'Waiting for input' }).waitFor();
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({ path: '../../docs/screenshots/kernel-desktop-dark.png' });
});
