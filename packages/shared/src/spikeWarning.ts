// The "Spiking" warning on an alert (owner, 2026-11-27, after POM and UFG): the server's anti-spike
// guard (crates/server/src/alerts/spike.rs) found the alert price far above where the stock
// traded moments ago (+40 % over the last minute's low, +25 % outside the regular session or on a
// float under 1M, or 2x the 5-minute VWAP). It is a warning, never a hold (owner, 2026-11-28):
// with "Warn on sudden spikes" on (default) the alert is still sent everywhere it would be sent,
// marked with this label, so the owner sees it and is told to wait. It arrives as `spike: true` on
// a Runners row (the row's latest notice; a later normal notice clears it) and on a
// `runners.notice`. This module is the ONE place its words live on the clients; the server's
// `spike::LABEL` says the same as the last line of the push and notice body.
//
// Colour: the warning status tone, never the accent (it is a caution, not an invitation), with
// the two-tone `spike` mark, so it is never colour alone.

/** What a client draws for a spiking alert. */
export interface SpikeWarningView {
  /** "Spiking: likely near the top, wait for a pullback": the chip's text with room. */
  label: string;
  /** "Spiking": the chip's text in a tight layout. */
  short: string;
  /** The screen reader's and the tooltip's sentence. */
  aria: string;
}

const VIEW: SpikeWarningView = Object.freeze({
  label: "Spiking: likely near the top, wait for a pullback",
  short: "Spiking",
  aria: "Spiking: likely near the top, wait for a pullback. The alert price is far above where the stock traded a minute ago, so it likely fired near the top of a spike.",
});

/** The warning for a wire flag, or null: only an explicit `true` shows it. */
export function spikeWarningView(spike: unknown): SpikeWarningView | null {
  return spike === true ? VIEW : null;
}
