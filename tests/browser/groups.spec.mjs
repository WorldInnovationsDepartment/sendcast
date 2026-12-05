// 9.3: groups screen, and the add-account-to-group scenario.
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b'] });

test('add an account to a group, and the composer selects it with the group', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/groups');
  await page.getByPlaceholder('New group, for example Music').fill('Music');
  await page.getByRole('button', { name: 'Create' }).click();
  const group = page.locator('.group').filter({ has: page.locator('input.group-name[value="Music"]') });
  await expect(group).toBeVisible();

  await group.getByLabel('Fake a (fake)').check();
  await expect(page.locator('#flash')).toHaveText('Added');
  await page.reload();
  await expect(group.getByLabel('Fake a (fake)')).toBeChecked();
  await expect(group.getByLabel('Fake b (fake)')).not.toBeChecked();

  await page.goto(instance.url + '/compose');
  await page.locator('#groups .chip', { hasText: 'Music' }).click();
  await expect(page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`)).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator(`#accounts [data-account-id="${instance.accounts.b}"]`)).toHaveAttribute('aria-pressed', 'false');
});

test('rename and delete a group', async ({ signedIn: page, instance, api }) => {
  await api('create-group', { name: 'Work' });
  await page.goto(instance.url + '/groups');
  const group = page.locator('.group');
  await group.locator('.group-name').fill('Jobs');
  await group.getByRole('button', { name: 'Rename' }).click();
  await expect(page.locator('#flash')).toHaveText('Renamed');
  expect((await api('list-groups', {})).map((g) => g.name)).toEqual(['Jobs']);
  page.once('dialog', (d) => d.accept());
  await group.getByRole('button', { name: 'Delete' }).click();
  await expect(page.locator('.group')).toHaveCount(0);
  expect(await api('list-groups', {})).toEqual([]);
});
