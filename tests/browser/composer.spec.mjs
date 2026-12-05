// 9.4 and 9.5: the composer.
import { test, expect, png, localInput } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b,c', '--group', 'Music=a,b'] });

const card = (page, id) => page.locator(`.target[data-account-id="${id}"]`);

test('schedule to a group', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await expect(page.locator('#tz')).toHaveText('Europe/Kyiv');
  await page.locator('#groups .chip', { hasText: 'Music' }).click();
  await page.locator('#shared-text').fill('New single out Friday');
  await page.locator('#shared-upload').setInputFiles(png());
  await expect(page.locator('#shared-media figure')).toHaveCount(1);
  await page.locator('#shared-media input[placeholder="Alt text"]').fill('A red guitar');
  await page.locator('#when').fill(localInput(3));
  await page.getByRole('button', { name: 'Schedule' }).click();
  await expect(page.locator('#flash')).toHaveText('Scheduled');

  const posts = await api('list-posts', { include_unscheduled: true });
  expect(posts).toHaveLength(1);
  const post = posts[0];
  expect(post.text).toBe('New single out Friday');
  expect(post.media[0].alt).toBe('A red guitar');
  expect(post.targets.map((t) => t.account_id).sort()).toEqual([instance.accounts.a, instance.accounts.b].sort());
  expect(post.targets.every((t) => t.state === 'scheduled')).toBe(true);
  // 09:30 in Kyiv, whatever the browser's own zone.
  expect(post.scheduled_at).toMatch(/T0[67]:30:00Z$/);
});

test('save a draft without a time and reopen it from the calendar', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.c}"]`).click();
  await page.locator('#shared-text').fill('An idea for later');
  await page.getByRole('button', { name: 'Save draft' }).click();
  await expect(page.locator('#flash')).toHaveText('Draft saved');
  const [post] = await api('list-posts', { include_unscheduled: true });
  expect(post.targets[0].state).toBe('draft');
  expect(post.scheduled_at).toBeUndefined();

  await page.goto(instance.url + '/calendar');
  await page.locator('#drafts').getByRole('link', { name: 'An idea for later' }).click();
  await expect(page).toHaveURL(instance.url + '/compose/' + post.id);
  await expect(page.locator('#compose-title')).toHaveText('Edit post');
  await expect(page.locator('#shared-text')).toHaveValue('An idea for later');
  await expect(page.locator(`#accounts [data-account-id="${instance.accounts.c}"]`)).toHaveAttribute('aria-pressed', 'true');
});

test('different text for one target leaves the shared text and the others unchanged', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator('#groups .chip', { hasText: 'Music' }).click();
  await page.locator('#shared-text').fill('Shared words');
  const b = card(page, instance.accounts.b);
  await b.getByLabel('Own text').check();
  await b.locator('textarea').fill('Only for b');
  await expect(page.locator('#shared-text')).toHaveValue('Shared words');
  await expect(card(page, instance.accounts.a).locator('.preview .post')).toHaveText('Shared words');
  await expect(b.locator('.preview .post')).toHaveText('Only for b');

  await page.locator('#when').fill(localInput(2));
  await page.getByRole('button', { name: 'Schedule' }).click();
  await expect(page.locator('#flash')).toHaveText('Scheduled');
  const [post] = await api('list-posts', {});
  const tb = post.targets.find((t) => t.account_id === instance.accounts.b);
  const ta = post.targets.find((t) => t.account_id === instance.accounts.a);
  expect(tb.parts[0].text).toBe('Only for b');
  expect(ta.parts).toBeUndefined();
});

test('back to shared asks first and then shows the shared text', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`).click();
  await page.locator('#shared-text').fill('Shared');
  const a = card(page, instance.accounts.a);
  await a.getByLabel('Own text').check();
  await a.locator('textarea').fill('Own words');

  page.once('dialog', (d) => d.dismiss());
  await a.getByLabel('Own text').click();
  await expect(a.getByLabel('Own text')).toBeChecked();
  await expect(a.locator('textarea')).toHaveValue('Own words');

  page.once('dialog', (d) => { expect(d.message()).toContain('Drop the own text'); d.accept(); });
  await a.getByLabel('Own text').uncheck();
  await expect(a.locator('textarea')).toHaveCount(0);
  await expect(a.locator('.preview .post')).toHaveText('Shared');
});

test('connector option fields appear for the target', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`).click();
  const a = card(page, instance.accounts.a);
  await a.locator('summary', { hasText: 'Options' }).click();
  const field = a.locator('select[data-option="visibility"]');
  await expect(field.locator('option')).toHaveText(['—', 'public', 'private']);
  await field.selectOption('private');
  await page.locator('#shared-text').fill('Quiet post');
  await page.getByRole('button', { name: 'Save draft' }).click();
  await expect(page.locator('#flash')).toHaveText('Draft saved');
  const [post] = await api('list-posts', { include_unscheduled: true });
  expect(post.targets[0].options).toEqual({ visibility: 'private' });
});

test('a thread: each part has its own box, counter and media, and the preview shows them in order', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`).click();
  const a = card(page, instance.accounts.a);
  await a.getByLabel('Own text').check();
  await a.locator('textarea').first().fill('One');
  await a.getByRole('button', { name: 'Add thread part' }).click();
  await a.getByRole('button', { name: 'Add thread part' }).click();
  await expect(a.locator('textarea')).toHaveCount(3);
  await expect(a.getByRole('button', { name: 'Add thread part' })).toHaveCount(0); // the fake allows 3 parts
  await a.locator('textarea').nth(1).fill('Two');
  await a.locator('textarea').nth(2).fill('Three');
  await a.locator('.part').nth(1).locator('input[type=file]').setInputFiles(png('two.png'));
  await expect(a.locator('.part').nth(1).locator('figure')).toHaveCount(1);
  await expect(a.locator('[data-counter]')).toHaveText(['3 / 200', '3 / 200', '5 / 200']);
  await expect(a.locator('.preview .post')).toHaveText(['One', /^Two\s*1 attached$/, 'Three']);
});

test('over the limit: that target shows its counter and error within a second, the others stay valid', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/compose');
  await page.locator('#groups .chip', { hasText: 'Music' }).click();
  await page.locator('#shared-text').fill('Short');
  const a = card(page, instance.accounts.a);
  const b = card(page, instance.accounts.b);
  await expect(a).toHaveClass(/valid/);
  await b.getByLabel('Own text').check();
  const started = Date.now();
  await b.locator('textarea').fill('x'.repeat(205));
  await expect(b.locator('[data-counter]')).toHaveText('205 / 200', { timeout: 1000 });
  await expect(b.locator('[data-counter]')).toHaveClass(/over/);
  await expect(b.locator('.errors [data-code="text_too_long"]')).toBeVisible({ timeout: 1000 });
  expect(Date.now() - started).toBeLessThan(1500);
  await expect(b).toHaveClass(/invalid/);
  await expect(a).toHaveClass(/\bvalid\b/);
  await expect(a.locator('.errors li')).toHaveCount(0);
});

test('schedule with an error: nothing is scheduled and the error is next to its target', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator('#groups .chip', { hasText: 'Music' }).click();
  await page.locator('#shared-text').fill('x'.repeat(201));
  await page.locator('#when').fill(localInput(1));
  await page.getByRole('button', { name: 'Schedule' }).click();
  await expect(page.locator('#flash')).toContainText('Not saved');
  for (const id of [instance.accounts.a, instance.accounts.b]) {
    await expect(card(page, id).locator('.errors [data-code="text_too_long"]')).toBeVisible();
  }
  expect(await api('list-posts', { include_unscheduled: true })).toEqual([]);
});
