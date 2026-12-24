// Looking ahead: the first screen's "Before it goes out", and alerts on the settings screen.
import { createServer } from 'node:http';
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b'] });

const at = (minutes) => new Date(Date.now() + minutes * 60000).toISOString().replace(/\.\d+Z$/, 'Z');

test('the first screen shows what is wrong with coming posts, and an edit clears it', async ({ signedIn: page, api, instance }) => {
  await expect(page.locator('#ahead')).toHaveCount(0);
  const post = (text, minutes) => api('schedule-post', { text, accounts: [instance.accounts.a], at: at(minutes) });
  await post('Tier list of lifts', 600);
  const second = await post('Tier list of lifts', 610);
  await page.reload();
  const ahead = page.locator('#ahead');
  await expect(ahead.getByText('Fake a on Fake has posts less than 30 min apart')).toBeVisible();
  await expect(ahead.getByText('the text "Tier list of lifts" is scheduled twice')).toBeVisible();
  await expect(ahead.locator('.badge').first()).toHaveText('check');

  await api('edit-posts', { edits: [{ post_id: second.post.id, shift_minutes: 60, text: 'Another one' }] });
  await page.reload();
  await expect(page.locator('#ahead')).toHaveCount(0);
});

test('alerts: set an address, send a test, turn off', async ({ signedIn: page, instance }) => {
  const got = [];
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', (d) => { body += d; });
    req.on('end', () => { got.push(JSON.parse(body)); res.end('{}'); });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  try {
    await page.goto(instance.url + '/settings');
    await expect(page.locator('#alerts-state')).toHaveText('off');
    await page.getByLabel('Alerts address').fill('http://example.com/hook');
    await page.locator('#alerts-form').getByRole('button', { name: 'Save' }).click();
    await expect(page.locator('#flash')).toContainText('Use an https address');

    await page.getByLabel('Alerts address').fill(`http://127.0.0.1:${server.address().port}/secret-hook`);
    await page.locator('#alerts-form').getByRole('button', { name: 'Save' }).click();
    await expect(page.locator('#alerts-state')).toHaveText('on');
    await expect(page.locator('#alerts')).toContainText('127.0.0.1');
    expect(await page.content()).not.toContain('secret-hook');

    await page.getByRole('button', { name: 'Send a test' }).click();
    await expect(page.locator('#flash')).toContainText('Sent');
    expect(got.map((m) => m.title)).toEqual(['Sendcast: test']);

    await page.locator('#alerts').getByRole('button', { name: 'Turn off' }).click();
    await expect(page.locator('#alerts-state')).toHaveText('off');
  } finally {
    server.close();
  }
});
