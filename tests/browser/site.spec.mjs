// 9.5 (site fields) and 12.5: a site article in the composer.
import { test, expect, png, mp4, localInput } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a', '--site'] });

const card = (page, id) => page.locator(`.target[data-account-id="${id}"]`);

test('site fields: the title is required and the slug follows it', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.site}"]`).click();
  await page.locator('#shared-text').fill('The article body.');
  const site = card(page, instance.accounts.site);
  await expect(site.locator('[data-errors]')).toContainText('Site needs a title');
  await site.locator('summary', { hasText: 'Options' }).click();
  await site.locator('[data-option="title"]').fill('Technically My Father');
  await site.locator('[data-option="tags"]').fill('family, essays');
  await expect(site.locator('[data-errors]')).toBeEmpty();
  await page.locator('#when').fill(localInput(2));
  await page.getByRole('button', { name: 'Schedule' }).click();
  await expect(page.locator('#flash')).toHaveText('Scheduled');
  const [post] = await api('list-posts', { include_unscheduled: true });
  const t = post.targets[0];
  expect(t.options.title).toBe('Technically My Father');
  expect(t.options.tags).toEqual(['family', 'essays']);
});

test('insert a video into the article at its public address', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.site}"]`).click();
  await page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`).click();
  await page.locator('#shared-text').fill('Intro.');
  const site = card(page, instance.accounts.site);
  await site.locator('summary', { hasText: 'Options' }).click();
  await site.locator('[data-option="title"]').fill('Hello World');
  await page.locator('#shared-upload').setInputFiles([png('cover.png'), mp4('demo clip.mp4')]);
  await expect(page.locator('#shared-media figure')).toHaveCount(2);

  await site.getByRole('button', { name: 'Insert demo-clip.mp4' }).click();
  const text = site.locator('textarea[data-part="0"]');
  await expect(text).toHaveValue(/^Intro\.\n\n<video controls[^>]* src="\/static\/video\/hello-world-demo-clip\.mp4"[^>]*><\/video>\n$/);
  // The insert went into the site's own text only.
  await expect(page.locator('#shared-text')).toHaveValue('Intro.');
  await expect(card(page, instance.accounts.a).locator('.preview .post')).toContainText('Intro.');

  await site.getByRole('button', { name: 'Use as cover' }).click();
  await expect(site.getByRole('button', { name: 'Cover', exact: true })).toBeDisabled();
  await expect(site.locator('[data-errors]')).toBeEmpty();
});

test('test connection shows where a sample article would go', async ({ signedIn: page, instance }) => {
  await page.goto(`${instance.url}/accounts/${instance.accounts.site}/settings`);
  await page.locator('input[name="article_path"]').fill('posts/{year}/{slug}.md');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.locator('#flash')).toHaveText('Saved');
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.locator('.result')).toContainText('Works');
  await expect(page.locator('.result .sample')).toContainText(/posts\/20\d\d\/hello-world\.md/);

  await page.locator('input[name="article_path"]').fill('posts/{category}/{slug}.md');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.locator('#settings-errors')).toContainText('{category}');
});
