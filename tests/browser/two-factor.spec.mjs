// Two-step sign-in: set up an authenticator with the QR code's key, then sign in with a code.
import { createHmac } from 'node:crypto';
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--two-factor'] });

/** The code an authenticator app shows for a base32 key, `ahead` 30-second steps from now. */
function code(key, ahead = 0) {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let bits = '';
  for (const c of key.replace(/\s+/g, '')) bits += alphabet.indexOf(c).toString(2).padStart(5, '0');
  const secret = Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 1000 / 30) + ahead));
  const mac = createHmac('sha1', secret).update(counter).digest();
  const off = mac[19] & 0x0f;
  return String((mac.readUInt32BE(off) & 0x7fffffff) % 1000000).padStart(6, '0');
}

test('the owner sets up an authenticator, then signs in with its codes', async ({ page, instance }) => {
  await page.goto(instance.url + '/signin');
  await page.getByLabel('Password').fill(instance.password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page).toHaveURL(instance.url + '/signin/two-factor');
  await expect(page.getByRole('heading', { name: 'Set up two-step sign-in' })).toBeVisible();
  await expect(page.getByRole('img', { name: 'QR code for your authenticator app' })).toBeVisible();

  // Nothing else opens before the second step.
  await page.goto(instance.url + '/calendar');
  await expect(page).toHaveURL(instance.url + '/signin/two-factor');

  const key = await page.locator('code.key').textContent();
  await page.getByLabel('Code', { exact: true }).fill('000000');
  await page.getByRole('button', { name: 'Turn on and continue' }).click();
  await expect(page.getByRole('alert')).toHaveText('The code is not right');
  await page.getByLabel('Code', { exact: true }).fill(code(key));
  await page.getByRole('button', { name: 'Turn on and continue' }).click();
  await expect(page.getByRole('heading', { name: 'Home' })).toBeVisible();

  // The next sign-in asks for a code, without a QR code; the code just used does not count again.
  await page.getByRole('button', { name: 'Sign out' }).click();
  await page.goto(instance.url + '/signin');
  await page.getByLabel('Password').fill(instance.password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { name: 'Enter your code' })).toBeVisible();
  await expect(page.locator('figure.qr')).toHaveCount(0);
  await page.getByLabel('Code', { exact: true }).fill(code(key, 1));
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { name: 'Home' })).toBeVisible();
});
