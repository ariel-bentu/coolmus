// Choosing which pages to update from a newer copy of a OneNote notebook.

import { t } from './i18n.js';
import { el, bdi, modal } from './ui.js';

/** Pages edited in OneNote at or after `since` (ms), latest first. */
export const editedSince = (pages, since) => pages.filter((p) => p.edited >= since).sort((a, b) => b.edited - a.edited);

/** Ticked to begin with: all but pages that would lose edits made in Coolmus. */
export const startsTicked = (page) => page.status !== 'editedHere';

/** Keeps a date in one piece next to Latin text ("OneNote:") in a Hebrew line. */
const isolated = (text) => `\u2068${text}\u2069`;

/** `ms` as a datetime-local input's value: local time, to the minute. */
export function inputTime(ms) {
  const d = new Date(ms);
  return new Date(ms - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
}

/**
 * Asks which pages of a preview to update; `when` formats a time. Resolves
 * with the chosen pages, or null if cancelled.
 */
export function chooseUpdates(preview, when) {
  return modal((d, done) => {
    const ticked = new Map(preview.pages.map((p) => [p, startsTicked(p)]));
    let shown = [];
    const since = el('input', { type: 'datetime-local', value: preview.since ? inputTime(preview.since) : null });
    const all = el('input', { type: 'checkbox' });
    const list = el('div', { class: 'updateList' });
    const chosen = () => shown.filter((p) => ticked.get(p));
    const go = el('button', { class: 'primary', onclick: () => done(chosen()) });

    const count = () => {
      const n = chosen().length;
      go.textContent = t('updateButton', n);
      go.disabled = !n;
      all.checked = n > 0 && n === shown.length;
      all.indeterminate = n > 0 && n < shown.length;
      all.disabled = !shown.length;
    };
    const row = (p) => {
      const box = el('input', { type: 'checkbox', checked: ticked.get(p), onchange: () => { ticked.set(p, box.checked); count(); } });
      return el('label', {}, box, el('div', {},
        bdi(p.title),
        el('small', {}, bdi(p.folders.join(' / '))),
        el('small', { text: t('updateEdited', isolated(when(p.edited))) + (p.status === 'new' ? ' · ' + t('updateNew') : '') }),
        p.status === 'editedHere' && el('small', { class: 'warn', text: t('updateConflict', isolated(when(p.editedHere))) }),
      ));
    };
    const render = () => {
      // An emptied date shows everything.
      shown = editedSince(preview.pages, since.value ? new Date(since.value).getTime() : 0);
      list.replaceChildren(...(shown.length ? shown.map(row) : [el('p', { class: 'muted', text: t('updateNone') })]));
      count();
    };
    since.addEventListener('input', render);
    all.addEventListener('change', () => {
      for (const p of shown) ticked.set(p, all.checked);
      render();
    });
    render();
    d.append(
      el('h3', { text: t('updateTitle') }),
      el('label', {}, t('updateSince'), since),
      el('label', {}, all, t('updateAll')),
      list,
      el('p', { class: 'muted', text: t('updateHelp') }),
      el('div', { class: 'buttons' }, go, el('button', { text: t('cancel'), onclick: () => done(null) })),
    );
  });
}
