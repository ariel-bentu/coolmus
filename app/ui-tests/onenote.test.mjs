// Which pages an update from OneNote offers.

import test from 'node:test';
import assert from 'node:assert/strict';

globalThis.document ??= { getElementById: () => null, addEventListener() {} };
const { editedSince, inputTime, startsTicked } = await import('../ui/onenote.js');

test('pages edited since the date are listed, latest first', () => {
  const pages = [{ edited: 10 }, { edited: 30 }, { edited: 20 }];
  assert.deepEqual(editedSince(pages, 20).map((p) => p.edited), [30, 20]);
});

test('the date shown is never after the edit it stands for', () => {
  const ms = new Date(2026, 10, 20, 14, 32, 45).getTime();
  assert.equal(inputTime(ms), '2026-11-20T14:32');
  assert.ok(new Date(inputTime(ms)).getTime() <= ms);
});

test('pages also edited in Coolmus start unticked', () => {
  assert.deepEqual(['new', 'changed', 'editedHere'].map((status) => startsTicked({ status })), [true, true, false]);
});
