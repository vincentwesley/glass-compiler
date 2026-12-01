import { test } from '@playwright/test';

// Regenerates the hub's Glass Language Tools screenshot. Run with: SCREENSHOTS=1 npm run test:e2e -w @glass/tools -- screenshots
test.skip(!process.env.SCREENSHOTS, 'Set SCREENSHOTS=1 to regenerate docs/screenshots.');

test('screenshot dark', async ({ page }, info) => {
  test.skip(info.project.name !== 'desktop', 'desktop only');
  await page.addInitScript(() => localStorage.setItem('glass-tools-tour-done', '1'));
  await page.goto('./');
  await page.locator('.problem', { hasText: 'total() takes 1 argument' }).click();
  await page.locator('#cursor', { hasText: 'fn total(n)' }).waitFor();
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({ path: '../../docs/screenshots/tools-desktop-dark.png' });
});
