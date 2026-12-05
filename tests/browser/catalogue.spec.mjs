// add-connector-catalogue 11.2: one post from the composer to the fake connector, a credentials
// connector (Mastodon), a connector with platform values (Pinterest's boards) and a connector with
// an account choice (Facebook Page), each against its own stand-in; every platform receives its
// own content.
import { test, expect, png } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a', '--catalogue'] });

const card = (page, id) => page.locator(`.target[data-account-id="${id}"]`);

/** What a stand-in received, as its `GET /_received` lists it. */
async function received(base) {
  const r = await fetch(base + '/_received');
  return r.json();
}

test('one post reaches four platforms, each with its own content', async ({ signedIn: page, instance, api }) => {
  test.setTimeout(60_000);
  const { a: fake, mastodon, pinterest, facebook } = instance.accounts;
  await page.goto(instance.url + '/compose');
  for (const id of [fake, mastodon, pinterest, facebook]) {
    await page.locator(`#accounts [data-account-id="${id}"]`).click();
  }
  await expect(page.locator('.target')).toHaveCount(4);
  await page.locator('#shared-text').fill('Shared words for the fake platform');

  const own = async (id, text) => {
    const c = card(page, id);
    await c.getByLabel('Own text').check();
    await c.locator('textarea').fill(text);
    return c;
  };
  await own(mastodon, 'A toot for Mastodon only');
  await own(facebook, 'A Page post for Facebook only');
  const pin = await own(pinterest, 'A pin for Pinterest only');
  await pin.locator('.part input[type=file]').setInputFiles(png('pin.png'));
  await expect(pin.locator('.part figure')).toHaveCount(1);
  await pin.locator('summary', { hasText: 'Options' }).click();
  const board = pin.locator('select[data-option="board"]');
  // The list comes from the Pinterest stand-in's GET /v5/boards.
  await expect(board.locator('option')).toHaveText(['—', 'Recipes', 'Travel']);
  await board.selectOption({ label: 'Travel' });

  for (const id of [fake, mastodon, pinterest, facebook]) {
    await expect(card(page, id)).toHaveClass(/\bvalid\b/);
  }
  await page.getByRole('button', { name: 'Publish now' }).click();
  await expect(page.locator('#flash')).toHaveText('Publishing now');

  // Every target is published, with the address the platform gave.
  let post;
  await expect.poll(async () => {
    [post] = await api('list-posts', { include_unscheduled: true });
    return post.targets.map((t) => t.state);
  }, { timeout: 30_000 }).toEqual(['published', 'published', 'published', 'published']);
  const target = (id) => post.targets.find((t) => t.account_id === id);
  expect(target(fake).url).toMatch(/^https:\/\/fake\.example\/p\d+$/);
  expect(target(mastodon).url).toMatch(new RegExp(`^${instance.standins.mastodon}/@dan/11\\d+$`));
  expect(target(pinterest).url).toMatch(/^https:\/\/www\.pinterest\.com\/pin\/\d+\/$/);
  expect(target(facebook).url).toMatch(/^https:\/\/www\.facebook\.com\/page\/posts\/101_900\d+$/);

  // What each platform received: its own text, once, with its own access.
  const fakePosts = (await received(instance.standins.fake)).filter((r) => r.method === 'POST' && r.path === '/posts');
  expect(fakePosts).toHaveLength(1);
  expect(fakePosts[0].body.text).toBe('Shared words for the fake platform');
  expect(fakePosts[0].body.media).toEqual([]);
  expect(fakePosts[0].authorization).toBe('Bearer at-a');

  const statuses = (await received(instance.standins.mastodon)).filter((r) => r.method === 'POST' && r.path === '/api/v1/statuses');
  expect(statuses).toHaveLength(1);
  expect(statuses[0].body.status).toBe('A toot for Mastodon only');
  expect(statuses[0].body.media_ids).toBeUndefined();
  expect(statuses[0].authorization).toBe('Bearer masto-token');

  const pins = (await received(instance.standins.pinterest)).filter((r) => r.method === 'POST' && r.path === '/v5/pins');
  expect(pins).toHaveLength(1);
  expect(pins[0].authorization).toBe('Bearer pina-token');
  expect(pins[0].body.description).toBe('A pin for Pinterest only');
  expect(pins[0].body.board_id).toBe('1002');
  expect(pins[0].body.media_source).toEqual({
    source_type: 'image_base64',
    content_type: 'image/png',
    data: png().buffer.toString('base64'),
  });

  const fb = await received(instance.standins.facebook);
  const feed = fb.filter((r) => r.method === 'POST' && r.path === '/v27.0/101/feed');
  expect(feed).toHaveLength(1);
  expect(feed[0].authorization).toBe('Bearer PAGE-TOKEN-101');
  expect(feed[0].body.message).toBe('A Page post for Facebook only');
  expect(feed[0].body.attached_media).toBeUndefined();
  expect(fb.filter((r) => r.path.endsWith('/photos'))).toHaveLength(0);
});
