import type { RunnersNotifyKinds } from "@stockwatcher/shared";

// The phone's push opt-ins as data (pure, so bun tests it without storage or mocks); the store
// and the reasons behind each default are in runnersPush.ts.

export interface RunnersPushPrefs {
  pushNew: boolean;
  pushBreakout: boolean;
  pushBurst: boolean;
  pushRunning: boolean;
  pushRun: boolean;
  pushFast: boolean;
  pushShelf: boolean;
  pushFollowUp: boolean;
  pushRossCrossing: boolean;
  pushSignalsCrossing: boolean;
  pushRossTrigger: boolean;
  pushSignalsTrigger: boolean;
  /**
   * The two "At trigger" switches were read after 2026-12-26, when the owner took those alerts off
   * the phone. A value saved before that is read as off, once; turning one on again sticks.
   */
  triggerChoice: boolean;
  pushHalt: boolean;
  pushPullback: boolean;
  /** Exchange halts / resumptions of a covered stock (plan "halt sounds", 2026-11-16). */
  pushHalted: boolean;
  pushResumed: boolean;
  /** The N1 shadow detector (crates/server/src/n1_live, 2026-11-17): research measured beside production. */
  pushN1: boolean;
  /** Engine A T2-c4's F1u and HALT add-on (crates/server/src/c4_live, 2026-11-18). */
  pushF1u: boolean;
  /** The v2 x-gap-1 / x-ctx-1 (crates/server/src/gap_ctx, 2026-11-22). */
  pushXGap: boolean;
  pushXCtx: boolean;
  pushHaltBull: boolean;
  /** Research v2's x-halt-1, resumed up after a halt (crates/server/src/xhalt_live, 2026-11-22). */
  pushResumedUp: boolean;
  /** Research v2's x-float-1 "rotation ignition" (crates/server/src/xfloat_live, 2026-11-22). */
  pushXFloat: boolean;
  /** research v2 b-good-2's model picks (crates/server/src/bgood, 2026-11-22). */
  pushModelPick: boolean;
  /** The v2 rework-2 rw2-vwapr-1 / rw2-level-1 (crates/server/src/rw2_live, 2026-11-22). */
  pushVwapReclaim: boolean;
  pushLevelBreak: boolean;
}

export const RUNNERS_PUSH_DEFAULTS: RunnersPushPrefs = {
  pushNew: true,
  pushBreakout: false,
  pushBurst: true,
  pushRunning: true,
  pushRun: true,
  pushFast: true,
  pushShelf: true,
  pushFollowUp: true,
  pushRossCrossing: true,
  pushSignalsCrossing: true,
  pushRossTrigger: false,
  pushSignalsTrigger: false,
  triggerChoice: true,
  pushHalt: false,
  // "Pullback setting up": on, the owner asked for it (2026-10-25); the server's default too.
  pushPullback: true,
  // Exchange halts: on (the server's default too). Release 1 rings with the phone's default
  // sound; the picked sound needs release 2's APK (its halt channels).
  pushHalted: true,
  pushResumed: true,
  // N1: on since T2-c6 was confirmed (2026-11-17; the server's default too).
  pushN1: true,
  // T2-c4's add-ons: on (owner, 2026-11-18; the server's default too).
  pushF1u: true,
  pushXGap: true,
  pushXCtx: true,
  pushHaltBull: true,
  // Research v2's proven wins: on (owner, 2026-11-22; the server's default too).
  pushResumedUp: true,
  // Research v2 x-float-1: on (owner, 2026-11-22; the server's default too).
  pushXFloat: true,
  // research v2's proven wins go live (owner, 2026-11-22; the server's default too).
  pushModelPick: true,
  // The v2 rework-2 finalists: on (owner, 2026-11-22; the server's default too).
  pushVwapReclaim: true,
  pushLevelBreak: true,
};

