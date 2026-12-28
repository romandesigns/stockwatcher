import { Easing, withSpring } from "react-native-reanimated";

// The established spring (owner, 2026-12-28; the same numbers as Axonar's motion/transitions.ts).
// Everything in the phone app that moves uses one of these, by name: no inline spring numbers and no
// other curves. It lives here because the chart's sheets need it too; the app's motion/transitions.ts
// hands it on. Reduced motion: every caller sets the value at once, or only fades.

/** Anything that moves to a new place or size: it lands a little past and settles. */
export const uiSpring = { stiffness: 380, damping: 24, mass: 1 } as const;
/** The same speed with no overshoot, for travel that must not pass its end: a screen, a size closing to nothing. */
export const uiSpringFirm = { stiffness: 380, damping: 39, mass: 1, overshootClamping: true } as const;
/** A bottom sheet rising: the same speed, softly past its place and back (about 1.5 % of its height; uiSpring's 9 % would throw a tall sheet about). */
export const uiSpringSheet = { stiffness: 380, damping: 31, mass: 1 } as const;
/** Leaving: it has been read already, so it goes quickly and does not land. */
export const uiExit = { duration: 160, easing: Easing.in(Easing.cubic) };
/** A press going down, before uiSpring brings it back. */
export const uiPress = { duration: 80 };
/** Reduced motion's only movement: a short fade. */
export const reducedFade = { duration: 120 };

/** 0 to 1 opens on the spring; closing is firm, so a size never dips under zero. Starts the animation: assign it to a shared value. */
export function springOpen(open: boolean, reducedMotion: boolean): number {
  "worklet";
  const to = open ? 1 : 0;
  return reducedMotion ? to : withSpring(to, open ? uiSpring : uiSpringFirm);
}

/** To a new place or size, on the spring (`firm`: without passing it). */
export function springTo(to: number, reducedMotion: boolean, firm = false): number {
  "worklet";
  return reducedMotion ? to : withSpring(to, firm ? uiSpringFirm : uiSpring);
}

