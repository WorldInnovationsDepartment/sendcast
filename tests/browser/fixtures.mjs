import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { test as base, expect } from '@playwright/test';

const BIN = fileURLToPath(new URL('../../target/debug/examples/test_instance', import.meta.url));

/** Start a throwaway instance; resolves with what it printed (url, token, accounts, …). */
function start(args) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, args, { stdio: ['ignore', 'pipe', 'inherit'] });
    let buf = '';
    child.stdout.on('data', (d) => {
      buf += d;
      const nl = buf.indexOf('\n');
      if (nl >= 0) resolve({ child, ...JSON.parse(buf.slice(0, nl)) });
    });
    child.on('exit', (code) => reject(new Error('test instance exited with ' + code)));
  });
}

export const test = base.extend({
  instanceArgs: [[], { option: true }],
  instance: async ({ instanceArgs }, use) => {
    const inst = await start(instanceArgs);
    await use(inst);
    inst.child.kill();
  },
  /** A page signed in to the instance. */
  signedIn: async ({ page, instance }, use) => {
    await page.goto(instance.url + '/signin');
    await page.getByLabel('Password').fill(instance.password);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page).toHaveURL(instance.url + '/');
    await use(page);
  },
  /** Call an operation with the instance's API token. */
  api: async ({ instance }, use) => {
    await use(async (op, input) => {
      const r = await fetch(`${instance.url}/api/v1/${op}`, {
        method: 'POST',
        headers: { authorization: 'Bearer ' + instance.token, 'content-type': 'application/json' },
        body: JSON.stringify(input || {}),
      });
      const body = await r.json();
      if (!r.ok) throw new Error(op + ': ' + JSON.stringify(body));
      return body;
    });
  },
});

export { expect };

/** A small valid PNG (4×3), as a file for an <input type=file>. */
export function png(name = 'cover.png') {
  const b64 = 'iVBORw0KGgoAAAANSUhEUgAAAAQAAAADCAIAAAA7ljmRAAAAEklEQVR4nGP4z8DAwMDAwMAAAA4AAf8Ijj8AAAAASUVORK5CYII=';
  return { name, mimeType: 'image/png', buffer: Buffer.from(b64, 'base64') };
}

/** A local time string for a datetime-local input, `days` from now at 09:30. */
export function localInput(days) {
  const d = new Date(Date.now() + days * 86400000);
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T09:30`;
}

/** A small MP4 the server can read (1280×720, 3 s): ftyp, mdat, then moov. */
export function mp4(name = 'demo.mp4') {
  const box = (type, body) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(body.length + 8, 0);
    head.write(type, 4, 'latin1');
    return Buffer.concat([head, body]);
  };
  const ftyp = Buffer.concat([Buffer.from('isom'), Buffer.from([0, 0, 2, 0]), Buffer.from('isommp41')]);
  const mvhd = Buffer.alloc(100);
  mvhd.writeUInt32BE(1000, 12);
  mvhd.writeUInt32BE(3000, 16);
  const tkhd = Buffer.alloc(84);
  tkhd.writeUInt32BE(1280 << 16 >>> 0, 76);
  tkhd.writeUInt32BE(720 << 16 >>> 0, 80);
  const moov = box('moov', Buffer.concat([box('mvhd', mvhd), box('trak', box('tkhd', tkhd))]));
  const buffer = Buffer.concat([box('ftyp', ftyp), box('mdat', Buffer.alloc(2048)), moov]);
  return { name, mimeType: 'video/mp4', buffer };
}
