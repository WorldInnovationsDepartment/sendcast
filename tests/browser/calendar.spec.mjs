// 9.6: calendar month and list views, filters, open in the composer, failed target with retry.
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b', '--group', 'Music=a', '--failed', 'b'] });

async function schedule(api, instance, text, account, daysAhead) {
  const at = new Date(Date.now() + daysAhead * 86400000).toISOString().replace(/\.\d+Z$/, '+00:00');
  return (await api('schedule-post', { text, accounts: [account], at })).post;
}

test('month and list views show posts with their targets and states', async ({ signedIn: page, instance, api }) => {
  const post = await schedule(api, instance, 'Gig on Saturday', instance.accounts.a, 1);
  await page.goto(instance.url + '/calendar');
  await expect(page.locator('.month')).toBeVisible();
  await expect(page.locator(`.month .post[data-post-id="${post.id}"]`)).toContainText('Gig on Saturday');

  await page.getByRole('link', { name: 'List' }).click();
  const row = page.locator(`.post-row[data-post-id="${post.id}"]`);
  await expect(row.locator('.targets .badge')).toHaveText('scheduled');
  await expect(row.locator('.targets')).toContainText('Fake a');
});

test('filters by account and by group', async ({ signedIn: page, instance, api }) => {
  await schedule(api, instance, 'For a', instance.accounts.a, 1);
  await page.goto(instance.url + '/calendar?view=list');
  await expect(page.locator('.post-row')).toHaveCount(2); // with the failed post of b
  await page.getByLabel('Account').selectOption(instance.accounts.b);
  await page.getByRole('button', { name: 'Filter' }).click();
  await expect(page.locator('.post-row')).toHaveCount(1);
  await expect(page.locator('.post-row')).toContainText('A post the platform refused');
  await page.getByLabel('Account').selectOption('');
  await page.getByLabel('Group').selectOption('Music');
  await page.getByRole('button', { name: 'Filter' }).click();
  await expect(page.locator('.post-row')).toHaveCount(1);
  await expect(page.locator('.post-row')).toContainText('For a');
});

test('open a scheduled post in the composer', async ({ signedIn: page, instance, api }) => {
  const post = await schedule(api, instance, 'Open me', instance.accounts.a, 1);
  await page.goto(instance.url + '/calendar');
  await page.locator(`.month .post[data-post-id="${post.id}"]`).click();
  await expect(page).toHaveURL(instance.url + '/compose/' + post.id);
  await expect(page.locator('#shared-text')).toHaveValue('Open me');
  await expect(page.locator('#when')).not.toHaveValue('');
  await page.locator('#shared-text').fill('Opened and changed');
  await page.getByRole('button', { name: 'Schedule' }).click();
  await expect(page.locator('#flash')).toHaveText('Scheduled');
  expect((await api('get-post', { post_id: post.id })).text).toBe('Opened and changed');
});

test('a failed target is marked, shows its reason and can be retried', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/calendar');
  await expect(page.locator(`.month .post[data-post-id="${instance.failed_post}"]`)).toHaveClass(/has-problem/);
  await page.goto(instance.url + '/calendar?view=list');
  const row = page.locator(`.post-row[data-post-id="${instance.failed_post}"]`);
  await expect(row).toHaveClass(/has-problem/);
  await expect(row.locator('.reason')).toHaveText('Fake refused the post: the text is not allowed');
  await row.getByRole('button', { name: 'Retry' }).click();
  await expect(page.locator('#flash')).toHaveText('Retrying');
  await expect.poll(async () => (await api('get-post', { post_id: instance.failed_post })).targets[0].state).not.toBe('failed');
});
