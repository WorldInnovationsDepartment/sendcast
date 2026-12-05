import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

// Build the test instance once before the tests.
export default function () {
  const root = fileURLToPath(new URL('../..', import.meta.url));
  execFileSync('cargo', ['build', '--quiet', '--example', 'test_instance'], { cwd: root, stdio: 'inherit' });
}
