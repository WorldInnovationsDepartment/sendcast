// add-keyboard-shortcuts: commands, keys, the ? sheet, the ⌘K palette and key hints.
import { test, expect, localInput } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b', '--failed', 'a'] });

async function schedule(api, account, text, daysAhead) {
  const at = new Date(Date.now() + daysAhead * 86400000).toISOString().replace(/\.\d+Z$/, '+00:00');
  return (await api('schedule-post', { text, accounts: [account], at })).post;
}

test('g then c opens the calendar, and g alone shows the hint', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/');
  await page.keyboard.press('g');
  const hint = page.locator('.seq-hint');
  await expect(hint).toBeVisible();
  await expect(hint).toContainText('calendar');
  await expect(hint).toBeHidden({ timeout: 2000 });
  await page.keyboard.press('g');
  await page.keyboard.press('c');
  await expect(page).toHaveURL(instance.url + '/calendar');
  await page.keyboard.press('g');
  await page.keyboard.press('s');
  await expect(page).toHaveURL(instance.url + '/settings');
});

test('c opens a new post with the text field focused; typing c there changes nothing', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/calendar');
  await page.keyboard.press('c');
  await expect(page).toHaveURL(instance.url + '/compose');
  await expect(page.locator('#shared-text')).toBeFocused();
  await page.keyboard.type('cool gig');
  await expect(page.locator('#shared-text')).toHaveValue('cool gig');
  await expect(page).toHaveURL(instance.url + '/compose');
  // Esc leaves the field, then keys work again.
  await page.keyboard.press('Escape');
  await page.keyboard.press('g');
  await page.keyboard.press('h');
  await expect(page).toHaveURL(instance.url + '/');
});

test('? opens the sheet, on any layout', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/');
  await page.keyboard.press('Shift+Slash');
  const sheet = page.getByRole('dialog', { name: 'Keyboard shortcuts' });
  await expect(sheet).toBeVisible();
  await expect(sheet.locator('dl > div', { hasText: 'New post' }).locator('kbd')).toHaveText('C');
  await expect(sheet).toContainText('Go to calendar');
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();
  // A layout where ? is not Shift+/ still sends the ? character.
  await page.keyboard.press('?');
  await expect(sheet).toBeVisible();
  await sheet.getByRole('button', { name: 'Close' }).click();
  await expect(sheet).toBeHidden();
});

test('the palette runs a command by name and says when nothing matches', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/');
  await page.keyboard.press('ControlOrMeta+k');
  const input = page.getByRole('combobox', { name: 'Command' });
  await expect(input).toBeFocused();
  await expect(input).toHaveAttribute('placeholder', 'Type a command…');
  await input.fill('zzz');
  await expect(page.getByText('No command matches.')).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(instance.url + '/');
  await input.fill('cal');
  await expect(page.getByRole('listbox', { name: 'Commands' }).getByRole('option').first()).toContainText('Go to calendar');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(instance.url + '/calendar');
});

test('hovering a nav link shows its keys', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/');
  await page.locator('header nav').getByRole('link', { name: 'calendar' }).hover();
  const tip = page.getByRole('tooltip');
  await expect(tip).toBeVisible();
  await expect(tip).toContainText('Go to calendar');
  await expect(tip.locator('kbd')).toHaveText(['G', 'C']);
  await page.mouse.move(600, 600);
  await expect(tip).toBeHidden();
});

test('mod+Enter schedules and mod+S saves a draft from the text field', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.b}"]`).click();
  await page.locator('#shared-text').fill('Saved with keys');
  await page.locator('#shared-text').focus();
  await page.keyboard.press('ControlOrMeta+s');
  await expect(page.locator('#flash')).toHaveText('Draft saved');
  let posts = await api('list-posts', { include_unscheduled: true });
  expect(posts.filter((p) => p.text === 'Saved with keys')).toHaveLength(1);

  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.b}"]`).click();
  await page.locator('#shared-text').fill('Scheduled with keys');
  await page.locator('#when').fill(localInput(2));
  await page.locator('#shared-text').focus();
  await page.keyboard.press('ControlOrMeta+Enter');
  await expect(page.locator('#flash')).toHaveText('Scheduled');
  posts = await api('list-posts', { include_unscheduled: true });
  const p = posts.find((x) => x.text === 'Scheduled with keys');
  expect(p.targets[0].state).toBe('scheduled');
});

test('publish now from the palette asks first', async ({ signedIn: page, instance, api }) => {
  await page.goto(instance.url + '/compose');
  await page.locator(`#accounts [data-account-id="${instance.accounts.b}"]`).click();
  await page.locator('#shared-text').fill('Out right now');
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('combobox', { name: 'Command' }).fill('publish');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('alert')).toContainText('Publish to 1 account now?');
  expect((await api('list-posts', { include_unscheduled: true })).some((p) => p.text === 'Out right now')).toBe(false);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('listbox', { name: 'Commands' }).getByRole('option').first()).toContainText('Publish now');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Enter');
  await expect(page.locator('#flash')).toHaveText('Publishing now');
});

test('j j Enter opens the second row; r retries a failed one', async ({ signedIn: page, instance, api }) => {
  const post = await schedule(api, instance.accounts.b, 'Gig on Friday', 2);
  await page.goto(instance.url + '/');
  await page.keyboard.press('j');
  await expect(page.locator('#attention li').first()).toHaveClass(/at-cursor/);
  await page.keyboard.press('j');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(instance.url + '/compose/' + post.id);

  await page.goto(instance.url + '/');
  await page.keyboard.press('j');
  await page.keyboard.press('r');
  await expect(page.locator('#flash')).toHaveText('Retrying');
  await expect.poll(async () => (await api('get-post', { post_id: instance.failed_post })).targets[0].state).not.toBe('failed');
});

test('calendar keys move by month, keep the filter and switch views', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/calendar?account=' + instance.accounts.a);
  const label = await page.locator('.month-nav h2').textContent();
  await page.keyboard.press('ArrowRight');
  await expect(page).toHaveURL(new RegExp('view=month&month=\\d{4}-\\d{2}&account=' + instance.accounts.a));
  await expect(page.locator('.month-nav h2')).not.toHaveText(label);
  await page.keyboard.press('t');
  await expect(page.locator('.month-nav h2')).toHaveText(label);
  await page.keyboard.press('2');
  await expect(page).toHaveURL(/view=list/);
  await expect(page).toHaveURL(new RegExp('account=' + instance.accounts.a));
  await page.keyboard.press('1');
  await expect(page).toHaveURL(/view=month/);
});
