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
    if (op === 'retry-target' || op === 'retry-comment') {
      await api(op, { target_id: b.dataset.targetId });
      flash(op === 'retry-comment' ? 'Retrying the comment' : 'Retrying');
      setTimeout(() => location.reload(), 600);
    } else if (op === 'dismiss-target') {
      await api('dismiss-target', { target_id: b.dataset.targetId });
      const li = b.closest('li');
      const list = li && li.parentElement;
      if (li) li.remove();
      if (list && !list.children.length) list.before(el('p', { class: 'empty' }, 'Nothing needs attention.'));
      flash('Dismissed');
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
    const alerts = document.getElementById('alerts-form');
    const setAlerts = async (url) => {
      try { await api('set-alerts', { url }); location.reload(); } catch (err) { flash(problems(err)[0].message, true); }
    };
    alerts.addEventListener('submit', (e) => { e.preventDefault(); setAlerts(formData(alerts).url); });
    const off = document.getElementById('alerts-off');
    if (off) off.addEventListener('click', () => setAlerts(''));
    const testAlert = document.getElementById('alerts-test');
    if (testAlert) testAlert.addEventListener('click', async () => {
      testAlert.disabled = true;
      try { await api('test-alert', {}); flash('Sent'); } catch (err) { flash(problems(err)[0].message, true); }
      testAlert.disabled = false;
    });
    const mcp = document.getElementById('mcp-toggle');
    mcp.addEventListener('click', async () => {
      try { await api('set-mcp-server', { enabled: mcp.dataset.enabled !== 'true' }); location.reload(); } catch (err) { flash(problems(err)[0].message, true); }
    });
  });
});

