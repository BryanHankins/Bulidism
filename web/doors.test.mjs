// node --test web/doors.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DEFAULT_SWING, doorFields, setDoorField, flipHinge, flipSide } from './doors.js';

test('fields of a door with and without a known swing', () => {
  assert.deepEqual(doorFields({ width: 0.9 }), { leaves: 1, hinge: 'Start', toward: '' });
  assert.deepEqual(doorFields({ leaves: 2, swing: { hinge: 'End', toward: 'Right' } }), { leaves: 2, hinge: 'End', toward: 'Right' });
});

test('leaves: 1 is the default and is not stored; clamped to 0..2', () => {
  const k = { leaves: 2 };
  assert.deepEqual(setDoorField(k, 'leaves', '1'), {});
  assert.deepEqual(setDoorField(k, 'leaves', '0'), { leaves: 0 });
  assert.deepEqual(setDoorField(k, 'leaves', '7'), { leaves: 2 });
});

test('direction: unknown removes the swing; setting it keeps the hinge', () => {
  const k = { swing: { hinge: 'End', toward: 'Left' } };
  assert.deepEqual(setDoorField(k, 'toward', 'Both').swing, { hinge: 'End', toward: 'Both' });
  assert.equal(setDoorField(k, 'toward', '').swing, undefined);
  // from unknown, a direction starts at the default hinge
  assert.deepEqual(setDoorField({}, 'toward', 'Right').swing, { hinge: 'Start', toward: 'Right' });
  // choosing a hinge on an unknown swing gives the default direction
  assert.deepEqual(setDoorField({}, 'hinge', 'End').swing, { hinge: 'End', toward: DEFAULT_SWING.toward });
});

test('flips', () => {
  assert.deepEqual(flipHinge({ swing: { hinge: 'Start', toward: 'Right' } }).swing, { hinge: 'End', toward: 'Right' });
  assert.deepEqual(flipSide({ swing: { hinge: 'End', toward: 'Left' } }).swing, { hinge: 'End', toward: 'Right' });
  assert.deepEqual(flipSide({ swing: { hinge: 'End', toward: 'Both' } }).swing, { hinge: 'End', toward: 'Both' });
  assert.deepEqual(flipHinge({}).swing, { hinge: 'End', toward: 'Left' });
  // the default is never mutated through a door
  assert.deepEqual(DEFAULT_SWING, { hinge: 'Start', toward: 'Left' });
});
