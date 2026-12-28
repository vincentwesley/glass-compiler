import { expect, test } from '@playwright/test';

// Found 29 Dec 2026: with a phone's text turned up (150% and more) on a 360px screen, the test-suite table ran past
// the edge of its panel and the page. Android's largest setting is 200%: 32px instead of 16.
test.use({
  viewport: { width: 360, height: 780 },
  launchOptions: {
    ...(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {}),
    args: ['--blink-settings=defaultFontSize=32'],
  },
});

test('200% text: the test-suite table stays on screen', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('glass-small-c-tour-done', '1'));
  await page.goto('./');
  const table = page.locator('.grade-table').first();
  await table.scrollIntoViewIfNeeded();
  await expect(table).toBeVisible();
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).fontSize)).toBe('32px');
  const right = await table.evaluate((t) => Math.max(...[t, ...t.querySelectorAll('th, td')].map((x) => x.getBoundingClientRect().right)));
  expect(right).toBeLessThanOrEqual(await page.evaluate(() => document.documentElement.clientWidth) + 1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
});
