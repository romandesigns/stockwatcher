// The values card's open/close rules (ValuesCard.tsx), kept free of the DOM so they can be tested.
//
// A hover card opens after the pointer rests on the ticker and must not outlive the hover.
// pointerleave alone was not enough: when the page scrolls under a resting pointer, or the
// pointer jumps (a fast flick, a window switch), the ticker never sees it leave, so the card
// stayed open and cards from several rows piled up (found in headless Edge, 2026-12-06). So
// while a hover card is open every pointer move decides (on the ticker or the card keeps it,
// anywhere else closes it) and a scroll closes it at once. A card opened by keyboard focus
// ignores the pointer and closes on blur.

export type Schedule = (fn: () => void, ms: number) => unknown;
export type Cancel = (handle: unknown) => void;

export interface HoverCard {
  /** The pointer entered the ticker. */
  enter(): void;
  /** The pointer left the ticker or the card. */
  leave(): void;
  /** Any pointer move while open: `inside` = over the ticker or the card. */
  move(inside: boolean): void;
  /** The page or a panel scrolled. */
  scroll(): void;
  /** Keyboard focus reached the row. */
  focus(): void;
  blur(): void;
  /** Closed from inside (Copy ticker, Open chart, Escape). */
  close(): void;
  readonly open: boolean;
  /** Whether a hover (not focus) opened it: only then do pointer moves and scrolls apply. */
  readonly byHover: boolean;
  dispose(): void;
}

export function createHoverCard(o: { set: (open: boolean) => void; openMs: number; closeMs: number; schedule?: Schedule; cancel?: Cancel }): HoverCard {
  const schedule: Schedule = o.schedule ?? ((fn, ms) => setTimeout(fn, ms));
  const cancel: Cancel = o.cancel ?? ((h) => clearTimeout(h as ReturnType<typeof setTimeout>));
  let open = false;
  let byHover = false;
  let timer: unknown = null;
  const clear = () => {
    if (timer !== null) cancel(timer);
    timer = null;
  };
  const apply = (next: boolean) => {
    clear();
    if (open !== next) {
      open = next;
      o.set(next);
    }
  };
  const later = (next: boolean, ms: number) => {
    clear();
    timer = schedule(() => {
      timer = null;
      apply(next);
    }, ms);
  };
  return {
    enter() {
      byHover = true;
      if (!open) later(true, o.openMs);
      else clear();
    },
    leave() {
      if (open || timer !== null) later(false, o.closeMs);
    },
    move(inside) {
      if (!byHover) return;
      if (inside) {
        // Back on the ticker or the card before it closed: keep it.
        if (open) clear();
      } else if (open && timer === null) later(false, o.closeMs);
      else if (!open) clear();
    },
    scroll() {
      if (byHover) apply(false);
    },
    focus() {
      byHover = false;
      apply(true);
    },
    blur() {
      if (!byHover) later(false, o.closeMs);
    },
    close() {
      apply(false);
    },
    get open() {
      return open;
    },
    get byHover() {
      return byHover;
    },
    dispose: clear,
  };
}
