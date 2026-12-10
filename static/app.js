// Sendcast's shared page script. Every action calls an operation through /api/v1, the same
// operations the CLI and agents use.
'use strict';

async function api(op, input) {
  const r = await fetch('/api/v1/' + op, {
    method: 'POST',
    credentials: 'same-origin',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(input || {}),
  });
  const body = await r.json().catch(() => ({ errors: [{ code: 'bad_answer', message: 'The instance sent an unreadable answer' }] }));
  if (!r.ok) throw body;
  return body;
}

// Upload one file with progress; resolves with the stored media record.
function upload(file, onProgress, alt) {
  return new Promise((resolve, reject) => {
    const x = new XMLHttpRequest();
    let url = '/api/v1/media/upload?name=' + encodeURIComponent(file.name);
    if (alt) url += '&alt=' + encodeURIComponent(alt);
    x.open('POST', url);
    x.upload.onprogress = (e) => { if (e.lengthComputable && onProgress) onProgress(e.loaded / e.total); };
    x.onload = () => {
      let body = {};
      try { body = JSON.parse(x.responseText); } catch (_) { /* keep empty */ }
      if (x.status === 200) resolve(body); else reject(body);
    };
    x.onerror = () => reject({ errors: [{ code: 'network', message: 'The upload was interrupted' }] });
    x.send(file);
  });
}

function el(tag, attrs, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k === 'class') e.className = v;
    else if (k === 'text') e.textContent = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children.flat()) if (c !== null && c !== undefined && c !== false) e.append(c.nodeType ? c : String(c));
  return e;
}

function problems(err) {
  if (err && Array.isArray(err.errors)) return err.errors;
  return [{ code: 'error', message: String(err && err.message || err) }];
}

function showErrors(target, err) {
  const box = typeof target === 'string' ? document.getElementById(target) : target;
  if (!box) return;
  box.replaceChildren();
  const list = problems(err);
  if (!list.length) return;
  box.append(el('ul', {}, list.map((p) => el('li', { 'data-code': p.code },
    p.message, p.hint ? el('span', { class: 'hint' }, ' — ' + p.hint) : null))));
}

function flash(text, bad) {
  const f = document.getElementById('flash');
  if (!f) return;
  f.textContent = text;
  f.className = bad ? 'flash bad' : 'flash';
  f.hidden = false;
  clearTimeout(flash.t);
  flash.t = setTimeout(() => { f.hidden = true; }, 6000);
}

// A target strip, the same markup as templates/strip.html: one grain per target, each
// `{ state: 'queued' | 'sent' | 'failed' | 'empty', fresh }`. Without a label it is decoration.
function strip(grains, label) {
  return el('span', { class: 'strip', role: label ? 'img' : null, 'aria-label': label || null, 'aria-hidden': label ? null : 'true' },
    grains.map((g) => el('i', { class: 'grain ' + g.state + (g.fresh ? ' fresh' : ''), 'data-state': g.state })));
}

window.sendcast = { api, upload, el, showErrors, flash, problems, strip };

function formData(form) {
  const out = {};
  for (const [k, v] of new FormData(form).entries()) out[k] = v;
  // A checkbox is a yes/no setting: send it as a boolean, unchecked included.
  form.querySelectorAll('input[type=checkbox][name]').forEach((c) => { out[c.name] = c.checked; });
  return out;
}

document.addEventListener('click', async (e) => {
  const b = e.target.closest('button[data-op]');
  if (!b) return;
  e.preventDefault();
  const op = b.dataset.op;
  b.disabled = true;
  try {
    if (op === 'retry-target') {
      await api('retry-target', { target_id: b.dataset.targetId });
      flash('Retrying');
      setTimeout(() => location.reload(), 600);
    } else if (op === 'check-account') {
      const r = await api('check-account', { account_id: b.dataset.accountId });
      const out = (b.closest('li') || b.closest('section') || document).querySelector('.result');
      if (out) {
        out.replaceChildren(r.works ? 'Works' : 'Problem: ' + r.problem);
        if (r.sample && r.sample.length) out.append(el('ul', { class: 'sample' }, r.sample.map((line) => el('li', {}, line))));
      }
      flash(r.works ? 'The account works' : 'The account has a problem: ' + r.problem, !r.works);
    } else if (op === 'disconnect-account') {
      const id = b.dataset.accountId;
      try {
        await api('disconnect-account', { account_id: id });
      } catch (err) {
        const p = problems(err)[0];
        if (p.code !== 'confirm_disconnect') throw err;
        const n = Number((p.hint.match(/confirm = (\d+)/) || [])[1] || 0);
        if (!confirm(p.message + '. Disconnect?')) return;
        await api('disconnect-account', { account_id: id, confirm: n });
      }
      location.reload();
    }
  } catch (err) {
    flash(problems(err).map((p) => p.message + (p.hint ? ' ' + p.hint : '')).join(' '), true);
  } finally {
    b.disabled = false;
  }
});