/** The phone pref behind each shared switch (packages/shared `ALERT_SWITCH_SECTIONS`). */
export const PUSH_PREF_OF: Readonly<Record<keyof RunnersNotifyKinds, keyof RunnersPushPrefs>> = {
  new: "pushNew",
  breakout: "pushBreakout",
  burst: "pushBurst",
  running: "pushRunning",
  run: "pushRun",
  fast: "pushFast",
  shelf: "pushShelf",
  followUp: "pushFollowUp",
  rossCrossing: "pushRossCrossing",
  signalsCrossing: "pushSignalsCrossing",
  rossTrigger: "pushRossTrigger",
  signalsTrigger: "pushSignalsTrigger",
  halt: "pushHalt",
  pullback: "pushPullback",
  halted: "pushHalted",
  resumed: "pushResumed",
  n1: "pushN1",
  f1u: "pushF1u",
  haltBull: "pushHaltBull",
  resumedUp: "pushResumedUp",
  xFloat: "pushXFloat",
  xGap: "pushXGap",
  xCtx: "pushXCtx",
  modelPick: "pushModelPick",
  vwapReclaim: "pushVwapReclaim",
  levelBreak: "pushLevelBreak",
};

/**
 * A stored value as a full set of prefs: each switch saved before it existed (or unreadable)
 * takes its default, like the server's device record.
 */
export function readRunnersPush(v: unknown): RunnersPushPrefs {
  const o = v && typeof v === "object" ? (v as Record<string, unknown>) : {};
  const out = { ...RUNNERS_PUSH_DEFAULTS };
  for (const k of Object.keys(out) as (keyof RunnersPushPrefs)[]) if (typeof o[k] === "boolean") out[k] = o[k];
  if (o.triggerChoice !== true) Object.assign(out, { pushRossTrigger: false, pushSignalsTrigger: false, triggerChoice: true });
  return out;
}

/** What `push.register` carries for the opt-ins (the server's field names). */
export interface RunnersRegisterFields {
  runnersNew: boolean;
  runnersBreakout: boolean;
  runnersBurst: boolean;
  runnersRunning: boolean;
  runnersRun: boolean;
  runnersFast: boolean;
  runnersShelf: boolean;
  runnersFollowUp: boolean;
  rossCrossing: boolean;
  signalsCrossing: boolean;
  rossTrigger: boolean;
  signalsTrigger: boolean;
  triggerChoice: boolean;
  haltWatch: boolean;
  runnersPullback: boolean;
  halted: boolean;
  resumed: boolean;
  n1Shadow: boolean;
  f1u: boolean;
  haltBull: boolean;
  resumedUp: boolean;
  xFloat: boolean;
  xGap: boolean;
  xCtx: boolean;
  modelPick: boolean;
  vwapReclaim: boolean;
  levelBreak: boolean;
}

export function registerFieldsOf(p: RunnersPushPrefs): RunnersRegisterFields {
  return {
    runnersNew: p.pushNew,
    runnersBreakout: p.pushBreakout,
    runnersBurst: p.pushBurst,
    runnersRunning: p.pushRunning,
    runnersRun: p.pushRun,
    runnersFast: p.pushFast,
    runnersShelf: p.pushShelf,
    runnersFollowUp: p.pushFollowUp,
    rossCrossing: p.pushRossCrossing,
    signalsCrossing: p.pushSignalsCrossing,
    rossTrigger: p.pushRossTrigger,
    signalsTrigger: p.pushSignalsTrigger,
    triggerChoice: p.triggerChoice,
    haltWatch: p.pushHalt,
    runnersPullback: p.pushPullback,
    halted: p.pushHalted,
    resumed: p.pushResumed,
    n1Shadow: p.pushN1,
    f1u: p.pushF1u,
    haltBull: p.pushHaltBull,
    resumedUp: p.pushResumedUp,
    xFloat: p.pushXFloat,
    xGap: p.pushXGap,
    xCtx: p.pushXCtx,
    modelPick: p.pushModelPick,
    vwapReclaim: p.pushVwapReclaim,
    levelBreak: p.pushLevelBreak,
  };
}
