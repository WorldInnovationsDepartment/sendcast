// 9.1: page shell, sign-in, the first screen with what needs attention; no outside requests.
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b', '--failed', 'a', '--reconnect', 'b'] });

test('every screen loads and works with all other network access blocked', async ({ page, instance }) => {
  const origin = new URL(instance.url).origin;
  const outside = [];
  await page.context().route('**/*', (route) => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    outside.push(route.request().url());
    return route.abort();
  });
  const failures = [];
  page.on('requestfailed', (r) => failures.push(r.url()));
  page.on('pageerror', (e) => failures.push('script error: ' + e.message));

  await page.goto(instance.url + '/signin');
  await page.getByLabel('Password').fill(instance.password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { name: 'Home' })).toBeVisible();

  for (const path of ['/', '/compose', '/calendar', '/calendar?view=list', '/accounts', '/accounts/connect/fake', '/groups', '/settings']) {
    await page.goto(instance.url + path);
    await expect(page.locator('main h1')).toBeVisible();
    // The stylesheet applied: the page background comes from app.css.
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe('rgb(243, 240, 232)');
  }
  // The composer's script ran: account chips are built from the boot data.
  await page.goto(instance.url + '/compose');
  await expect(page.locator('#accounts .chip')).toHaveCount(2);
  expect(outside).toEqual([]);
  expect(failures).toEqual([]);
});

test('the first screen lists failed targets and accounts to reconnect', async ({ signedIn: page, instance }) => {
  const attention = page.locator('#attention');
  const failed = attention.locator('[data-target]');
  await expect(failed).toHaveCount(1);
  await expect(failed).toContainText('Fake a');
  await expect(failed.locator('.reason')).toHaveText('Fake refused the post: the text is not allowed');
  await expect(failed.getByRole('button', { name: 'Retry' })).toBeVisible();

  const reconnect = attention.locator(`[data-account="${instance.accounts.b}"]`);
  await expect(reconnect).toContainText('reconnect required');
  await expect(reconnect.getByRole('link', { name: 'Reconnect' })).toHaveAttribute('href', '/accounts/connect/fake');
});

test('retry from the first screen schedules the target again', async ({ signedIn: page, api, instance }) => {
  await page.locator('#attention [data-target]').getByRole('button', { name: 'Retry' }).click();
  await expect(page.locator('#flash')).toHaveText('Retrying');
  await expect.poll(async () => (await api('get-post', { post_id: instance.failed_post })).targets[0].state).not.toBe('failed');
});

test('dismiss takes a target off the first screen and keeps its state', async ({ signedIn: page, api, instance }) => {
  const failed = page.locator('#attention [data-target]');
  await expect(failed).toHaveCount(1);
  await failed.getByRole('button', { name: 'Dismiss' }).click();
  await expect(page.locator('#flash')).toHaveText('Dismissed');
  await expect(failed).toHaveCount(0);
  await page.reload();
  await expect(page.locator('#attention [data-target]')).toHaveCount(0);
  expect((await api('get-post', { post_id: instance.failed_post })).targets[0].state).toBe('failed');
  expect((await api('list-attention', {})).targets).toEqual([]);
});

test('sign out ends the session', async ({ signedIn: page, instance }) => {
  await page.getByRole('button', { name: 'Sign out' }).click();
  await expect(page).toHaveURL(instance.url + '/signin');
  await page.goto(instance.url + '/calendar');
  await expect(page).toHaveURL(instance.url + '/signin');
  // Signed out, the root is the public front page, with the way back in and the legal links.
  await page.goto(instance.url + '/');
  await expect(page).toHaveURL(instance.url + '/');
  await expect(page.getByRole('heading', { name: 'Write once, post everywhere' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Sign out' })).toHaveCount(0);
  await expect(page.locator('main').getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/signin');
  await expect(page.locator('footer').getByRole('link', { name: 'privacy policy' })).toHaveAttribute('href', '/privacy');
});

test('the settings screen turns the MCP server off and on', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/settings');
  const state = page.locator('#mcp-state');
  await expect(state).toHaveText('on');
  await expect(page.locator('#mcp-stdio')).toContainText('"args": ["mcp"]');
  await expect(page.locator('#mcp-url')).toHaveText(instance.url + '/mcp');
  await page.getByRole('button', { name: 'Turn off' }).click();
  await expect(state).toHaveText('off');
  const r = await page.request.post(instance.url + '/mcp', {
    headers: { authorization: 'Bearer ' + instance.token },
    data: { jsonrpc: '2.0', id: 1, method: 'ping' },
  });
  expect(r.status()).toBe(409);
  await page.getByRole('button', { name: 'Turn on' }).click();
  await expect(state).toHaveText('on');
});
