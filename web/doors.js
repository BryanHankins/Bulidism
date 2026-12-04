// Door leaves and swing in the property panel. The engine's Door.swing is {hinge, toward} or
// absent (not known): hinge "Start"/"End" is the jamb nearer the wall's start or end, toward
// "Left"/"Right"/"Both" the wall face it opens to, walking from the wall's start to its end.

/** What a new door gets: hung at the start jamb, opening to the left. */
export const DEFAULT_SWING = Object.freeze({ hinge: 'Start', toward: 'Left' });

export const LEAVES = [[1, 'single'], [2, 'pair'], [0, 'none (cased opening)']];
export const HINGES = [['Start', 'start jamb'], ['End', 'end jamb']];
export const TOWARD = [['', 'unknown (drawn closed)'], ['Left', 'left'], ['Right', 'right'], ['Both', 'both ways']];

/** Select values for a door kind: {leaves, hinge, toward} ('' toward when the swing is not known). */
export function doorFields(k) {
  const s = k.swing;
  return { leaves: k.leaves ?? 1, hinge: s ? s.hinge : 'Start', toward: s ? s.toward : '' };
}

/**
 * Applies one changed select ('leaves' | 'hinge' | 'toward') to a door kind, in place.
 * Choosing a hinge on a door with no known swing gives it the default direction.
 */
export function setDoorField(k, name, value) {
  if (name === 'leaves') {
    const n = Math.max(0, Math.min(2, Math.round(+value)));
    if (n === 1) delete k.leaves; else k.leaves = n;
  } else if (name === 'toward') {
    if (value === '') delete k.swing;
    else k.swing = { hinge: k.swing ? k.swing.hinge : DEFAULT_SWING.hinge, toward: value };
  } else if (name === 'hinge') {
    k.swing = { hinge: value, toward: k.swing ? k.swing.toward : DEFAULT_SWING.toward };
  }
  return k;
}

/** Hinge on the other jamb (keeps the direction); a door with no known swing gets the default. */
export function flipHinge(k) {
  const s = k.swing || DEFAULT_SWING;
  k.swing = { hinge: s.hinge === 'Start' ? 'End' : 'Start', toward: s.toward };
  return k;
}

/** Open to the other face (Both stays Both); a door with no known swing gets the default. */
export function flipSide(k) {
  const s = k.swing || DEFAULT_SWING;
  const other = { Left: 'Right', Right: 'Left', Both: 'Both' };
  k.swing = { hinge: s.hinge, toward: other[s.toward] };
  return k;
}
