// redesign-web-ui: the colour schemes, the target strip, the leave and the phone day sheet.
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b,c', '--mixed', 'a,b,c'] });

const ground = (page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);

/** Mark the last visit an hour ago, so the send a minute ago is fresh on the next view. */
async function lastVisitAnHourAgo(page, instance) {
  const value = String(Math.floor(Date.now() / 1000) - 3600);
  await page.context().addCookies([{ name: 'sc_seen', value, url: instance.url }]);
}

test('the ground follows the system colour scheme', async ({ signedIn: page, instance }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto(instance.url + '/');
  expect(await ground(page)).toBe('rgb(243, 240, 232)');
  await page.emulateMedia({ colorScheme: 'dark' });
  expect(await ground(page)).toBe('rgb(20, 24, 29)');
});

test('a partly sent post shows its targets as sent, failed and empty grains in order', async ({ signedIn: page, instance, api }) => {
  const grainOf = { published: 'sent', failed: 'failed', cancelled: 'empty' };
  const { targets } = await api('get-post', { post_id: instance.mixed_post });
  expect(targets.map((t) => t.state).sort()).toEqual(['cancelled', 'failed', 'published']);
  await page.goto(instance.url + '/calendar?view=list');
  const row = page.locator(`.post-row[data-post-id="${instance.mixed_post}"]`);
  const strip = row.locator('.head .strip');
  await expect(strip).toHaveAttribute('role', 'img');
  await expect(strip).toHaveAttribute('aria-label', targets.map((t) => `${t.account_name}: ${t.state}`).join(', '));
  const grains = strip.locator('i.grain');
  expect(await grains.evaluateAll((gs) => gs.map((g) => g.dataset.state))).toEqual(targets.map((t) => grainOf[t.state]));
  // The strip's order is the row's own target order.
  expect(await row.locator('.targets [data-target]').evaluateAll((ls) => ls.map((l) => l.dataset.target))).toEqual(targets.map((t) => t.id));
  const at = (state) => strip.locator(`i.grain[data-state="${state}"]`);
  await expect(at('sent')).toHaveCSS('transform', 'matrix(1, 0, 0, 1, 10, -10)');
  await expect(at('failed')).toHaveCSS('transform', 'none');
  expect(await at('failed').evaluate((g) => getComputedStyle(g).boxShadow)).toContain('inset');
  for (const g of await grains.all()) {
    expect(await g.evaluate((e) => [e.getBoundingClientRect().width, e.getBoundingClientRect().height])).toEqual([8, 8]);
  }
});

test('with reduced motion a fresh send sits at its final place without playing', async ({ signedIn: page, instance }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await lastVisitAnHourAgo(page, instance);
  await page.goto(instance.url + '/calendar?view=list');
  const sent = page.locator(`.post-row[data-post-id="${instance.mixed_post}"] .head .grain.sent`);
  await expect(sent).toHaveClass(/fresh/);
  expect(await sent.evaluate((g) => g.getAnimations().length)).toBe(0);
  await expect(sent).toHaveCSS('transform', 'matrix(1, 0, 0, 1, 10, -10)');
});

test('without reduced motion a fresh send plays the leave once, and a reload does not', async ({ signedIn: page, instance }) => {
  await lastVisitAnHourAgo(page, instance);
  await page.goto(instance.url + '/calendar?view=list');
  const sent = page.locator(`.post-row[data-post-id="${instance.mixed_post}"] .head .grain.sent`);
  await expect(sent).toHaveClass(/fresh/);
  expect(await sent.evaluate((g) => getComputedStyle(g).animationName)).toBe('leave');
  await page.reload();
  await expect(sent).not.toHaveClass(/fresh/);
});

test('an account chip carries a grain built like the server strip', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/calendar?view=list');
  const shape = (strip) => strip.evaluate((s) => ({
    tag: s.tagName, cls: s.className,
    grains: [...s.children].map((g) => ({ tag: g.tagName, cls: g.className.replace(/ fresh$/, '').split(' ')[0], state: !!g.dataset.state })),
  }));
  const server = await shape(page.locator('.post-row .head .strip').first());

  await page.goto(instance.url + '/compose');
  const chip = page.locator('#accounts .chip').first();
  const client = await shape(chip.locator('.strip'));
  expect(client.tag).toBe(server.tag);
  expect(client.cls).toBe(server.cls);
  expect(client.grains).toEqual([server.grains[0]]);
  await expect(chip.locator('.grain')).toHaveAttribute('data-state', 'empty');
  await chip.click();
  await expect(chip.locator('.grain')).toHaveAttribute('data-state', 'queued');
});

test.describe('on a 390-pixel phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

  test('the month has no side scroll and a chosen day shows its posts with time and text', async ({ signedIn: page, instance }) => {
    await page.goto(instance.url + '/calendar');
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    const date = page.locator('.month a.date').first();
    const sheetId = (await date.getAttribute('href')).slice(1);
    const sheet = page.locator(`#${sheetId}`);
    await expect(sheet).toBeHidden();
    await date.tap();
    await expect(sheet).toBeVisible();
    await expect(sheet.locator('.when').first()).toHaveText(/^\d{2}:\d{2}$/);
    await expect(sheet.locator('.what').first()).toHaveText('Sent to three places');
    await expect(sheet.locator('.strip').first()).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });
});
