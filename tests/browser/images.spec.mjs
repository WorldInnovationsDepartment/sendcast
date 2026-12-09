// Image generation: the Settings section and the composer panel (openspec change generate-images).
// `--images` gives the instance a stand-in codex that makes a 384x256 PNG and a stand-in agy that
// ends without an image; nothing installed on this machine is used.
import { test, expect } from './fixtures.mjs';

const card = (page, id) => page.locator(`.target[data-account-id="${id}"]`);

async function siteArticle(page, instance) {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.site}"]`).click();
  await page.locator('#shared-text').fill('I grew up in a workshop. Every tool had its place.');
  const site = card(page, instance.accounts.site);
  await site.locator('summary', { hasText: 'Options' }).click();
  await site.locator('[data-option="title"]').fill('Technically My Father');
  return site;
}

test.describe('with stand-in CLIs', () => {
  test.use({ instanceArgs: ['--accounts', 'a', '--site', '--images', '--image-delay', '1'] });

  test('settings: save a key and choose the default', async ({ signedIn: page, instance }) => {
    await page.goto(instance.url + '/settings#images');
    const google = page.locator('#images li[data-provider="google"]');
    await expect(google.locator('[data-badge]')).toHaveText('not set up');
    await expect(page.locator('#images li[data-provider="codex"] [data-badge]')).toHaveText('ready');
    await expect(page.locator('#images input[value="codex"]')).toBeChecked();

    await google.getByLabel('Google API key').fill('AIza-test-9c1d');
    await google.getByRole('button', { name: 'Save key' }).click();
    await expect(google.locator('[data-status]')).toHaveText('key saved, ends …9c1d');
    await expect(google.getByLabel('Google API key')).toHaveValue('');
    await expect(page.locator('body')).not.toContainText('AIza-test-9c1d');
    // A new key does not move the default.
    await expect(page.locator('#images input[value="codex"]')).toBeChecked();

    await page.locator('#images input[value="google"]').check();
    await expect(page.locator('#flash')).toContainText('Default image provider: Google');
    await page.reload();
    await expect(page.locator('#images input[value="google"]')).toBeChecked();
    await expect(page.locator('#images input[value="openai"]')).toBeDisabled();

    // A path that does not exist is refused at its field.
    const agy = page.locator('#images li[data-provider="agy"]');
    await agy.getByLabel('Path of agy').fill('/nowhere/agy');
    await agy.getByRole('button', { name: 'Save path' }).click();
    await expect(page.locator('#image-errors')).toContainText('/nowhere/agy does not exist');
  });

  test('generate a cover, keep it, try again', async ({ signedIn: page, instance }) => {
    const site = await siteArticle(page, instance);
    const open = page.getByRole('button', { name: 'Generate image' });
    await open.click();
    await expect(open).toHaveAttribute('aria-expanded', 'true');
    const prompt = page.locator('#gen-prompt');
    await expect(prompt).toBeFocused();
    await expect(prompt).toHaveValue(/Technically My Father/);
    await expect(prompt).toHaveValue(/I grew up in a workshop\./);
    await expect(page.locator('#gen-panel input[value="wide"]')).toBeChecked();
    // Two providers are ready, so there is a choice; the default comes first.
    await expect(page.locator('#gen-provider')).toHaveValue('codex');

    await prompt.fill('Flat illustration of a workbench with tools on a pegboard, teal and sand, no text');
    await page.locator('#gen-go').click();
    await expect(page.locator('#gen-progress')).toBeVisible();
    await expect(page.locator('#gen-progress')).toContainText('usually takes 1 to 2 minutes');
    await expect(page.locator('#gen-status')).toHaveText(/Generating the image with codex/);
    // Writing goes on meanwhile.
    await page.locator('#shared-text').fill('I grew up in a workshop. Every tool had its place. More.');

    const result = page.locator('.gen-result');
    await expect(result).toHaveCount(1, { timeout: 15_000 });
    await expect(result).toContainText('384 × 256 · codex');
    await expect(page.locator('#gen-status')).toHaveText('Image ready.');
    await result.getByRole('button', { name: 'Keep as cover' }).click();
    await expect(page.locator('#flash')).toHaveText('Set as the cover');
    await expect(page.locator('#shared-media figure')).toHaveCount(1);
    await expect(site.getByRole('button', { name: 'Cover', exact: true })).toBeDisabled();
    await expect(site.locator('[data-errors]')).toBeEmpty();
    await expect(result.getByRole('button', { name: 'Cover', exact: true })).toBeDisabled();

    await result.getByRole('button', { name: 'Try again' }).click();
    await expect(page.locator('.gen-result')).toHaveCount(2, { timeout: 15_000 });
    // The newer one offers to replace the cover; the kept one stays the cover.
    await expect(page.locator('.gen-result').first().getByRole('button', { name: 'Replace cover' })).toBeEnabled();
    await page.locator('.gen-result').first().getByRole('button', { name: 'Discard' }).click();
    await expect(page.locator('.gen-result')).toHaveCount(1);
  });

  test('a failed run shows why in the panel and keeps the prompt', async ({ signedIn: page, instance }) => {
    await page.goto(instance.url + '/compose');
    await page.getByRole('button', { name: 'Generate image' }).click();
    await page.locator('#gen-prompt').fill('A red guitar');
    await page.locator('#gen-provider').selectOption('agy');
    await page.locator('#gen-go').click();
    await expect(page.locator('#gen-errors')).toContainText('agy ended without making an image', { timeout: 10_000 });
    await expect(page.locator('#gen-errors')).toContainText('HTTP 500');
    await expect(page.locator('#gen-errors')).toHaveAttribute('role', 'alert');
    await expect(page.locator('#gen-prompt')).toHaveValue('A red guitar');
  });

  test('generate cover from a site target, by keyboard', async ({ signedIn: page, instance }) => {
    const site = await siteArticle(page, instance);
    await site.getByRole('button', { name: 'Generate cover' }).click();
    await expect(page.locator('#gen-panel')).toBeVisible();
    await expect(page.locator('#gen-panel input[value="wide"]')).toBeChecked();
    await expect(page.locator('#gen-prompt')).toBeFocused();
    await page.keyboard.press('ControlOrMeta+Enter');
    const keep = page.locator('.gen-result [data-keep]');
    await expect(keep).toBeFocused({ timeout: 15_000 });
    await page.keyboard.press('Enter');
    await expect(site.locator('[data-errors]')).toBeEmpty();
    await expect(site.getByRole('button', { name: 'Cover', exact: true })).toBeDisabled();
  });

  test('codex is told to use a chosen skill, and the choice is remembered', async ({ signedIn: page, instance }) => {
    await page.goto(instance.url + '/compose');
    await page.getByRole('button', { name: 'Generate image' }).click();
    await page.locator('#gen-prompt').fill('Paper planes');
    await page.locator('#gen-provider').selectOption('agy');
    await expect(page.locator('#gen-skill')).toHaveCount(0);
    await page.locator('#gen-provider').selectOption('codex');
    const skill = page.getByLabel('Codex skill');
    await expect(skill).toHaveValue('');
    await skill.selectOption('blog-covers');
    await expect(page.locator('#gen-skill-about')).toHaveText(/teal and sand/);
    await page.locator('#gen-go').click();
    await expect(page.locator('.gen-result figcaption')).toContainText('codex · $blog-covers', { timeout: 15_000 });
    await page.reload();
    await page.getByRole('button', { name: 'Generate image' }).click();
    await page.locator('#gen-provider').selectOption('codex');
    await expect(page.getByLabel('Codex skill')).toHaveValue('blog-covers');
  });
});

