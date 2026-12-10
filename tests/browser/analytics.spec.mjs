// Post analytics (tasks 9.1–9.3 and 5.3): the Performance page, one post's page, and the
// analytics controls on an account's settings page.
import { fileURLToPath } from 'node:url';
import { test, expect } from './fixtures.mjs';

test.use({ instanceArgs: ['--accounts', 'a,b,c', '--group', 'Music=b', '--analytics', '--x', '--linkedin'] });

const FIXTURE = fileURLToPath(new URL('../fixtures/linkedin-export.xlsx', import.meta.url));
const rows = (page) => page.locator('#post-numbers tbody tr');

test('the Performance page filters by group and sorts by views', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/');
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'performance' }).click();
  await expect(page).toHaveURL(instance.url + '/performance');
  await expect(page.getByRole('heading', { name: 'Performance', level: 1 })).toBeVisible();
  // The last 30 days, newest first: the 120-day-old post is outside the period.
  await expect(rows(page)).toHaveCount(4);
  await expect(rows(page).first()).toContainText('Launch day: Sendcast is out');
  await expect(rows(page).first().locator('.tag', { hasText: 'Sendcast' })).toBeVisible();
  await expect(page.locator('#post-numbers')).not.toContainText('A post from last season');
  // Reach is not given by this platform: a dash, not 0.
  await expect(rows(page).first().locator('td').nth(3)).toHaveText('—');

  await page.getByLabel('Sort by').selectOption('views');
  await page.getByRole('button', { name: 'Show' }).click();
  await expect(rows(page).locator('.views')).toHaveText(['2,600', '1,400', '310', '75']);

  await page.getByLabel('Group').selectOption('Music');
  await page.getByRole('button', { name: 'Show' }).click();
  await expect(page).toHaveURL(/group=Music/);
  await expect(rows(page)).toHaveCount(2);
  await expect(rows(page).first()).toContainText('Studio tour video');
  await expect(page.locator('#account-totals tbody tr')).toHaveCount(1);
  await expect(page.locator('#account-totals')).toContainText('Fake b');

  await page.getByLabel('Period').selectOption('365');
  await page.getByLabel('Group').selectOption('');
  await page.getByRole('button', { name: 'Show' }).click();
  await expect(rows(page).first()).toContainText('A post from last season');
});

test('a post page shows its snapshots, a line of views and its links', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/performance');
  await page.getByRole('link', { name: 'Launch day: Sendcast is out' }).click();
  await expect(page).toHaveURL(`${instance.url}/performance/${instance.analytics_post}`);
  await expect(page.locator('#snapshots tbody tr')).toHaveCount(3);
  await expect(page.locator('#snapshots tbody tr').first()).toContainText('collected');
  await expect(page.locator('#snapshots tbody tr').last()).toContainText('1,400');
  const chart = page.getByRole('img', { name: /Views over time: 120 on .*, 1,400 on / });
  await expect(chart).toBeVisible();
  await expect(chart.locator('circle')).toHaveCount(3);
  await expect(page.getByRole('link', { name: 'Open on the platform' })).toHaveAttribute('href', 'https://fake.example/p/fx-launch');
  await page.getByRole('link', { name: 'Sendcast post' }).click();
  await expect(page).toHaveURL(/\/compose\/post_/);
});

test('X shows the monthly estimate before analytics are turned on', async ({ signedIn: page, instance, api }) => {
  await page.goto(`${instance.url}/accounts/${instance.accounts.x}/settings`);
  const section = page.locator('#analytics');
  await expect(section).toContainText('Automatic (paid reads)');
  const enabled = page.getByLabel('Collect analytics for this account');
  await expect(enabled).not.toBeChecked();
  await expect(page.locator('#analytics-cost')).toContainText('About $1.35 a month');
  await expect(page.locator('#analytics-cost')).toContainText("X's published rate on 2026-12-10");
  await expect(page.getByRole('button', { name: 'Collect now' })).toHaveCount(0);
  await enabled.check();
  await expect(page.locator('#flash')).toHaveText('Analytics on');
  await expect(page.getByLabel('Collect analytics for this account')).toBeChecked();
  const status = await api('analytics-accounts', { account: instance.accounts.x });
  expect(status[0].status.enabled).toBe(true);
});

