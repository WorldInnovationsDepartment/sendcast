// 9.7: the composer on a 390-pixel-wide screen.
import { test, expect, png, localInput } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b', '--group', 'Music=a,b'], viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

const noSideScroll = (page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

test('write, add media and schedule without horizontal scrolling', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  expect(await noSideScroll(page)).toBe(true);
  await page.locator('#groups .chip', { hasText: 'Music' }).tap();
  await page.locator('#shared-text').fill('Written on a phone, with a long word: Donaudampfschifffahrtsgesellschaftskapitän');
  await page.locator('#shared-upload').setInputFiles(png('a-rather-long-file-name-from-the-phone-camera-roll.png'));
  await expect(page.locator('#shared-media figure')).toHaveCount(1);
  const b = page.locator(`.target[data-account-id="${instance.accounts.b}"]`);
  await b.getByLabel('Own text').check();
  await b.locator('textarea').fill('Own words for b');
  await b.locator('summary', { hasText: 'Options' }).tap();
  expect(await noSideScroll(page)).toBe(true);
  await page.locator('#when').fill(localInput(2));
  await page.getByRole('button', { name: 'Schedule' }).tap();
  await expect(page.locator('#flash')).toHaveText('Scheduled');
  expect(await noSideScroll(page)).toBe(true);
  const [post] = await api('list-posts', {});
  expect(post.targets).toHaveLength(2);

  for (const path of ['/', '/calendar', '/calendar?view=list', '/accounts', '/groups', '/settings']) {
    await page.goto(instance.url + path);
    expect(await noSideScroll(page), path).toBe(true);
  }
});
