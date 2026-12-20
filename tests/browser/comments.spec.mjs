// Comments under published posts: the comment field, links to another account's copy of the post,
// its checks, and the comment's state after publishing.
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--x', '--site', '--comments'] });

const card = (page, id) => page.locator(`.target[data-account-id="${id}"]`);

test('an X reply links to the site copy and is posted once the site has published', async ({ signedIn: page, instance }) => {
  const { x, site } = instance.accounts;
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${x}"]`).click();
  await page.locator(`#accounts [data-account-id="${site}"]`).click();
  await page.locator('#shared-text').fill('Sendcast now posts comments under published posts.');
  await card(page, site).locator('summary', { hasText: 'Options' }).click();
  await card(page, site).locator('[data-option="title"]').fill('Comments under posts');

  // The site takes no comments; X does.
  await expect(card(page, site).locator('[data-comment]')).toHaveCount(0);
  const xc = card(page, x);
  await xc.locator('[data-comment] summary').click();
  await xc.locator('[data-comment-text]').fill('Full write-up:');
  await xc.getByRole('button', { name: 'Insert link to danylo.dev' }).click();
  await expect(xc.locator('[data-comment-text]')).toHaveValue(`Full write-up: {link:${site}}`);
  // "Full write-up: " is 15, the link counts 23 like every link on X.
  await expect(xc.locator('[data-comment-counter]')).toHaveText('38 / 280');
  await expect(xc.locator('[data-comment-warnings]')).toContainText('X charges more for a reply with a link');
  await expect(xc.locator('[data-comment-preview]')).toContainText('→ danylo.dev link');

  await page.locator('#publish-now').click();
  await expect(page).toHaveURL(/\/calendar/);
  await page.goto(instance.url + '/calendar?view=list');
  const row = page.locator('.comment-row[data-comment-state="posted"]');
  await expect(async () => {
    await page.reload();
    await expect(row).toHaveCount(1, { timeout: 1000 });
  }).toPass({ timeout: 15_000 });
  await expect(row).toContainText('comment posted');
  await expect(row.locator('a')).toHaveAttribute('href', /https:\/\/x\.com\/danylo\/status\/\d+/);

  // X received the reply under the post, with the site's published address in place of the link.
  const received = await (await fetch(instance.standins.x + '/_received')).json();
  const tweets = received.filter((r) => r.path === '/2/tweets');
  expect(tweets).toHaveLength(2);
  expect(tweets[1].body.reply.in_reply_to_tweet_id).toBeTruthy();
  expect(tweets[1].body.text).toBe(`Full write-up: ${instance.standins.site}/blog/comments-under-posts/`);
});

test('comment problems show under the comment field', async ({ signedIn: page, instance }) => {
  const { x, linkedin } = instance.accounts;
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${x}"]`).click();
  await page.locator(`#accounts [data-account-id="${linkedin}"]`).click();
  await page.locator('#shared-text').fill('Hello');
  const xc = card(page, x);
  await xc.locator('[data-comment] summary').click();
  await xc.locator('[data-comment-text]').fill('a'.repeat(300));
  await expect(xc.locator('[data-comment-counter]')).toHaveText('300 / 280');
  await expect(xc.locator('[data-comment-errors]')).toContainText('280');
  await expect(xc.locator('[data-errors]')).toBeEmpty();

  const li = card(page, linkedin);
  await li.locator('[data-comment] summary').click();
  await li.locator('[data-comment-text]').fill('See {link: x}');
  await expect(li.locator('[data-comment-errors]')).toContainText('not written as a link');
  await li.locator('[data-comment-text]').fill('See ');
  await li.getByRole('button', { name: 'Insert link to Danylo on X' }).click();
  await expect(li.locator('[data-comment-errors]')).toBeEmpty();
  await expect(li.locator('[data-comment-counter]')).toHaveText('104 / 1250');
});