test('collect now on a fake account, refused again within 15 minutes', async ({ signedIn: page, instance }) => {
  await page.goto(`${instance.url}/accounts/${instance.accounts.c}/settings`);
  await expect(page.getByLabel('Collect analytics for this account')).toBeChecked();
  // The scheduler may have collected the new account already; either way a second press within
  // 15 minutes is refused with the time the next one is allowed.
  await page.getByRole('button', { name: 'Collect now' }).click();
  await expect(page.locator('#analytics-result, #analytics-errors li').filter({ hasText: /Collected:|next collection is allowed at/ })).toHaveCount(1);
  await page.getByRole('button', { name: 'Collect now' }).click();
  await expect(page.locator('#analytics-errors')).toContainText('next collection is allowed at');
  await page.reload();
  await expect(page.locator('#analytics')).toContainText('Last collected');
});

test('a LinkedIn export is imported, and a second import changes nothing', async ({ signedIn: page, instance, api }) => {
  await page.goto(`${instance.url}/accounts/${instance.accounts.linkedin}/settings`);
  const section = page.locator('#analytics');
  await expect(section).toContainText('Import (creator analytics export)');
  await expect(page.getByLabel('Collect analytics for this account')).toHaveCount(0);
  await page.getByLabel('Export file').setInputFiles(FIXTURE);
  await page.getByRole('button', { name: 'Import' }).click();
  await expect(page.locator('#analytics-result')).toContainText('linkedin-export.xlsx: 0 matched to Sendcast posts, 5 added, 0 updated, 1 skipped, 14 days.');
  await page.reload();
  await expect(page.locator('#last-import')).toContainText('Last import: linkedin-export.xlsx');
  await page.getByLabel('Export file').setInputFiles(FIXTURE);
  await page.getByRole('button', { name: 'Import' }).click();
  await expect(page.locator('#analytics-result')).toContainText('was already imported');
  // The fixture's posts are from January 2027.
  const posts = await api('analytics-posts', { account: instance.accounts.linkedin, from: '2026-01-01', to: '2027-12-31' });
  expect(posts.length).toBe(5);
  expect(posts.every((p) => p.latest_at)).toBe(true);
});

test('every account with analytics has Settings, and a browser login can be renewed without disconnecting', async ({ signedIn: page, instance }) => {
  await page.goto(instance.url + '/accounts');
  const li = page.locator(`li[data-account="${instance.accounts.linkedin}"]`);
  await expect(li.getByRole('link', { name: 'Settings' })).toBeVisible();
  await expect(li.getByRole('link', { name: 'Reconnect' })).toBeVisible();
  await li.getByRole('link', { name: 'Reconnect' }).click();
  await expect(page).toHaveURL(`${instance.url}/accounts/connect/linkedin?account=${instance.accounts.linkedin}`);
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Reconnect Danylo on LinkedIn');
  await expect(page.locator('#reconnecting')).toContainText('Nothing is disconnected');
  await expect(page.locator('#reconnecting')).toContainText('keeps its scheduled posts, groups, settings and analytics');
});

test('an imported post is listed by a short title, not its whole address', async ({ signedIn: page, instance, api }) => {
  await page.goto(`${instance.url}/accounts/${instance.accounts.linkedin}/settings`);
  await page.getByLabel('Export file').setInputFiles(FIXTURE);
  await page.getByRole('button', { name: 'Import' }).click();
  await expect(page.locator('#analytics-result')).toContainText('5 added');
  const posts = await api('analytics-posts', { account: instance.accounts.linkedin, from: '2026-01-01', to: '2027-12-31' });
  expect(posts.length).toBe(5);
  for (const p of posts) {
    await page.goto(`${instance.url}/performance/${p.id}`);
    const title = await page.getByRole('heading', { level: 1 }).textContent();
    expect(title).not.toContain('https://');
    expect(title.length).toBeLessThan(90);
  }
});
