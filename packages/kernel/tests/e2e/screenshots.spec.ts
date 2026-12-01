import { test } from '@playwright/test';

// Regenerates the hub's Glass Kernel screenshot. Run with: SCREENSHOTS=1 npm run test:e2e -w @glass/kernel -- screenshots
test.skip(!process.env.SCREENSHOTS, 'Set SCREENSHOTS=1 to regenerate docs/screenshots.');

test('screenshot dark', async ({ page }, info) => {
  test.skip(info.project.name !== 'desktop', 'desktop only');
  await page.addInitScript(() => localStorage.setItem('glass-kernel-tour-done', '1'));
  await page.goto('./');
  await page.getByTestId('program').selectOption('paging');
  await page.locator('#speed').selectOption('20000');
  await page.locator('#machine-status', { hasText: 'Switched off' }).waitFor();
  // Back to the third page fault, mid-program, in supervisor mode.
  await page.locator('.trap', { hasText: 'store page fault' }).first().getByRole('button', { name: 'Go' }).click();
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({ path: '../../docs/screenshots/kernel-desktop-dark.png' });
});
