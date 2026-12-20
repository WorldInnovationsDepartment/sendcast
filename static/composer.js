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
  const state = { postId: null, selected: [], text: '', media: [], own: {}, options: {}, comments: {} };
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
      if (t.comment) state.comments[t.account_id] = t.comment.text;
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
    if (c.comments) box.append(commentBox(acc, c.comments));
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

  // ---- comments under the published post
  const commentLocked = (acc) => { const t = existing[acc]; return !!(t && t.comment && ['posted', 'posting'].includes(t.comment.state)); };

  function commentBox(acc, rules) {
    const a = accounts[acc];
    const text = state.comments[acc];
    const locked = commentLocked(acc);
    const ta = el('textarea', { rows: 2, 'data-comment-text': acc, disabled: locked || null, placeholder: 'Posted under the post once it is published',
      'aria-label': `Comment under the post for ${a.name}`, oninput: (e) => { state.comments[acc] = e.target.value; validateSoon(); } });
    ta.value = text || '';
    const links = el('div', { class: 'row', 'data-comment-links': acc });
    if (!locked) {
      for (const other of state.selected.filter((o) => o !== acc)) {
        const o = accounts[other];
        links.append(el('button', { type: 'button', class: 'secondary small', 'data-link-to': other,
          title: 'Becomes the address of this post on ' + o.name + ' once it is published',
          onclick: () => insertLink(acc, other) }, 'Insert link to ' + o.name));
      }
    }
    const t = existing[acc];
    const cm = t && t.comment;
    const status = cm ? el('p', { class: 'state small muted', 'data-comment-state': cm.state }, 'Comment:',
      el('span', { class: 'badge ' + cm.state }, cm.state.replace(/_/g, ' ')),
      cm.reason ? el('span', {}, cm.reason) : null,
      cm.url ? el('a', { href: cm.url, rel: 'noopener', target: '_blank' }, 'posted comment') : null,
      ['failed', 'needs_attention'].includes(cm.state) ? el('button', { type: 'button', class: 'secondary', 'data-retry-comment': t.id, onclick: async () => {
        try { await api('retry-comment', { target_id: t.id }); flash('Comment retrying'); setTimeout(() => location.reload(), 600); } catch (err) { flash(problems(err)[0].message, true); }
      } }, 'Retry comment') : null) : null;
    // The field is built when the section is first opened, so a card without a comment stays as it was.
    const box = el('details', { class: 'comment', 'data-comment': acc, open: text || cm ? true : null },
      el('summary', {}, 'Comment under the post', el('span', { class: 'muted small' }, ` (up to ${rules.max})`)));
    const fill = () => {
      if (box.querySelector('[data-comment-text]')) return;
      box.append(ta, el('div', { class: 'counter', 'data-comment-counter': acc }), links,
        el('div', { class: 'warnings small', 'data-comment-warnings': acc }), el('div', { class: 'errors', 'data-comment-errors': acc }), status || '');
      applyReport(lastReport);
    };
    if (box.open) fill();
    else box.addEventListener('toggle', () => { if (box.open) fill(); }, { once: true });
    return box;
  }

  function insertLink(acc, other) {
    const snippet = '{link:' + other + '}';
    const ta = targetsBox.querySelector(`textarea[data-comment-text="${CSS.escape(acc)}"]`);
    const cur = state.comments[acc] || '';
    const at = ta && document.activeElement === ta ? ta.selectionStart : cur.length;
    const before = cur.slice(0, at);
    const sep = before && !/\s$/.test(before) ? ' ' : '';
    state.comments[acc] = before + sep + snippet + cur.slice(at);
    if (ta) { ta.value = state.comments[acc]; ta.focus(); }
    validateSoon();
  }

  // The comment as it will read: each link shown as the account it points to.
  function commentPreview(text) {
    const parts = [];
    let last = 0;
    for (const m of text.matchAll(/\{link:([A-Za-z0-9_-]+)\}/g)) {
      parts.push(text.slice(last, m.index));
      const a = accounts[m[1]] || Object.values(accounts).find((x) => x.connector === m[1] && state.selected.includes(x.id));
      parts.push(el('span', { class: 'badge link' }, '→ ' + (a ? a.name : m[1]) + ' link'));
      last = m.index + m[0].length;
    }
    parts.push(text.slice(last));
    return parts;
  }

  function renderPreviews() {
    for (const acc of state.selected) {
      const box = targetsBox.querySelector(`[data-preview="${CSS.escape(acc)}"]`);
      if (!box) continue;
      const parts = state.own[acc] || [{ text: state.text, media: state.media }];
      box.replaceChildren(el('div', { class: 'muted small' }, 'Preview'), ...parts.map((p) => el('div', { class: 'post' },
        p.text || el('span', { class: 'muted' }, '(no text)'),
        p.media.length ? el('div', { class: 'muted small' }, p.media.length + ' attached') : null)));
      const ct = (state.comments[acc] || '').trim();
      if (ct && connectors[accounts[acc].connector] && connectors[accounts[acc].connector].comments) {
        box.append(el('div', { class: 'post reply', 'data-comment-preview': acc }, el('span', { class: 'muted small' }, '↳ '), ...commentPreview(ct)));
      }
    }
  }

  function render() {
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
      const ct = state.comments[acc];
      if (ct && (ct.trim() || !commentLocked(acc)) && connectors[accounts[acc].connector].comments) t.comment = { text: ct };
      if (t.parts || t.options || t.comment) body.targets.push(t);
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
      const isComment = (p) => (p.path || '').startsWith(`targets[${acc}].comment`);
      const probs = t ? t.problems : [];
      const warns = (t && t.warnings) || [];
      showErrors(box.querySelector('[data-errors]'), { errors: probs.filter((p) => !isComment(p)) });
      showErrors(box.querySelector('[data-warnings]'), { errors: warns.filter((p) => !isComment(p)) });
      const cc = box.querySelector('[data-comment-counter]');
      if (cc) {
        const count = t && t.comment_count;
        cc.textContent = count ? `${count.length} / ${count.limit}` : '';
        cc.classList.toggle('over', !!(count && count.length > count.limit));
        showErrors(box.querySelector('[data-comment-errors]'), { errors: probs.filter(isComment) });
        showErrors(box.querySelector('[data-comment-warnings]'), { errors: warns.filter(isComment) });
      }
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
    box.replaceChildren(...inserts.flatMap((s) => {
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

  // Keyboard commands: each presses its own button, so a key does exactly what a click does.
  const press = (id) => () => document.getElementById(id).click();
  const here = () => document.body.dataset.page === 'compose';
  window.sendcast.command({ id: 'schedule', name: 'Schedule', group: 'Write', keys: 'mod+Enter', inFields: true, when: here, run: press('schedule') });
  window.sendcast.command({ id: 'save-draft', name: 'Save draft', group: 'Write', keys: 'mod+s', inFields: true, when: here, run: press('save-draft') });
  window.sendcast.command({ id: 'publish-now', name: 'Publish now', group: 'Write', when: here, run: press('publish-now'),
    confirm: () => {
      const n = state.selected.length;
      return 'Publish to ' + n + ' account' + (n === 1 ? '' : 's') + ' now? Publishing cannot be undone.';
    } });

  if (state.postId) {
    document.querySelector('.actions').append(el('button', { type: 'button', class: 'danger', id: 'cancel-post', onclick: async () => {
      if (!confirm('Cancel every target of this post that has not started? Published items stay on the platforms.')) return;
      try { await api('cancel-post', { post_id: state.postId }); location.href = '/calendar'; } catch (err) { flash(problems(err)[0].message, true); }
    } }, 'Cancel post'));
  }

  renderSharedMedia();
  render();
});