// ---- keyboard: one list of commands drives the keys, the ? sheet, the ⌘K palette and the key hints.
// Keys follow Linear's letters, and one meaning per kind of action (see the add-keyboard-shortcuts design).
(() => {
  const mac = /mac|iphone|ipad/i.test((navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || '');
  const GLYPH = { mod: mac ? '⌘' : 'Ctrl', Enter: mac ? '↵' : 'Enter', ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→', Escape: 'Esc' };
  const ARIA = { mod: mac ? 'Meta' : 'Control' };
  const GROUPS = ['Anywhere', 'Go to', 'Lists', 'Write', 'Calendar'];
  const commands = [];
  const page = () => document.body.dataset.page;
  const signedIn = () => !!document.querySelector('header.top');

  // keys: alternatives split by '|', a sequence's steps by ' ', a chord's parts by '+': 'g c', 'j|ArrowDown', 'mod+Enter'.
  function command(c) { commands.push(Object.assign({ group: 'Anywhere', when: () => true }, c)); }
  const alternatives = (c) => (c.keys ? c.keys.split('|') : []);
  const byId = (id) => commands.find((c) => c.id === id);
  const available = (c, stroke) => signedIn() && !!c.when(stroke);

  function keysEl(c) {
    const out = el('span', { class: 'keys' });
    alternatives(c).forEach((alt, i) => {
      if (i) out.append(' or ');
      alt.split(' ').forEach((step, j) => {
        if (j) out.append(' then ');
        step.split('+').forEach((k) => out.append(el('kbd', {}, GLYPH[k] || (k.length === 1 ? k.toUpperCase() : k))));
      });
    });
    return out;
  }

  // ---- matching
  const typingIn = (t) => t && t.matches && t.matches('textarea, select, [contenteditable=""], [contenteditable="true"], input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit]):not([type=reset]):not([type=file])');
  function strokeOf(e) {
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (e.altKey) return null;
    const mod = mac ? e.metaKey : e.ctrlKey;
    if (mod) return 'mod+' + k;
    if ((mac ? e.ctrlKey : e.metaKey)) return null;
    return k;
  }
  let pending = '';
  let pendingTimer = 0;
  function clearPending() { pending = ''; clearTimeout(pendingTimer); hint.hidden = true; }

  document.addEventListener('keydown', (e) => {
    if (e.defaultPrevented || e.isComposing || !signedIn()) return;
    if (document.querySelector('dialog[open]')) return;
    const stroke = strokeOf(e);
    if (!stroke || ['Shift', 'Meta', 'Control', 'Alt'].includes(e.key)) return;
    const typing = typingIn(e.target);
    if (typing && stroke === 'Escape') { e.target.blur(); clearPending(); return; }
    const seq = pending ? pending + ' ' + stroke : stroke;
    const hit = commands.find((c) => c.run && (!typing || c.inFields) && alternatives(c).includes(seq) && available(c, stroke));
    if (hit) { e.preventDefault(); clearPending(); hit.run(); return; }
    if (!pending && !typing && commands.some((c) => c.run && alternatives(c).some((a) => a.startsWith(seq + ' ')) && available(c, stroke))) {
      e.preventDefault();
      pending = seq;
      pendingTimer = setTimeout(clearPending, 1000);
      showHint(seq);
      return;
    }
    clearPending();
  });

  // ---- the "G then…" hint
  const hint = el('div', { class: 'seq-hint', role: 'status', hidden: true });
  function showHint(first) {
    const next = commands.filter((c) => c.run && available(c) && alternatives(c).some((a) => a.startsWith(first + ' ')));
    hint.replaceChildren(el('span', { class: 'lead' }, el('kbd', {}, first.toUpperCase()), 'then'),
      ...next.flatMap((c) => [el('kbd', {}, alternatives(c).find((a) => a.startsWith(first + ' ')).split(' ')[1].toUpperCase()), el('span', {}, c.short || c.name)]));
    hint.hidden = false;
  }

  // ---- the ? sheet
  let sheet = null;
  function openSheet() {
    if (!sheet) {
      sheet = el('dialog', { class: 'keys-sheet', 'aria-labelledby': 'keys-sheet-title' },
        el('header', {}, el('h2', { id: 'keys-sheet-title' }, 'Keyboard shortcuts'),
          el('button', { type: 'button', class: 'secondary small', onclick: () => sheet.close() }, 'Close')),
        el('div', { class: 'keys-body', tabindex: '-1', autofocus: true }, GROUPS.map((g) => {
          const list = commands.filter((c) => c.group === g && c.keys);
          return list.length ? el('section', {}, el('h3', {}, g),
            el('dl', {}, list.map((c) => el('div', {}, el('dt', {}, c.name), el('dd', {}, keysEl(c)))))) : null;
        })));
      sheet.addEventListener('click', (e) => { if (e.target === sheet) sheet.close(); });
      document.body.append(sheet);
    }
    sheet.showModal();
  }

  // ---- the ⌘K palette
  let pal = null;
  function openPalette() {
    if (!pal) {
      const input = el('input', { type: 'text', role: 'combobox', 'aria-label': 'Command', 'aria-expanded': 'true', 'aria-controls': 'palette-list', 'aria-autocomplete': 'list', autocomplete: 'off', spellcheck: 'false', placeholder: 'Type a command…' });
      const list = el('ul', { id: 'palette-list', role: 'listbox', 'aria-label': 'Commands' });
      const empty = el('p', { class: 'empty', hidden: true }, 'No command matches.');
      const ask = el('p', { class: 'confirm', role: 'alert', hidden: true });
      pal = el('dialog', { class: 'palette', 'aria-label': 'Command palette' }, input, list, empty, ask);
      let shown = [];
      let at = 0;
      let confirming = null;
      const select = (i) => {
        at = Math.max(0, Math.min(shown.length - 1, i));
        [...list.children].forEach((li, j) => li.setAttribute('aria-selected', String(j === at)));
        const cur = list.children[at];
        if (cur) { input.setAttribute('aria-activedescendant', cur.id); cur.scrollIntoView({ block: 'nearest' }); } else input.removeAttribute('aria-activedescendant');
      };
      const fill = () => {
        const q = input.value.trim().toLowerCase();
        shown = commands.filter((c) => c.run && available(c) && (!q || c.name.toLowerCase().includes(q) || (c.also || '').includes(q)));
        shown.sort((a, b) => (b.name.toLowerCase().startsWith(q) ? 1 : 0) - (a.name.toLowerCase().startsWith(q) ? 1 : 0));
        list.replaceChildren(...shown.map((c, i) => el('li', { id: 'palette-' + c.id, role: 'option', class: c.confirm ? 'warn' : null,
          onmousedown: (e) => { e.preventDefault(); select(i); choose(); }, onmousemove: () => { if (at !== i) select(i); } },
        el('span', { class: 'name' }, c.name), c.keys ? keysEl(c) : null)));
        empty.hidden = shown.length > 0;
        select(0);
      };
      const back = () => { confirming = null; ask.hidden = true; list.hidden = false; fill(); input.focus(); };
      const run = (c) => { pal.close(); c.run(); };
      const choose = () => {
        const c = confirming || shown[at];
        if (!c) return;
        if (confirming || !c.confirm) return run(c);
        confirming = c;
        list.hidden = true;
        empty.hidden = true;
        ask.textContent = c.confirm() + ' Press ' + GLYPH.Enter + ' to confirm, Esc to go back.';
        ask.hidden = false;
      };
      input.addEventListener('input', () => { if (confirming) back(); else fill(); });
      input.addEventListener('keydown', (e) => {
        if (e.key === 'ArrowDown') { e.preventDefault(); select(at + 1); }
        else if (e.key === 'ArrowUp') { e.preventDefault(); select(at - 1); }
        else if (e.key === 'Enter') { e.preventDefault(); choose(); }
        else if (e.key === 'Escape' && confirming) { e.preventDefault(); back(); }
      });
      pal.addEventListener('click', (e) => { if (e.target === pal) pal.close(); });
      pal.addEventListener('close', () => { input.value = ''; confirming = null; ask.hidden = true; list.hidden = false; });
      pal.fill = fill;
      document.body.append(pal);
    }
    pal.fill();
    pal.showModal();
    pal.querySelector('input').focus();
  }

  // ---- key hints on hover (after a rest) and on keyboard focus (at once)
  const tip = el('div', { class: 'keytip', role: 'tooltip', id: 'keytip', hidden: true });
  let tipTimer = 0;
  function showTip(target) {
    const c = byId(target.dataset.command);
    if (!c || !c.keys) return;
    tip.replaceChildren(el('span', {}, c.name), keysEl(c));
    tip.hidden = false;
    const r = target.getBoundingClientRect();
    const w = tip.offsetWidth;
    tip.style.setProperty('--tip-x', Math.max(8, Math.min(innerWidth - w - 8, r.left)) + 'px');
    tip.style.setProperty('--tip-y', (r.bottom + 6) + 'px');
  }
  function hideTip() { clearTimeout(tipTimer); tip.hidden = true; }
  const hasTip = (t) => t && t.closest && t.closest('[data-command]');
  document.addEventListener('pointerover', (e) => {
    const t = hasTip(e.target);
    if (!t || e.pointerType === 'touch') return;
    clearTimeout(tipTimer);
    tipTimer = setTimeout(() => showTip(t), 800);
  });
  document.addEventListener('pointerout', (e) => { if (hasTip(e.target)) hideTip(); });
  document.addEventListener('focusin', (e) => { const t = hasTip(e.target); if (t && t.matches(':focus-visible')) showTip(t); });
  document.addEventListener('focusout', hideTip);
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') hideTip(); }, true);

  // ---- list rows: j and k put focus on a row's link, so Enter is the browser's own
  const rows = () => (['home', 'calendar'].includes(page()) ? [...document.querySelectorAll('main .list > li')].filter((li) => li.offsetParent !== null && li.querySelector('a[href]')) : []);
  const cursorRow = () => rows().find((li) => li.classList.contains('at-cursor') && li.contains(document.activeElement)) || null;
  function moveRow(step) {
    const list = rows();
    const i = list.indexOf(cursorRow());
    const n = i < 0 ? (step > 0 ? 0 : list.length - 1) : Math.max(0, Math.min(list.length - 1, i + step));
    list.forEach((li) => li.classList.toggle('at-cursor', li === list[n]));
    const link = list[n].querySelector('.what a[href], a.what, .head a[href], a[href]');
    link.focus();
    list[n].scrollIntoView({ block: 'nearest' });
  }
  const retryIn = (li) => li && li.querySelector('[data-op=retry-target]');

  // ---- calendar links, exposed by the template
  const calLink = (name) => { const t = document.querySelector('[data-key-' + name + ']'); return t ? t.dataset['key' + name[0].toUpperCase() + name.slice(1)] : ''; };
  const go = (href) => () => { location.href = href; };

  // ---- the commands
  command({ id: 'new-post', name: 'New post', keys: 'c', also: 'write create compose', run: () => { sessionStorage.setItem('sendcast-focus-text', '1'); location.href = '/compose'; } });
  command({ id: 'palette', name: 'Open command palette', keys: 'mod+k', inFields: true, run: openPalette, when: () => !document.querySelector('dialog[open]') });
  command({ id: 'sheet', name: 'Keyboard shortcuts', keys: '?', also: 'help keys', run: openSheet });
  command({ id: 'leave-field', name: 'Leave a text field', keys: 'Escape' });
  for (const [k, short, path] of [['h', 'home', '/'], ['c', 'calendar', '/calendar'], ['p', 'performance', '/performance'], ['a', 'accounts', '/accounts'], ['g', 'groups', '/groups'], ['s', 'settings', '/settings']]) {
    command({ id: 'go-' + short, name: 'Go to ' + short, short, group: 'Go to', keys: 'g ' + k, run: go(path) });
  }
  command({ id: 'row-next', name: 'Next row', group: 'Lists', keys: 'j|ArrowDown', run: () => moveRow(1),
    when: (s) => rows().length && (!s || s.length === 1 || cursorRow()) });
  command({ id: 'row-prev', name: 'Previous row', group: 'Lists', keys: 'k|ArrowUp', run: () => moveRow(-1),
    when: (s) => rows().length && (!s || s.length === 1 || cursorRow()) });
  command({ id: 'row-open', name: 'Open the row', group: 'Lists', keys: 'Enter' });
  command({ id: 'row-retry', name: 'Retry the row', group: 'Lists', keys: 'r', run: () => retryIn(cursorRow()).click(), when: () => !!retryIn(cursorRow()) });
  command({ id: 'month-prev', name: 'Previous month', group: 'Calendar', keys: 'ArrowLeft', run: () => go(calLink('prev'))(), when: () => !!calLink('prev') });
  command({ id: 'month-next', name: 'Next month', group: 'Calendar', keys: 'ArrowRight', run: () => go(calLink('next'))(), when: () => !!calLink('next') });
  command({ id: 'month-today', name: 'This month', group: 'Calendar', keys: 't', also: 'today', run: () => go(calLink('today'))(), when: () => !!calLink('today') });
  command({ id: 'view-month', name: 'Month view', group: 'Calendar', keys: '1', run: () => go(calLink('month'))(), when: () => !!calLink('month') });
  command({ id: 'view-list', name: 'List view', group: 'Calendar', keys: '2', run: () => go(calLink('list'))(), when: () => !!calLink('list') });

  document.addEventListener('DOMContentLoaded', () => {
    if (!signedIn()) return;
    document.body.append(hint, tip);
    // Declare single chords to assistive technology; sequences have no ARIA form, the hint names them.
    document.querySelectorAll('[data-command]').forEach((t) => {
      const c = byId(t.dataset.command);
      if (!c || !c.keys) return;
      const chords = alternatives(c).filter((a) => !a.includes(' ')).map((a) => a.split('+').map((k) => ARIA[k] || (k.length === 1 ? k.toUpperCase() : k)).join('+'));
      if (chords.length) t.setAttribute('aria-keyshortcuts', chords.join(' '));
    });
    if (page() === 'compose' && sessionStorage.getItem('sendcast-focus-text')) {
      sessionStorage.removeItem('sendcast-focus-text');
      const t = document.getElementById('shared-text');
      if (t) t.focus();
    }
  });

  window.sendcast.command = command;
  window.sendcast.commands = commands;
})();