function onPage(name, fn) {
  if (document.body.dataset.page === name) fn();
}

document.addEventListener('DOMContentLoaded', () => {
  onPage('choose', () => {
    const form = document.getElementById('pick-accounts');
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      const accounts = [...form.querySelectorAll('input[name="account"]:checked')].map((i) => i.value);
      try {
        const saved = await api('pick-accounts', { pending: form.dataset.pending, accounts });
        flash('Connected: ' + saved.map((a) => a.name).join(', '));
        location.href = '/accounts';
      } catch (err) { showErrors('pick-errors', err); }
    });
  });
  onPage('connect', () => {
    document.querySelectorAll('[data-copy]').forEach((b) => b.addEventListener('click', async () => {
      const input = document.getElementById(b.dataset.copy);
      input.select();
      try { await navigator.clipboard.writeText(input.value); } catch (_) { document.execCommand('copy'); }
      flash('Copied');
    }));
    const keys = document.getElementById('app-keys');
    if (keys) keys.addEventListener('submit', async (e) => {
      e.preventDefault();
      const d = formData(keys);
      try {
        await api('set-platform-app', { connector: keys.dataset.connector, client_id: d.client_id, client_secret: d.client_secret });
        keys.reset();
        document.getElementById('start-login').disabled = false;
        flash('Keys saved');
      } catch (err) { showErrors('connect-errors', err); }
    });
    const start = document.getElementById('start-login');
    if (start) start.addEventListener('click', async () => {
      try {
        const r = await api('connect-account', { connector: start.dataset.connector });
        if (r.kind === 'browser') location.href = r.url;
      } catch (err) { showErrors('connect-errors', err); }
    });
    const creds = document.getElementById('credentials');
    if (creds) creds.addEventListener('submit', async (e) => {
      e.preventDefault();
      const btn = creds.querySelector('button');
      btn.disabled = true;
      try {
        const r = await api('connect-account', { connector: creds.dataset.connector, fields: formData(creds) });
        const names = (r.accounts || []).map((a) => a.name).join(', ');
        flash('Connected: ' + names);
        setTimeout(() => { location.href = '/accounts'; }, 800);
      } catch (err) { showErrors('connect-errors', err); } finally { btn.disabled = false; }
    });
  });

  onPage('account-settings', () => {
    const f = document.getElementById('account-settings');
    f.addEventListener('submit', async (e) => {
      e.preventDefault();
      try {
        await api('update-account-settings', { account_id: f.dataset.accountId, settings: formData(f) });
        flash('Saved');
        showErrors('settings-errors', { errors: [] });
      } catch (err) { showErrors('settings-errors', err); }
    });
    const an = document.getElementById('analytics');
    if (an) {
      const account = an.dataset.accountId;
      const result = document.getElementById('analytics-result');
      const enabled = document.getElementById('analytics-enabled');
      if (enabled) enabled.addEventListener('change', async () => {
        try {
          await api('analytics-set', { account, enabled: enabled.checked });
          flash(enabled.checked ? 'Analytics on' : 'Analytics off');
          setTimeout(() => location.reload(), 400);
        } catch (err) { enabled.checked = !enabled.checked; showErrors('analytics-errors', err); }
      });
      const now = document.getElementById('collect-now');
      if (now) now.addEventListener('click', async () => {
        now.disabled = true;
        try {
          const r = await api('analytics-collect', { account });
          result.textContent = r.error ? 'Collection failed: ' + r.error
            : `Collected: ${r.discovered} new posts found, ${r.checked} posts checked.`;
          showErrors('analytics-errors', { errors: [] });
        } catch (err) { showErrors('analytics-errors', err); } finally { now.disabled = false; }
      });
      const scan = document.getElementById('scan-all');
      if (scan) scan.addEventListener('click', async () => {
        scan.disabled = true;
        result.textContent = 'Scanning every post; a large account takes a minute…';
        try {
          const r = await api('analytics-scan', { account });
          result.textContent = r.error ? 'Scan failed: ' + r.error
            : `Scanned: ${r.discovered} new posts found, ${r.checked} posts checked, ${r.days} days of account numbers.`;
          showErrors('analytics-errors', { errors: [] });
        } catch (err) { result.textContent = ''; showErrors('analytics-errors', err); } finally { scan.disabled = false; }
      });
      const imp = document.getElementById('analytics-import');
      if (imp) imp.addEventListener('submit', async (e) => {
        e.preventDefault();
        const file = imp.querySelector('input[type=file]').files[0];
        if (!file) return;
        const btn = imp.querySelector('button');
        btn.disabled = true;
        result.textContent = 'Importing…';
        try {
          const r = await fetch('/api/v1/analytics/import?account=' + encodeURIComponent(account) + '&name=' + encodeURIComponent(file.name),
            { method: 'POST', credentials: 'same-origin', body: file });
          const body = await r.json().catch(() => ({ errors: [{ code: 'bad_answer', message: 'The instance sent an unreadable answer' }] }));
          if (!r.ok) throw body;
          if (body.already_imported) {
            result.textContent = `This file was already imported on ${new Date(body.import.imported_at).toLocaleString()}. Nothing changed.`;
          } else {
            const skipped = body.skipped ? `, ${body.skipped} skipped` : '';
            result.textContent = `Imported ${file.name}: ${body.matched} matched to Sendcast posts, ${body.added} added, ${body.updated} updated${skipped}, ${body.days} days.`;
            if (body.skipped_reasons && body.skipped_reasons.length) result.append(el('ul', { class: 'sample' }, body.skipped_reasons.map((r) => el('li', {}, r))));
          }
          showErrors('analytics-errors', { errors: [] });
          imp.reset();
        } catch (err) { result.textContent = ''; showErrors('analytics-errors', err); } finally { btn.disabled = false; }
      });
    }
  });

  onPage('groups', () => {
    const nf = document.getElementById('new-group');
    nf.addEventListener('submit', async (e) => {
      e.preventDefault();
      try { await api('create-group', { name: formData(nf).name }); location.reload(); } catch (err) { showErrors('group-errors', err); }
    });
    document.querySelectorAll('.group').forEach((card) => {
      const id = card.dataset.groupId;
      card.querySelector('[data-action=rename]').addEventListener('click', async () => {
        try { await api('rename-group', { group: id, name: card.querySelector('.group-name').value }); flash('Renamed'); } catch (err) { flash(problems(err)[0].message, true); }
      });
      card.querySelector('[data-action=delete]').addEventListener('click', async () => {
        if (!confirm('Delete this group? Its accounts stay connected and no post changes.')) return;
        try { await api('delete-group', { group: id }); card.remove(); } catch (err) { flash(problems(err)[0].message, true); }
      });
      card.querySelectorAll('input[type=checkbox]').forEach((c) => c.addEventListener('change', async () => {
        const change = c.checked ? { add: [c.dataset.accountId] } : { remove: [c.dataset.accountId] };
        try { await api('update-group', Object.assign({ group: id }, change)); flash(c.checked ? 'Added' : 'Removed'); } catch (err) { c.checked = !c.checked; flash(problems(err)[0].message, true); }
      }));
    });
  });

  onPage('settings', () => {
    const tz = document.getElementById('time-zone');
    tz.addEventListener('submit', async (e) => {
      e.preventDefault();
      try { await api('set-time-zone', formData(tz)); flash('Saved'); } catch (err) { flash(problems(err)[0].message, true); }
    });
    const mcp = document.getElementById('mcp-toggle');
    mcp.addEventListener('click', async () => {
      try { await api('set-mcp-server', { enabled: mcp.dataset.enabled !== 'true' }); location.reload(); } catch (err) { flash(problems(err)[0].message, true); }
    });
  });
});
