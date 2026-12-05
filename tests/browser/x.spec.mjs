// 11.3 in the composer: X's own counting, the link price note, and the long-posts setting.
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a', '--x'] });

const card = (page, id) => page.locator(`.target[data-account-id="${id}"]`);

test('an X target counts a long link as 23 and notes the higher price of a link', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.x}"]`).click();
  const link = 'https://example.com/' + 'p'.repeat(300);
  await page.locator('#shared-text').fill('Read this 👨‍👩‍👧 ' + link);
  const x = card(page, instance.accounts.x);
  // "Read this " is 10, the family emoji 2, the space 1, the link 23.
  await expect(x.locator('[data-counter]')).toHaveText('36 / 280');
  await expect(x.locator('[data-errors]')).toBeEmpty();
  await expect(x.locator('[data-warnings]')).toContainText('X charges more for a post with a link');
  await page.locator('#shared-text').fill('No link here.');
  await expect(x.locator('[data-warnings]')).toBeEmpty();
});

test('long posts: the setting raises the limit to 25,000', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.x}"]`).click();
  await page.locator('#shared-text').fill('a'.repeat(300));
  const x = card(page, instance.accounts.x);
  await expect(x.locator('[data-counter]')).toHaveText('300 / 280');
  await expect(x.locator('[data-errors]')).toContainText('X allows 280 characters; this text counts 300');

  await page.goto(`${instance.url}/accounts/${instance.accounts.x}/settings`);
  const box = page.locator('input[name="long_posts"]');
  await expect(box).not.toBeChecked();
  await box.check();
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.locator('#flash')).toHaveText('Saved');
  const accounts = await api('list-accounts', {});
  expect(accounts.find((a) => a.id === instance.accounts.x).settings.long_posts).toBe(true);
  await page.reload();
  await expect(page.locator('input[name="long_posts"]')).toBeChecked();

  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.x}"]`).click();
  await page.locator('#shared-text').fill('a'.repeat(300));
  await expect(card(page, instance.accounts.x).locator('[data-counter]')).toHaveText('300 / 25000');
});
