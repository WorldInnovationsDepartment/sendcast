// The composer: shared content, per-account cards with their own content and options, live
// validation through `validate-post`, and schedule / publish now / save draft.
'use strict';

document.addEventListener('DOMContentLoaded', () => {
  if (document.body.dataset.page !== 'compose') return;
  const { api, upload, el, showErrors, flash, problems, strip } = window.sendcast;
  const boot = JSON.parse(document.getElementById('boot').textContent);
  const connectors = Object.fromEntries(boot.connectors.map((c) => [c.id, c]));
  const accounts = Object.fromEntries(boot.accounts.filter((a) => a.state !== 'disconnected').map((a) => [a.id, a]));
  const media = Object.fromEntries((boot.media || []).map((m) => [m.id, m]));

  // State. `own[acc]` is an array of parts when the account has its own content.
  const state = { postId: null, selected: [], text: '', media: [], own: {}, options: {} };
  const post = boot.post;
  if (post) {
    state.postId = post.id;
    state.text = post.text;
    state.media = post.media.map((m) => ({ id: m.id, alt: m.alt }));
    for (const t of post.targets) {
      if (t.state === 'cancelled') continue;
      if (!accounts[t.account_id]) continue;
      state.selected.push(t.account_id);
      if (t.parts) state.own[t.account_id] = t.parts.map((p) => ({ text: p.text, media: p.media.map((m) => ({ id: m.id, alt: m.alt })) }));
      if (t.options && Object.keys(t.options).length) state.options[t.account_id] = t.options;
    }
    document.getElementById('compose-title').textContent = 'Edit post';
  }

  const existing = Object.fromEntries((post ? post.targets : []).map((t) => [t.account_id, t]));
  const editable = ['draft', 'scheduled', 'failed', 'needs_attention'];

  // ---- time
  const when = document.getElementById('when');
  document.getElementById('tz').textContent = boot.time_zone;
  if (boot.when) when.value = boot.when;

  // Local datetime-local value in the instance's time zone -> RFC 3339 with that zone's offset.
  function withOffset(local) {
    if (!local) return null;
    const [d, t] = local.split('T');
    const [y, mo, da] = d.split('-').map(Number);
    const [h, mi] = t.split(':').map(Number);
    const guess = Date.UTC(y, mo - 1, da, h, mi);
    const offsetAt = (ms) => {
      const parts = new Intl.DateTimeFormat('en-US', { timeZone: boot.time_zone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
        .formatToParts(new Date(ms)).reduce((o, p) => (o[p.type] = p.value, o), {});
      const asUtc = Date.UTC(+parts.year, +parts.month - 1, +parts.day, +parts.hour % 24, +parts.minute);
      return Math.round((asUtc - ms) / 60000);
    };
    let off = offsetAt(guess);
    off = offsetAt(guess - off * 60000);
    const sign = off >= 0 ? '+' : '-';
    const a = Math.abs(off);
    const pad = (n) => String(n).padStart(2, '0');
    return `${d}T${pad(h)}:${pad(mi)}:00${sign}${pad(Math.floor(a / 60))}:${pad(a % 60)}`;
  }

  // ---- account and group chips
  const accBox = document.getElementById('accounts');
  const groupBox = document.getElementById('groups');
  function chips() {
    accBox.replaceChildren(...Object.values(accounts).map((a) => {
      const on = state.selected.includes(a.id);
      const reconnect = a.state === 'reconnect_required';
      // One grain marks the chip: on the grid when selected, an empty slot when not, hollow when it needs reconnecting.
      return el('button', {
        type: 'button', class: 'chip', 'data-account-id': a.id, 'aria-pressed': String(on),
        title: reconnect ? 'Needs reconnecting' : null,
        onclick: () => { toggle(a.id); },
      }, strip([{ state: reconnect ? 'failed' : on ? 'queued' : 'empty' }]),
      a.name + ' · ' + (connectors[a.connector] ? connectors[a.connector].name : a.connector),
      reconnect ? el('span', { class: 'visually-hidden' }, ', needs reconnecting') : null);
    }));
    groupBox.replaceChildren(...boot.groups.map((g) => el('button', {
      type: 'button', class: 'chip group', 'data-group-id': g.id,
      onclick: () => {
        const ids = g.accounts.map((m) => m.id).filter((id) => accounts[id]);
        const all = ids.every((id) => state.selected.includes(id));
        for (const id of ids) {
          const on = state.selected.includes(id);
          if (all ? on : !on) toggle(id, true);
        }
        render();
      },
    }, g.name + ' (' + g.accounts.length + ')')));
    if (!Object.keys(accounts).length) accBox.append(el('p', {}, 'No accounts yet. ', el('a', { href: '/accounts' }, 'Connect one')));
  }
  function toggle(id, quiet) {
    const i = state.selected.indexOf(id);
    if (i >= 0) state.selected.splice(i, 1); else state.selected.push(id);
    if (!quiet) render();
  }

  // ---- media helpers
  function mediaList(list, onChange) {
    const box = el('div', { class: 'media' });
    list.forEach((ref, i) => {
      const m = media[ref.id] || { id: ref.id, kind: 'image', name: ref.id };
      const src = '/media/' + encodeURIComponent(ref.id);
      box.append(el('figure', { 'data-media-id': ref.id },
        // The thumbnail is cropped; it opens the whole file in a new tab, so the post stays as it is.
        el('a', { class: 'thumb', href: src, target: '_blank', rel: 'noopener', 'aria-label': 'Open ' + m.name },
          m.kind === 'video' ? el('video', { src, muted: true, preload: 'metadata' }) : el('img', { src, alt: ref.alt || m.alt || '' })),
        el('figcaption', {}, m.name,
          m.kind === 'image' ? el('input', { placeholder: 'Alt text', value: ref.alt || m.alt || '', 'aria-label': 'Alt text for ' + m.name,
            oninput: (e) => { ref.alt = e.target.value; onChange(false); },
            // Also store it with the media, so the next post that uses this image gets it too.
            onchange: (e) => { api('set-media-alt', { media_id: ref.id, alt: e.target.value }).then((r) => { media[ref.id] = r; }).catch(() => {}); } }) : null,
          el('button', { type: 'button', class: 'secondary small', onclick: () => { list.splice(i, 1); onChange(true); } }, 'Remove'))));
    });
    return box;
  }
  async function addFiles(files, list, onChange, bar) {
    for (const f of files) {
      const p = el('progress', { max: 1, value: 0 });
      bar.append(p);
      try {
        const rec = await upload(f, (v) => { p.value = v; });
        media[rec.id] = rec;
        list.push({ id: rec.id });
        onChange(true);
      } catch (err) {
        flash(problems(err).map((x) => x.message + (x.hint ? ' ' + x.hint : '')).join(' '), true);
      } finally { p.remove(); }
    }
  }

  // ---- shared content
  const shared = document.getElementById('shared-text');
  shared.value = state.text;
  shared.addEventListener('input', () => { state.text = shared.value; validateSoon(); renderPreviews(); });
  const sharedMedia = document.getElementById('shared-media');
  function renderSharedMedia() { sharedMedia.replaceChildren(...mediaList(state.media, (re) => { if (re) renderSharedMedia(); validateSoon(); }).childNodes); }
  document.getElementById('shared-upload').addEventListener('change', (e) => {
    addFiles([...e.target.files], state.media, () => { renderSharedMedia(); validateSoon(); }, sharedMedia.parentElement);
    e.target.value = '';
  });

  // ---- options whose values come from the platform (x-choices), fetched per account
  const choiceCache = {};
  function choiceField(acc, name, p, values, set, id) {
    const many = p.type === 'array' || (Array.isArray(p.type) && p.type.includes('array'));
    const box = el('span', { class: 'choices', 'data-option': name, 'data-choices': 'loading' }, el('span', { class: 'muted small' }, 'Loading values…'));
    const others = Object.fromEntries(Object.entries(values).filter(([k]) => k !== name));
    const key = acc + '|' + name + '|' + JSON.stringify(others);
    const typed = (why) => {
      const current = many ? (values[name] || []).join(', ') : (values[name] ?? '');
      box.dataset.choices = 'unavailable';
      box.replaceChildren(
        el('input', { id, 'data-option': name, value: current, placeholder: many ? 'Comma separated' : 'Type a value',
          oninput: (e) => set(many ? e.target.value.split(',').map((s) => s.trim()).filter(Boolean) : e.target.value) }),
        el('span', { class: 'hint small warn', 'data-choices-error': name }, 'The list could not be loaded' + (why ? ' (' + why + ')' : '') + '; type a value.'));
    };
    const open = !!(p['x-choices-open'] || (p.items && p.items['x-choices-open']));
    const fill = (list) => {
      box.dataset.choices = 'loaded';
      if (open) {
        // An open list: the values are suggestions and any typed value is kept.
        const listId = id + '-values';
        const current = many ? (values[name] || []).join(', ') : (values[name] ?? '');
        box.replaceChildren(
          el('input', { id, 'data-option': name, list: listId, value: current, placeholder: many ? 'Comma separated' : 'Choose or type a value',
            oninput: (e) => set(many ? e.target.value.split(',').map((s) => s.trim()).filter(Boolean) : e.target.value) }),
          el('datalist', { id: listId }, list.map((c) => el('option', { value: c.value }, c.label))),
          many && list.length ? el('span', { class: 'hint small' }, 'Yours: ' + list.map((c) => c.value).join(', ')) : null);
        return;
      }
      if (many) {
        const chosen = new Set(values[name] || []);
        box.replaceChildren(...list.map((c) => el('label', { class: 'small' }, el('input', { type: 'checkbox', value: c.value, checked: chosen.has(c.value) || null,
          onchange: (e) => { if (e.target.checked) chosen.add(c.value); else chosen.delete(c.value); set([...chosen].length ? [...chosen] : ''); } }), ' ' + c.label)));
      } else {
        const current = values[name];
        const known = list.some((c) => c.value === current);
        box.replaceChildren(el('select', { id, 'data-option': name, onchange: (e) => set(e.target.value) },
          el('option', { value: '' }, '—'),
          current && !known ? el('option', { value: current, selected: true }, current + ' (not in the list)') : null,
          list.map((c) => el('option', { value: c.value, selected: c.value === current || null }, c.label))));
      }
    };
    const p0 = choiceCache[key] || (choiceCache[key] = api('list-option-values', { account_id: acc, option: name, options: others }));
    p0.then(fill, (err) => { delete choiceCache[key]; typed((problems(err)[0] || {}).message); });
    return box;
  }

  // ---- option fields from a JSON Schema
  function optionFields(acc, schema) {
    const props = (schema && schema.properties) || {};
    const required = (schema && schema.required) || [];
    const values = state.options[acc] || (state.options[acc] = {});
    return Object.entries(props).map(([name, p]) => {
      const label = (p.title || name.replace(/_/g, ' ')) + (required.includes(name) ? ' *' : '');
      const id = 'opt-' + acc + '-' + name;
      const set = (v) => { if (v === '' || v === undefined) delete values[name]; else values[name] = v; validateSoon(); };
      const allowed = (p.enum || (p.anyOf || p.oneOf || []).flatMap((x) => x.enum || (x.const !== undefined ? [x.const] : []))).filter((x) => x !== null);
      let input;
      const source = p['x-choices'] || (p.items && p.items['x-choices']);
      if (source) {
        input = choiceField(acc, name, p, values, set, id);
      } else if (allowed.length) {
        input = el('select', { id, 'data-option': name, onchange: (e) => set(e.target.value) },
          el('option', { value: '' }, p.default !== undefined ? 'Default (' + p.default + ')' : '—'),
          allowed.map((v) => el('option', { value: v, selected: values[name] === v }, v)));
      } else if (p.type === 'boolean' || (Array.isArray(p.type) && p.type.includes('boolean'))) {
        input = el('input', { id, type: 'checkbox', 'data-option': name, checked: !!values[name], onchange: (e) => set(e.target.checked) });
      } else if (p.type === 'array' || (Array.isArray(p.type) && p.type.includes('array'))) {
        input = el('input', { id, 'data-option': name, value: (values[name] || []).join(', '), placeholder: 'Comma separated',
          oninput: (e) => set(e.target.value.split(',').map((s) => s.trim()).filter(Boolean)) });
      } else if (p.type === 'integer' || p.type === 'number') {
        input = el('input', { id, type: 'number', 'data-option': name, value: values[name] ?? '', oninput: (e) => set(e.target.value === '' ? '' : Number(e.target.value)) });
      } else {
        input = el('input', { id, 'data-option': name, value: values[name] ?? '', placeholder: p.default ?? '', oninput: (e) => set(e.target.value) });
      }
      return el('label', { for: id }, label, p.description ? el('span', { class: 'hint small' }, ' ' + p.description) : null, input);
    });
  }

  // ---- per-target cards
  const targetsBox = document.getElementById('targets');
  let lastReport = { targets: [], problems: [] };
  function card(acc) {
    const a = accounts[acc];
    const c = connectors[a.connector] || { text: { max: 0 }, media: {}, options_schema: {} };
    const own = state.own[acc];
    const box = el('section', { class: 'sect target', 'data-account-id': acc });
    const header = el('header', {}, el('h2', {}, a.name), el('span', { class: 'badge' }, c.name || a.connector),
      a.state !== 'ok' ? el('span', { class: 'badge ' + a.state }, a.state.replace(/_/g, ' ')) : null,
      el('span', { class: 'grow' }),
      el('label', { class: 'small' }, el('input', { type: 'checkbox', checked: !!own, 'data-own': acc, onchange: (e) => {
        if (e.target.checked) state.own[acc] = [{ text: state.text, media: state.media.map((m) => ({ ...m })) }];
        else if (confirm(`Drop the own text of ${a.name} and use the shared text again?`)) delete state.own[acc];
        else { e.target.checked = true; return; }
        render();
      } }), 'Own text'));
    box.append(header);
    if (own) {
      own.forEach((part, i) => {
        const pbox = el('div', { class: 'part' });
        const ta = el('textarea', { rows: 4, 'data-part': i, 'aria-label': `Text of part ${i + 1} for ${a.name}`, oninput: (e) => { part.text = e.target.value; validateSoon(); renderPreviews(); } });
        ta.value = part.text;
        const mbox = el('div');
        const redraw = () => { mbox.replaceChildren(mediaList(part.media, (re) => { if (re) redraw(); validateSoon(); })); };
        redraw();
        // Native append writes null as the text "null", so the heading is only spread in when there is one.
        pbox.append(
          ...(own.length > 1 ? [el('div', { class: 'row' }, el('strong', { class: 'grow small' }, `Part ${i + 1}`),
            el('button', { type: 'button', class: 'secondary', onclick: () => { own.splice(i, 1); render(); } }, 'Remove part'))] : []),
          ta, el('div', { class: 'counter', 'data-counter': i }), mbox,
          el('label', { class: 'upload small' }, 'Add image, video or PDF', el('input', { type: 'file', accept: 'image/*,video/*,application/pdf', multiple: true, onchange: (e) => {
            addFiles([...e.target.files], part.media, () => { redraw(); validateSoon(); }, pbox); e.target.value = '';
          } })));
        box.append(pbox);
      });
      if (c.thread && own.length < c.thread.max_parts) {
        box.append(el('button', { type: 'button', class: 'secondary', 'data-add-part': acc, onclick: () => { own.push({ text: '', media: [] }); render(); } }, 'Add thread part'));
      }
    } else {
      box.append(el('div', { class: 'counter', 'data-counter': 0 }));
    }
    const opts = optionFields(acc, c.options_schema);
    if (opts.length) box.append(el('details', { open: Object.keys(state.options[acc] || {}).length ? true : null }, el('summary', {}, 'Options'), ...opts));
    const t = existing[acc];
    if (t && t.state !== 'cancelled') {
      box.append(el('p', { class: 'state small muted' }, 'State:', el('span', { class: 'badge ' + t.state }, t.state.replace(/_/g, ' ')),
        t.url ? el('a', { href: t.url, rel: 'noopener', target: '_blank' }, 'published item') : null,
        editable.includes(t.state) ? el('button', { type: 'button', class: 'danger', 'data-cancel-target': t.id, onclick: async () => {
          if (!confirm('Cancel this post for ' + a.name + '?')) return;
          try { await api('cancel-target', { target_id: t.id }); location.reload(); } catch (err) { flash(problems(err)[0].message, true); }
        } }, 'Cancel for this account') : null));
    }
    box.append(el('div', { class: 'inserts row', 'data-inserts': acc }));
    box.append(el('div', { class: 'warnings small', 'data-warnings': acc }));
    box.append(el('div', { class: 'errors', 'data-errors': acc }), el('div', { class: 'preview', 'data-preview': acc }));
    return box;
  }

  function renderPreviews() {
    for (const acc of state.selected) {
      const box = targetsBox.querySelector(`[data-preview="${CSS.escape(acc)}"]`);
      if (!box) continue;
      const parts = state.own[acc] || [{ text: state.text, media: state.media }];
      box.replaceChildren(el('div', { class: 'muted small' }, 'Preview'), ...parts.map((p) => el('div', { class: 'post' },
        p.text || el('span', { class: 'muted' }, '(no text)'),
        p.media.length ? el('div', { class: 'muted small' }, p.media.length + ' attached') : null)));
    }
  }

  let images = null; // the image panel, set up below
  function render() {
    if (images) images.redraw();
    chips();
    targetsBox.replaceChildren(...state.selected.map(card));
    renderPreviews();
    applyReport(lastReport);
    validateSoon();
  }

  // ---- validation
  function input() {
    const body = { text: state.text, media: state.media.map(clean), accounts: [...state.selected], targets: [] };
    for (const acc of state.selected) {
      const t = { account: acc };
      if (state.own[acc]) t.parts = state.own[acc].map((p) => ({ text: p.text, media: p.media.map(clean) }));
      const o = state.options[acc];
      if (o && Object.keys(o).length) t.options = o;
      if (t.parts || t.options) body.targets.push(t);
    }
    if (state.postId) body.post_id = state.postId;
    return body;
  }
  function clean(m) { return m.alt ? { id: m.id, alt: m.alt } : { id: m.id }; }

  function applyReport(r) {
    lastReport = r;
    const byAcc = {};
    for (const t of r.targets || []) byAcc[t.account_id] = t;
    for (const box of targetsBox.querySelectorAll('.target')) {
      const acc = box.dataset.accountId;
      const t = byAcc[acc];
      box.classList.toggle('invalid', !!(t && t.problems.length));
      box.classList.toggle('valid', !!(t && !t.problems.length));
      box.querySelectorAll('[data-counter]').forEach((c) => {
        const n = Number(c.dataset.counter);
        const count = t && t.counts[n];
        c.textContent = count ? `${count.length} / ${count.limit}` : '';
        c.classList.toggle('over', !!(count && count.length > count.limit));
      });
      showErrors(box.querySelector('[data-errors]'), { errors: t ? t.problems : [] });
      showErrors(box.querySelector('[data-warnings]'), { errors: (t && t.warnings) || [] });
      insertButtons(acc, box.querySelector('[data-inserts]'), (t && t.inserts) || []);
    }
    // Problems not tied to one target (time, accounts) go above the buttons.
    const general = (r.problems || []).filter((p) => !(p.path || '').startsWith('targets['));
    showErrors('blocking', { errors: general });
  }

  // Site articles: put an attached file into the article's own text at its public address.
  function insertButtons(acc, box, inserts) {
    if (!box) return;
    const nameOf = (id) => (media[id] || {}).name || id;
    const gen = takesCover(acc) ? [el('button', { type: 'button', class: 'secondary small', 'data-generate-cover': acc,
      onclick: () => images.open({ shape: 'wide' }) }, 'Generate cover')] : [];
    box.replaceChildren(...gen, ...inserts.flatMap((s) => {
      const f = media[s.media_id] || {};
      const out = [el('button', { type: 'button', class: 'secondary small', 'data-insert': s.media_id, title: s.address, onclick: () => insertInto(acc, s.text) }, 'Insert ' + nameOf(s.media_id))];
      if ((f.kind || (f.mime || '').split('/')[0]) === 'image') {
        const on = (state.options[acc] || {}).cover === s.media_id;
        out.push(el('button', { type: 'button', class: 'secondary small', 'data-cover': s.media_id, disabled: on || null, onclick: () => {
          (state.options[acc] || (state.options[acc] = {})).cover = s.media_id; render();
        } }, on ? 'Cover' : 'Use as cover'));
      }
      return out;
    }));
  }

  function insertInto(acc, snippet) {
    // The insert is for this site only, so the target gets its own text first.
    if (!state.own[acc]) state.own[acc] = [{ text: state.text, media: state.media.map((m) => ({ ...m })) }];
    const part = state.own[acc][0];
    const ta = targetsBox.querySelector(`[data-account-id="${CSS.escape(acc)}"] textarea[data-part="0"]`);
    const at = ta && document.activeElement === ta ? ta.selectionStart : part.text.length;
    const before = part.text.slice(0, at);
    const sep = before && !before.endsWith('\n\n') ? (before.endsWith('\n') ? '\n' : '\n\n') : '';
    part.text = before + sep + snippet + '\n' + part.text.slice(at);
    render();
  }

  let timer = null;
  let seq = 0;
  function validateSoon() {
    renderPreviews();
    clearTimeout(timer);
    timer = setTimeout(validate, 300);
  }
  async function validate() {
    const n = ++seq;
    if (!state.selected.length) { applyReport({ targets: [], problems: [] }); return; }
    const body = input();
    delete body.post_id;
    try {
      const r = await api('validate-post', body);
      if (n === seq) applyReport(r);
    } catch (err) {
      if (n === seq) applyReport({ targets: [], problems: problems(err) });
    }
  }

  // ---- saving
  async function save(op, needsTime) {
    const body = input();
    const at = withOffset(when.value);
    // The month to return to, taken now: the field stays editable while the request is out.
    const month = at && op !== 'publish-now' ? when.value.slice(0, 7) : '';
    if (at) body.at = at;
    else if (needsTime) { showErrors('blocking', { errors: [{ code: 'missing_time', message: 'Pick a time to schedule' }] }); return; }
    if (op === 'publish-now') delete body.at;
    const buttons = document.querySelectorAll('.actions button');
    buttons.forEach((b) => { b.disabled = true; });
    try {
      const r = await api(op, body);
      state.postId = r.post.id;
      flash(op === 'save-draft' ? 'Draft saved' : op === 'publish-now' ? 'Publishing now' : 'Scheduled');
      history.replaceState(null, '', '/compose/' + r.post.id);
      // Back to the month the post sits in, so it is in view; publish-now has no time of its own.
      setTimeout(() => { location.href = month ? '/calendar?month=' + month : '/calendar'; }, 900);
    } catch (err) {
      const list = problems(err);
      const targets = {};
      for (const p of list) {
        const m = /^targets\[([^\]]+)\]/.exec(p.path || '');
        if (m) (targets[m[1]] = targets[m[1]] || { account_id: m[1], counts: [], problems: [] }).problems.push(p);
      }
      applyReport({ targets: Object.values(targets), problems: list });
      flash('Not saved: ' + list.length + ' problem' + (list.length === 1 ? '' : 's'), true);
    } finally {
      buttons.forEach((b) => { b.disabled = false; });
    }
  }
  document.getElementById('schedule').addEventListener('click', () => save('schedule-post', true));
  document.getElementById('publish-now').addEventListener('click', () => save('publish-now', false));
  document.getElementById('save-draft').addEventListener('click', () => save('save-draft', false));

  if (state.postId) {
    document.querySelector('.actions').append(el('button', { type: 'button', class: 'danger', id: 'cancel-post', onclick: async () => {
      if (!confirm('Cancel every target of this post that has not started? Published items stay on the platforms.')) return;
      try { await api('cancel-post', { post_id: state.postId }); location.href = '/calendar'; } catch (err) { flash(problems(err)[0].message, true); }
    } }, 'Cancel post'));
  }

  // ---- image generation (docs/images.md): one inline panel in the shared section, outside the
  // target cards, which render() rebuilds. A run is a job on the instance, polled every 2 s; its id
  // is kept in sessionStorage so a reload picks it up again.
  function takesCover(acc) {
    const a = accounts[acc];
    const c = a && connectors[a.connector];
    return !!(c && c.options_schema && c.options_schema.properties && c.options_schema.properties.cover);
  }
  function hasTitle(acc) {
    const a = accounts[acc];
    const c = a && connectors[a.connector];
    return !!(c && c.options_schema && c.options_schema.properties && c.options_schema.properties.title);
  }

  images = (() => {
    const JOB = 'sendcast-image-job';
    const RESULTS = 'sendcast-image-results';
    const opener = document.getElementById('gen-open');
    const panel = document.getElementById('gen-panel');
    let providers = boot.image_providers || [];
    let results = [];
    try { results = JSON.parse(sessionStorage.getItem(RESULTS) || '[]'); } catch (_) { results = []; }
    for (const r of results) if (r.media) media[r.media.id] = r.media;
    const SKILL = 'sendcast-image-skill';
    const ui = { prompt: '', shape: 'wide', provider: '', skill: localStorage.getItem(SKILL) || '' };
    let running = null; // { id, started (ms), typical, provider }
    let poller = null;
    let ticker = null;

    const ready = () => providers.filter((p) => p.ready);
    const fmt = (s) => Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0');
    const coverAccs = () => state.selected.filter(takesCover);

    function suggestion() {
      const titled = state.selected.find((acc) => hasTitle(acc) && (state.options[acc] || {}).title);
      const title = titled ? state.options[titled].title : '';
      const own = titled && state.own[titled] ? state.own[titled][0].text : '';
      const text = (state.text || own || '').trim();
      const first = (text.match(/^[\s\S]*?[.!?](\s|$)/) || [text])[0].replace(/\s+/g, ' ').trim().slice(0, 240);
      if (!title && !first) return '';
      const parts = [];
      parts.push(title ? `Cover image for a blog post titled "${title}".` : 'Image for a post.');
      if (first) parts.push(`The post begins: "${first}"`);
      parts.push('Calm, editorial illustration. No text or letters in the image.');
      return parts.join(' ');
    }

    function open(opts) {
      if (opts && opts.shape) ui.shape = opts.shape;
      if (!ui.prompt.trim()) ui.prompt = suggestion();
      panel.hidden = false;
      opener.setAttribute('aria-expanded', 'true');
      draw();
      const p = panel.querySelector('#gen-prompt');
      if (p) p.focus(); else { const l = panel.querySelector('a'); if (l) l.focus(); }
      if (opts && opts.shape) panel.scrollIntoView({ block: 'nearest' });
    }
    function close() {
      panel.hidden = true;
      opener.setAttribute('aria-expanded', 'false');
      opener.focus();
    }
    opener.addEventListener('click', () => { if (panel.hidden) open(); else close(); });

    function say(text) { const s = panel.querySelector('#gen-status'); if (s) s.textContent = text; }

    // Redraw the panel, keeping focus where it was (or on the prompt when that control is gone).
    function draw() {
      const had = panel.contains(document.activeElement) ? document.activeElement.id || 'gen-prompt' : null;
      paint();
      if (had) {
        const back = panel.querySelector('#' + CSS.escape(had));
        const target = back && !back.disabled ? back : panel.querySelector('#gen-prompt');
        if (target) target.focus();
      }
    }
    function paint() {
      const list = ready();
      if (!list.length && !running) {
        panel.replaceChildren(
          el('h3', { id: 'gen-head', class: 'gen-head' }, 'Generate image'),
          el('p', { class: 'para', 'data-gen-empty': '' }, 'No image provider is set up yet. Enter an OpenAI or Google key, or use the codex or agy CLI on this machine. ',
            el('a', { href: '/settings#images', target: '_blank', rel: 'noopener' }, 'Set up in Settings'),
            ' (opens in a new tab, so this post stays as it is).'),
          el('div', { class: 'actions' }, el('button', { type: 'button', class: 'secondary', onclick: close }, 'Close')));
        return;
      }
      if (!list.some((p) => p.provider === ui.provider)) ui.provider = (list.find((p) => p.default) || list[0] || {}).provider || '';
      const chosen = list.find((p) => p.provider === ui.provider);
      const prompt = el('textarea', { id: 'gen-prompt', rows: 3, placeholder: 'Describe the image, for example: flat illustration of paper planes over a teal sea, no text',
        oninput: (e) => { ui.prompt = e.target.value; },
        onkeydown: (e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); go(); } } });
      prompt.value = ui.prompt;
      const shape = el('fieldset', { class: 'gen-shape' }, el('legend', {}, 'Shape'),
        [['wide', 'Wide'], ['square', 'Square'], ['tall', 'Tall']].map(([v, label]) => el('label', { class: 'small' },
          el('input', { type: 'radio', name: 'gen-shape', value: v, checked: ui.shape === v || null, onchange: () => { ui.shape = v; } }), ' ' + label)));
      const who = list.length > 1
        ? el('label', { for: 'gen-provider' }, 'With', el('select', { id: 'gen-provider', onchange: (e) => { ui.provider = e.target.value; draw(); } },
          list.map((p) => el('option', { value: p.provider, selected: p.provider === ui.provider || null }, p.name + (p.kind === 'command' ? ' (1 to 2 min)' : '')))))
        : el('p', { class: 'muted small', 'data-gen-provider': chosen.provider }, 'With ' + chosen.name + ', which ' + chosen.typical + '.');
      // codex can be told to use one of its skills (docs/images.md); the last choice is remembered.
      const skills = (chosen && chosen.skills) || [];
      if (ui.skill && !skills.some((k) => k.name === ui.skill)) ui.skill = '';
      const picked = skills.find((k) => k.name === ui.skill);
      const skill = skills.length
        ? el('div', { class: 'gen-skill' },
          el('label', { for: 'gen-skill' }, 'Codex skill',
            el('select', { id: 'gen-skill', 'aria-describedby': 'gen-skill-about', onchange: (e) => { ui.skill = e.target.value; localStorage.setItem(SKILL, ui.skill); draw(); } },
              el('option', { value: '', selected: !ui.skill || null }, 'None: its own image tool'),
              skills.map((k) => el('option', { value: k.name, selected: k.name === ui.skill || null }, '$' + k.name)))),
          el('p', { class: 'hint small', id: 'gen-skill-about' }, picked ? picked.description : 'Name a skill to have codex follow it, for example your own cover style.'))
        : null;
      const goBtn = el('button', { type: 'button', id: 'gen-go', 'aria-busy': running ? 'true' : null, disabled: running ? true : null, onclick: go }, running ? 'Generating…' : 'Generate');
      const progress = el('div', { class: 'gen-progress', id: 'gen-progress', hidden: running ? null : true },
        el('progress', { 'aria-label': 'Generating the image' }),
        el('span', { class: 'mono', id: 'gen-elapsed', 'aria-hidden': 'true' }, running ? fmt((Date.now() - running.started) / 1000) : '0:00'),
        el('span', { class: 'small muted' }, running ? `${running.name} ${running.typical}. You can keep writing.` : ''));
      panel.replaceChildren(
        el('h3', { id: 'gen-head', class: 'gen-head' }, 'Generate image'),
        el('label', { for: 'gen-prompt' }, 'Prompt', el('span', { class: 'hint small' }, ' Only this text is sent to the provider.')),
        prompt,
        el('div', { class: 'row wrap' }, el('button', { type: 'button', class: 'secondary small', id: 'gen-refill', onclick: () => { ui.prompt = suggestion(); draw(); panel.querySelector('#gen-prompt').focus(); } }, 'Refill from post')),
        shape, who, ...(skill ? [skill] : []),
        el('div', { class: 'actions' }, goBtn, el('button', { type: 'button', class: 'secondary', onclick: close }, 'Close')),
        progress,
        el('p', { class: 'visually-hidden', role: 'status', id: 'gen-status' }),
        el('div', { class: 'errors', role: 'alert', id: 'gen-errors' }),
        el('div', { class: 'gen-results', id: 'gen-results' }, results.map(result)));
    }

    function result(r) {
      const m = r.media;
      const kept = state.media.some((x) => x.id === m.id);
      const covers = coverAccs();
      const isCover = covers.length && covers.every((acc) => (state.options[acc] || {}).cover === m.id);
      const anyCover = covers.some((acc) => (state.options[acc] || {}).cover);
      const label = covers.length ? (isCover ? 'Cover' : anyCover ? 'Replace cover' : 'Keep as cover') : (kept ? 'Added' : 'Add to post');
      const src = '/media/' + encodeURIComponent(m.id);
      return el('figure', { class: 'gen-result', 'data-media-id': m.id },
        el('a', { class: 'thumb', href: src, target: '_blank', rel: 'noopener', 'aria-label': 'Open ' + m.name },
          el('img', { src, alt: '', width: m.width || null, height: m.height || null })),
        el('figcaption', { class: 'small muted' }, (m.width && m.height ? m.width + ' × ' + m.height + ' · ' : '') + r.provider_name),
        el('div', { class: 'row wrap' },
          el('button', { type: 'button', class: 'small', 'data-keep': m.id, disabled: (covers.length ? isCover : kept) || null, onclick: () => keep(m) }, label),
          el('button', { type: 'button', class: 'secondary small', disabled: running ? true : null, onclick: go }, 'Try again'),
          el('button', { type: 'button', class: 'secondary small', onclick: () => discard(m.id) }, 'Discard')));
    }

    function saveResults() { try { sessionStorage.setItem(RESULTS, JSON.stringify(results)); } catch (_) { /* full */ } }

    function keep(m) {
      media[m.id] = m;
      if (!state.media.some((x) => x.id === m.id)) state.media.push({ id: m.id });
      const covers = coverAccs();
      for (const acc of covers) {
        (state.options[acc] || (state.options[acc] = {})).cover = m.id;
        const own = state.own[acc];
        if (own && own[0] && !own[0].media.some((x) => x.id === m.id)) own[0].media.push({ id: m.id });
      }
      renderSharedMedia();
      render();
      draw();
      flash(covers.length ? 'Set as the cover' : 'Added to the post');
    }
    function discard(id) {
      results = results.filter((r) => r.media.id !== id);
      saveResults();
      draw();
      const p = panel.querySelector('#gen-prompt');
      if (p) p.focus();
    }

    async function go() {
      if (running) return;
      const body = { prompt: ui.prompt, shape: ui.shape, wait: false };
      if (ui.provider) body.provider = ui.provider;
      const chosen = ready().find((p) => p.provider === ui.provider);
      if (ui.skill && chosen && (chosen.skills || []).some((k) => k.name === ui.skill)) body.skill = ui.skill;
      showErrors(panel.querySelector('#gen-errors'), { errors: [] });
      try {
        const job = await api('generate-image', body);
        follow(job);
        say('Generating the image with ' + job.provider_name + '.');
      } catch (err) {
        showErrors(panel.querySelector('#gen-errors'), err);
      }
    }

    function follow(job) {
      running = { id: job.id, started: Date.now() - (job.elapsed_secs || 0) * 1000, typical: job.typical, name: job.provider_name };
      sessionStorage.setItem(JOB, job.id);
      draw();
      clearInterval(ticker);
      ticker = setInterval(() => { const e = panel.querySelector('#gen-elapsed'); if (e && running) e.textContent = fmt((Date.now() - running.started) / 1000); }, 1000);
      clearTimeout(poller);
      poller = setTimeout(poll, 2000);
    }

    function stop() {
      running = null;
      sessionStorage.removeItem(JOB);
      clearInterval(ticker);
      clearTimeout(poller);
    }

    async function poll() {
      if (!running) return;
      let job;
      try {
        job = await api('get-image-job', { job_id: running.id });
      } catch (err) {
        const lost = problems(err)[0] || {};
        stop();
        draw();
        showErrors(panel.querySelector('#gen-errors'), lost.code === 'unknown_image_job'
          ? { errors: [{ code: 'image_run_lost', message: 'The run was lost, probably because the instance restarted.', hint: 'Generate again; the prompt is kept.' }] }
          : err);
        return;
      }
      if (job.state === 'running') { poller = setTimeout(poll, 2000); return; }
      const inside = panel.contains(document.activeElement);
      stop();
      if (job.state === 'done') {
        media[job.media.id] = job.media;
        results = [{ media: job.media, provider_name: job.provider_name + (job.skill ? ' · $' + job.skill : '') }, ...results.filter((r) => r.media.id !== job.media.id)].slice(0, 4);
        saveResults();
        draw();
        say('Image ready.');
        if (document.hidden && !document.title.startsWith('Image ready')) document.title = 'Image ready · ' + document.title;
        if (inside) { const k = panel.querySelector('[data-keep]'); if (k) k.focus(); }
      } else {
        draw();
        say('The image could not be generated.');
        showErrors(panel.querySelector('#gen-errors'), { errors: job.errors });
      }
    }

    document.addEventListener('visibilitychange', async () => {
      if (!document.hidden) {
        document.title = document.title.replace(/^Image ready · /, '');
        try { providers = await api('list-image-providers', {}); if (!panel.hidden && !running) draw(); } catch (_) { /* keep the old list */ }
      }
    });

    // A run started before a reload: show it again.
    const pending = sessionStorage.getItem(JOB);
    if (pending) {
      panel.hidden = false;
      opener.setAttribute('aria-expanded', 'true');
      api('get-image-job', { job_id: pending }).then((job) => {
        follow(job);
        if (job.state !== 'running') { clearTimeout(poller); poll(); }
      }, () => { sessionStorage.removeItem(JOB); draw(); showErrors(panel.querySelector('#gen-errors'), { errors: [{ code: 'image_run_lost', message: 'The run was lost, probably because the instance restarted.', hint: 'Generate again.' }] }); });
    } else if (results.length) {
      // Results from before a reload stay offered until discarded.
    }

    return { open, redraw: () => { if (!panel.hidden) draw(); } };
  })();

  renderSharedMedia();
  render();
});
