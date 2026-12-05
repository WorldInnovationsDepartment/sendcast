// Browser tests of the web screens. Each test starts its own throwaway instance
// (examples/test_instance.rs) with the fake connector and a local stand-in platform.
import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: '.',
  testMatch: '*.spec.mjs',
  globalSetup: './build.mjs',
  timeout: 30_000,
  fullyParallel: true,
  reporter: [['list']],
  use: { browserName: 'chromium', headless: true, viewport: { width: 1200, height: 900 } },
});
