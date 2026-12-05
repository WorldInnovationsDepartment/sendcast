// 9.2: connect an account of the fake connector from start to finish, then check and disconnect.
import { test, expect } from './fixtures.mjs';

test('connect a fake account through its browser login', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/accounts');
  await expect(page.getByText('No account is connected yet.')).toBeVisible();
  await page.locator('[data-connect="fake"]').click();

  // The redirect address to register, ready to copy.
  await expect(page.locator('#redirect-uri')).toHaveValue(instance.url + '/connect/fake/callback');
  await expect(page.locator('.steps li')).toContainText(['Create an app in the fake developer portal.']);
  await expect(page.locator('#start-login')).toBeDisabled();

  await page.getByLabel('Client ID').fill('client-1');
  await page.getByLabel('Client secret').fill('secret-1');
  await page.getByRole('button', { name: 'Save keys' }).click();
  await expect(page.locator('#flash')).toHaveText('Keys saved');
  await expect(page.locator('#start-login')).toBeEnabled();

  // The fake platform approves at once and sends the browser back.
  await page.locator('#start-login').click();
  await expect(page.getByRole('heading', { name: 'Connected' })).toBeVisible();
  await expect(page.getByText('Connected: Fake Person.')).toBeVisible();

  await page.getByRole('link', { name: 'Back to accounts' }).click();
  const row = page.locator('[data-account]').filter({ hasText: 'Fake Person' });
  await expect(row.locator('.badge')).toHaveText('ok');

  await row.getByRole('button', { name: 'Check' }).click();
  await expect(row.locator('.result')).toHaveText('Works');

  page.once('dialog', (d) => d.accept());
  await row.getByRole('button', { name: 'Disconnect' }).click();
  await expect(page.locator('[data-account]').filter({ hasText: 'Fake Person' })).toHaveCount(0);
});
