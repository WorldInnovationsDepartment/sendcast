// add-connector-catalogue 6.3 and 6.8: options whose values come from the platform, and
// warnings that do not block, with the fake connector.
import { test, expect, localInput } from './fixtures.mjs';

const card = (page, id) => page.locator(`.target[data-account-id="${id}"]`);

test.describe('platform values', () => {
  test.use({ instanceArgs: ['--accounts', 'a'] });

  test('choose a board from the account\'s boards', async ({ signedIn: page, instance, api }) => {
    await page.goto(instance.url + '/compose');
    await page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`).click();
    await page.locator('#shared-text').fill('A recipe');
    const a = card(page, instance.accounts.a);
    await a.locator('summary', { hasText: 'Options' }).click();
    const board = a.locator('select[data-option="board"]');
    await expect(board.locator('option')).toHaveText(['—', 'Recipes', 'Travel']);
    await board.selectOption({ label: 'Travel' });
    await page.locator('#when').fill(localInput(2));
    await page.getByRole('button', { name: 'Schedule' }).click();
    await expect(page.locator('#flash')).toHaveText('Scheduled');
    const [post] = await api('list-posts', { include_unscheduled: true });
    expect(post.targets[0].options.board).toBe('b-2');
  });

  test('a warning is shown next to its target and does not block', async ({ signedIn: page, instance }) => {
    await page.goto(instance.url + '/compose');
    await page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`).click();
    await page.locator('#shared-text').fill('Read https://example.com');
    const a = card(page, instance.accounts.a);
    await expect(a.locator('[data-warnings]')).toContainText('Fake shows links as plain text');
    await expect(a).toHaveClass(/valid/);
    await page.locator('#when').fill(localInput(2));
    await page.getByRole('button', { name: 'Schedule' }).click();
    await expect(page.locator('#flash')).toHaveText('Scheduled');
  });
});

test.describe('platform values unavailable', () => {
  test.use({ instanceArgs: ['--accounts', 'a', '--boards-down'] });

  test('a typed value is accepted and the field says the list could not be loaded', async ({ signedIn: page, instance, api }) => {
    await page.goto(instance.url + '/compose');
    await page.locator(`#accounts [data-account-id="${instance.accounts.a}"]`).click();
    await page.locator('#shared-text').fill('A recipe');
    const a = card(page, instance.accounts.a);
    await a.locator('summary', { hasText: 'Options' }).click();
    await expect(a.locator('[data-choices-error="board"]')).toContainText('The list could not be loaded');
    await a.locator('input[data-option="board"]').fill('my-board');
    await expect(a.locator('[data-warnings]')).toContainText('Could not load the board values');
    await page.locator('#when').fill(localInput(2));
    await page.getByRole('button', { name: 'Schedule' }).click();
    await expect(page.locator('#flash')).toHaveText('Scheduled');
    const [post] = await api('list-posts', { include_unscheduled: true });
    expect(post.targets[0].options.board).toBe('my-board');
  });
});