test.describe('a run survives a reload', () => {
  test.use({ instanceArgs: ['--accounts', 'a', '--images', '--image-delay', '4'] });

  test('reload during a run shows the same run', async ({ signedIn: page, instance }) => {
    await page.goto(instance.url + '/compose');
    await page.getByRole('button', { name: 'Generate image' }).click();
    await page.locator('#gen-prompt').fill('Paper planes over a teal sea');
    await page.locator('#gen-go').click();
    await expect(page.locator('#gen-progress')).toBeVisible();
    await page.reload();
    await expect(page.locator('#gen-panel')).toBeVisible();
    await expect(page.locator('#gen-progress')).toBeVisible();
    await expect(page.locator('.gen-result')).toHaveCount(1, { timeout: 15_000 });
    // No target takes a cover, so the image is simply added.
    await page.locator('.gen-result').getByRole('button', { name: 'Add to post' }).click();
    await expect(page.locator('#shared-media figure')).toHaveCount(1);
  });
});

test.describe('nothing set up', () => {
  test.use({ instanceArgs: ['--accounts', 'a'] });

  test('the panel links to Settings, then names the one ready provider', async ({ signedIn: page, instance, api }) => {
    await page.goto(instance.url + '/compose');
    await page.getByRole('button', { name: 'Generate image' }).click();
    await expect(page.locator('[data-gen-empty]')).toContainText('No image provider is set up yet');
    const link = page.getByRole('link', { name: 'Set up in Settings' });
    await expect(link).toHaveAttribute('href', '/settings#images');
    await expect(link).toHaveAttribute('target', '_blank');

    await api('set-image-provider', { provider: 'google', api_key: 'AIza-test-9c1d' });
    await page.reload();
    await page.getByRole('button', { name: 'Generate image' }).click();
    await expect(page.locator('#gen-provider')).toHaveCount(0);
    await expect(page.locator('[data-gen-provider="google"]')).toHaveText('With Google, which usually takes 10 to 30 seconds.');
  });
});

test.describe('phone width', () => {
  test.use({ instanceArgs: ['--accounts', 'a', '--images', '--image-delay', '1'], viewport: { width: 375, height: 800 } });

  test('the panel and its result fit the screen', async ({ signedIn: page, instance }) => {
    await page.goto(instance.url + '/compose');
    await page.getByRole('button', { name: 'Generate image' }).click();
    await page.locator('#gen-prompt').fill('Paper planes');
    await page.locator('#gen-go').click();
    await expect(page.locator('.gen-result')).toHaveCount(1, { timeout: 15_000 });
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(375);
    const box = await page.locator('.gen-result img').boundingBox();
    expect(box.x + box.width).toBeLessThanOrEqual(375);
    const shape = await page.locator('.gen-shape label').first().boundingBox();
    expect(shape.height).toBeGreaterThanOrEqual(44);
  });
});
