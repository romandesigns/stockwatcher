/** What Settings says about this phone's version, and what a tap on it does. Pure, for `bun test`. */
export interface UpdateLine {
  text: string;
  action: "check" | "restart" | null;
}

export interface UpdateFacts {
  /** A newer version is on the phone and runs after a restart. */
  ready: boolean;
  /** Looking for one, or fetching it. */
  busy: boolean;
  /** How the check asked for here ended: nothing newer, or it could not ask. */
  result: "newest" | "failed" | null;
  /** When the running version was made, already in words; null when unknown. */
  made: string | null;
}

export function updateLine({ ready, busy, result, made }: UpdateFacts): UpdateLine {
  if (ready) return { text: "New version ready", action: "restart" };
  if (busy) return { text: "Looking for a new version…", action: null };
  if (result === "failed") return { text: "Could not check. Tap to try again", action: "check" };
  const version = made ? `Version of ${made}` : "This version";
  // "Newest" only after asking: the phone cannot know it otherwise.
  return { text: result === "newest" ? `${version} · newest` : version, action: "check" };
}
