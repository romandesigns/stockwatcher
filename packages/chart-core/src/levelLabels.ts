// The words printed on the chart for its levels and zones (owner, 2026-12-17: "keep consistency
// across the board in terms of the labels that are printed on the chart ... previous day close,
// it could be PDC"). One style for every level and zone tag: a short all-caps trader abbreviation
// with no spaces, so tags stay narrow on a phone and read alike. The full name goes only where
// there is room to explain it (the odds card's title, the Levels menu / sheet, which is the
// legend), always as "TAG · Full name", so nothing on the chart is cryptic once tapped.
//
// Every tag drawn by levels.ts, levelOdds.ts and autoZones.ts takes its text from here; nothing
// else spells a level's name. User drawings (drawings.ts: "Supply 1.20 – 1.30") keep their words
// on purpose: they are the user's own marks, and the words keep them apart from the auto zones.

export type LevelLabelId =
  | "pmHigh"
  | "pmLow"
  | "hod"
  | "lod"
  | "open"
  | "prevHigh"
  | "prevClose"
  | "round"
  | "orHigh"
  | "orLow"
  | "luldUp"
  | "luldDown"
  | "hvn"
  | "poc"
  | "demand"
  | "supply"
  | "shelf";

export interface LevelLabel {
  /** What the chart prints: all caps, no spaces. */
  tag: string;
  /** The plain name, for the card, the menu and screen readers. */
  name: string;
}

export const LEVEL_LABELS: Readonly<Record<LevelLabelId, LevelLabel>> = {
  pmHigh: { tag: "PMH", name: "Premarket high" },
  pmLow: { tag: "PML", name: "Premarket low" },
  hod: { tag: "HOD", name: "High of day" },
  lod: { tag: "LOD", name: "Low of day" },
  open: { tag: "OPEN", name: "Regular-session open" },
  prevHigh: { tag: "PDH", name: "Previous day high" },
  prevClose: { tag: "PDC", name: "Previous day close" },
  round: { tag: "RN", name: "Round number" },
  // The opening range draws an unlabelled box; ORH / ORL name its edges on the card.
  orHigh: { tag: "ORH", name: "Opening range high" },
  orLow: { tag: "ORL", name: "Opening range low" },
  // The triangle is the band's side; a separate ↑ / ↓ prefix means "pinned, off-screen".
  luldUp: { tag: "LULD▲", name: "LULD upper band" },
  luldDown: { tag: "LULD▼", name: "LULD lower band" },
  // The research's own name for a volume wall.
  hvn: { tag: "HVN", name: "High-volume node (volume wall)" },
  poc: { tag: "POC", name: "Point of control" },
  demand: { tag: "DZ", name: "Demand zone (auto)" },
  supply: { tag: "SZ", name: "Supply zone (auto)" },
  shelf: { tag: "SHELF", name: "Volume shelf" },
};

/** The suffix an auto zone's tag gets once price has come back into it ("DZ·T"). */
export const TESTED_SUFFIX = "·T";

/** "PDC · Previous day close": a tag with its meaning, where there is room. */
export const fullLevelLabel = (id: LevelLabelId): string => `${LEVEL_LABELS[id].tag} · ${LEVEL_LABELS[id].name}`;
