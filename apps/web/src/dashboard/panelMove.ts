import { type DashboardPanel, type PanelDrop, type PanelGroupId, type PanelOrder, PANEL_GROUP_LABEL, PANEL_GROUPS, PANEL_LABEL, samePanelOrder } from "@stockwatcher/shared";
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, type Dispatch, type PointerEvent as ReactPointerEvent, type RefObject, type SetStateAction } from "react";

// Moving panels (owner, 2026-12-26 and 2026-12-30): grab one by its header. Dropped on a panel of its
// own group the two swap places; dropped in the other group (the right column, the bottom row) it goes
// in beside the panel under the pointer and nothing leaves in return. Pointer events and the Web
// Animations API, no library: one hit test and no sorting, and the drag libraries bring their own
// sortable model, motion and markup.

/** How far a mouse or pen moves before a press on a header is a drag (as the chart headers, useDragOut). */
const DRAG_START_PX = 8;
/** A finger holds this long, still, before it lifts a panel: a swipe that starts on a header scrolls. */
const HOLD_MS = 300;
/** Near this much of the page's top or bottom edge, a drag scrolls it, this fast (px a second). */
const EDGE_PX = 56;
const EDGE_SPEED = 700;
/** The layout's own open/close motion (DashboardPanels' `duration-300 ease-out`), for the swap. */
const SWAP_MOTION = { duration: 300, easing: "cubic-bezier(0, 0, 0.2, 1)" } as const;

/** What a header may hold that is pressed or dragged itself: never the start of a panel drag. */
const CONTROLS = "button,a,input,textarea,label,canvas,[tabindex],[role=button],[role=slider],[role=switch],[role=tab],[role=radio]";

/** Within this much of its edge of the layout, a group with nothing in it can be dropped into (its strip, DashboardPanels). */
export const EMPTY_GROUP_PX = 112;

/** A drop into a group, always beside a panel when it has one. */
export type GroupDrop = Exclude<PanelDrop, { swap: string }>;

/** What a panel's header needs to offer moving it; null where the panels cannot move. */
export interface PanelMove {
  id: DashboardPanel;
  /** The end of the other group. */
  other: GroupDrop;
  /** The other panels on screen in its own group, in reading order. */
  targets: readonly DashboardPanel[];
  drop: (to: PanelDrop) => void;
  /** Marks where the list points (null: nowhere). */
  aim: (to: PanelDrop | null) => void;
  /** Whether a drag is under way (its header must not scroll the page under the finger). */
  dragging: () => boolean;
}
export const PanelMoveContext = createContext<PanelMove | null>(null);

// ---- Kept panel state --------------------------------------------------------------------------

/** One layout's panel state (filters, a picked view) that outlives a panel's move between the groups. */
export const PanelMemoryContext = createContext<Map<string, unknown> | null>(null);

/**
 * `useState` for a panel's own choices. A swap across the two groups mounts the panel anew (React
 * cannot move a component to another parent), so the value is also kept in the layout's memory and
 * read back from there. Outside a layout it is plain state.
 */
export function usePanelMemory<T>(key: string, initial: T): [T, Dispatch<SetStateAction<T>>] {
  const memory = useContext(PanelMemoryContext);
  const [value, setValue] = useState<T>(() => (memory?.has(key) ? (memory.get(key) as T) : initial));
  useEffect(() => {
    memory?.set(key, value);
  }, [memory, key, value]);
  return [value, setValue];
}

// ---- The swap's motion -------------------------------------------------------------------------

interface Place {
  rect: DOMRect;
  scroll: number[];
}
/** The layout's own tracks, px: they change when a group gets its first panel or loses its last. */
const tracksOf = (layout: HTMLElement) => {
  const { gridTemplateColumns, gridTemplateRows } = getComputedStyle(layout);
  return { gridTemplateColumns, gridTemplateRows };
};
const viewports = (el: Element) => [...el.querySelectorAll('[data-slot="scroll-area-viewport"]')];

function openPanels(layout: HTMLElement): [string, HTMLElement][] {
  return [...layout.querySelectorAll<HTMLElement>('[data-slot-panel][data-show="open"]')].flatMap((slot) => {
    const panel = slot.querySelector<HTMLElement>(":scope > [data-panel-body]");
    return panel ? [[slot.dataset.slotPanel ?? "", panel] as [string, HTMLElement]] : [];
  });
}

/**
 * The arrangement to draw: `order`, one commit late, so every panel's place is measured before it
 * moves and each then travels from where it was (a drop, the move list, a reset and another device's
 * change all look the same). In the wide layout they also grow or shrink into their new size. While they travel the slots' own
 * transitions are off (`data-swapping`): the slots do not move, only what is in them.
 */
export function useMovingOrder(order: PanelOrder, layoutRef: RefObject<HTMLDivElement | null>): { order: PanelOrder; focusAfter: (id: DashboardPanel) => void; along: (change: () => void) => void } {
  const [drawn, setDrawn] = useState(order);
  const before = useRef<{ places: Map<string, Place>; tracks: ReturnType<typeof tracksOf> } | null>(null);
  const running = useRef<Animation[]>([]);
  const focus = useRef<string | null>(null);
  const change = useRef<(() => void) | null>(null);

  useLayoutEffect(() => {
    if (samePanelOrder(order, drawn)) return;
    const layout = layoutRef.current;
    if (layout) {
      before.current = {
        places: new Map(openPanels(layout).map(([id, el]) => [id, { rect: el.getBoundingClientRect(), scroll: viewports(el).map((v) => v.scrollTop) }])),
        tracks: tracksOf(layout),
      };
      layout.dataset.swapping = "";
    }
    change.current?.();
    change.current = null;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the DOM must be measured between the two arrangements; both commits land before the paint
    setDrawn(order);
  }, [order, drawn, layoutRef]);

  useLayoutEffect(() => {
    const layout = layoutRef.current;
    const from = before.current;
    before.current = null;
    if (!layout || !from) return;
    for (const a of running.current) a.cancel();
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    // Stacked, a panel brings its own height along; side by side, it takes its new place's size.
    const wide = getComputedStyle(layout).display === "grid";
    const started: Animation[] = [];
    // A group opening or closing moves the tracks themselves. Sizes are measured with them where they
    // will end; then they travel with the panels, in the same motion, instead of by the layout's own
    // transition, which would hold every measurement at its first frame.
    layout.style.transitionProperty = "none";
    const tracks = tracksOf(layout);
    const last = new Map(openPanels(layout).map(([id, el]) => [id, el.getBoundingClientRect()]));
    if (wide && !still && (tracks.gridTemplateColumns !== from.tracks.gridTemplateColumns || tracks.gridTemplateRows !== from.tracks.gridTemplateRows)) started.push(layout.animate([from.tracks, tracks], SWAP_MOTION));
    const moves = openPanels(layout).map(([id, el]) => ({ el, was: from.places.get(id), now: el.getBoundingClientRect(), end: last.get(id) ?? el.getBoundingClientRect() }));
    for (const { el, was, now, end } of moves) {
      if (!was) continue;
      // Moving a node resets its scroll positions.
      viewports(el).forEach((v, i) => {
        if (was.scroll[i]) v.scrollTop = was.scroll[i];
      });
      const dx = was.rect.left - now.left;
      const dy = was.rect.top - now.top;
      const resized = wide && (Math.abs(was.rect.width - end.width) > 0.5 || Math.abs(was.rect.height - end.height) > 0.5 || Math.abs(now.width - end.width) > 0.5 || Math.abs(now.height - end.height) > 0.5);
      if (still || (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5 && !resized)) continue;
      const size = (r: DOMRect) => (resized ? { width: `${r.width}px`, height: `${r.height}px` } : {});
      started.push(el.animate([{ transform: `translate(${dx}px, ${dy}px)`, zIndex: 20, ...size(was.rect) }, { transform: "translate(0, 0)", zIndex: 20, ...size(end) }], SWAP_MOTION));
    }
    running.current = started;
    void Promise.allSettled(started.map((a) => a.finished)).then(() => {
      // A later swap took over: it clears the mark when it ends.
      if (running.current !== started) return;
      delete layout.dataset.swapping;
      layout.style.transitionProperty = "";
    });
    if (focus.current) layout.querySelector<HTMLElement>(`[data-slot-panel="${focus.current}"] [data-panel-grip]`)?.focus({ preventScroll: true });
    focus.current = null;
  }, [drawn, layoutRef]);

  const focusAfter = useCallback((id: DashboardPanel) => {
    focus.current = id;
  }, []);
  /** Something else that must change with the next arrangement, after the panels were measured in this one (their sizes). */
  const along = useCallback((fn: () => void) => {
    change.current = fn;
  }, []);
  return { order: drawn, focusAfter, along };
}

// ---- The drag ----------------------------------------------------------------------------------

export interface PanelDrag {
  /** The panel being dragged, and where a drop would put it now. */
  from: DashboardPanel | null;
  to: PanelDrop | null;
  /** A slot's press: the start of a drag when it lands on that panel's header. */
  onPointerDown: (id: DashboardPanel, e: ReactPointerEvent<HTMLElement>) => void;
  /** The label that follows the pointer. */
  ghostRef: RefObject<HTMLDivElement | null>;
  aim: (to: PanelDrop | null) => void;
  dragging: () => boolean;
}

const groupOf = (el: Element) => el.closest<HTMLElement>("[data-panel-group]")?.dataset.panelGroup as PanelGroupId | undefined;
const idOf = (slot: HTMLElement) => slot.dataset.slotPanel as DashboardPanel;
const openSlots = (layout: HTMLElement, group: PanelGroupId) => [...layout.querySelectorAll<HTMLElement>(`[data-panel-group="${group}"] [data-slot-panel][data-show="open"]`)];

/** Beside `slot`: before the panel after it when there is one, so one gap is one drop. */
export function besides(ids: readonly DashboardPanel[], id: DashboardPanel, after: boolean): Pick<GroupDrop, "anchor" | "after"> {
  const next = after ? ids[ids.indexOf(id) + 1] : id;
  return next === undefined ? { anchor: id, after: true } : { anchor: next, after: false };
}

/** Where dropping `from` at a point would put it. */
function dropAt(layout: HTMLElement, from: DashboardPanel, x: number, y: number): PanelDrop | null {
  const home = layout.querySelector(`[data-slot-panel="${from}"]`);
  const own = home && groupOf(home);
  const hit = document.elementFromPoint(x, y);
  if (!own || !hit || !layout.contains(hit)) return null;
  const wide = getComputedStyle(layout).display === "grid";
  const group = groupOf(hit);
  if (!group) {
    // The other group is empty, so it has no room of its own to point at: its edge of the layout stands in.
    const empty: PanelGroupId = own === "side" ? "bottom" : "side";
    const r = layout.getBoundingClientRect();
    const near = empty === "side" ? r.right - x : r.bottom - y;
    return wide && near < EMPTY_GROUP_PX && openSlots(layout, empty).length === 0 ? { group: empty } : null;
  }
  const slots = openSlots(layout, group);
  // In the gap between two panels it is still the nearest one's.
  const gap = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    return Math.hypot(Math.max(r.left - x, 0, x - r.right), Math.max(r.top - y, 0, y - r.bottom));
  };
  const slot = slots.reduce<HTMLElement | null>((best, el) => (!best || gap(el) < gap(best) ? el : best), null);
  if (!slot) return null;
  if (group === own) return idOf(slot) === from ? null : { swap: idOf(slot) };
  const r = slot.getBoundingClientRect();
  // The column stacks and the row runs across; stacked, they are two to a row where they fit.
  const across = wide ? group === "bottom" : r.width < layout.clientWidth * 0.75;
  const after = across ? x > r.left + r.width / 2 : y > r.top + r.height / 2;
  return { group, ...besides(slots.map(idOf), idOf(slot), after) };
}
const sameDrop = (a: PanelDrop | null, b: PanelDrop | null) => JSON.stringify(a) === JSON.stringify(b);

/**
 * Dragging a panel by its header. Mouse and pen: past DRAG_START_PX. Touch: after a still hold of
 * HOLD_MS, so scrolling the page or a list never lifts one. Dropped where no panel can go,
 * on Escape, when the window loses focus or when the panel itself goes away, nothing changes.
 */
export function usePanelDrag(layoutRef: RefObject<HTMLDivElement | null>, shown: readonly DashboardPanel[], onDrop: (from: DashboardPanel, to: PanelDrop) => void, onPhase: (from: DashboardPanel, phase: "lifted" | "cancelled") => void): PanelDrag {
  const [from, setFrom] = useState<DashboardPanel | null>(null);
  const [to, setTo] = useState<PanelDrop | null>(null);
  const ghostRef = useRef<HTMLDivElement>(null);
  const cancel = useRef<(() => void) | null>(null);
  const active = useRef(false);
  const latest = useRef({ onDrop, onPhase });
  useEffect(() => {
    latest.current = { onDrop, onPhase };
  }, [onDrop, onPhase]);
  useEffect(() => () => cancel.current?.(), []);
  useEffect(() => {
    if (from && !shown.includes(from)) cancel.current?.();
  }, [from, shown]);

  const onPointerDown = useCallback(
    (id: DashboardPanel, e: ReactPointerEvent<HTMLElement>) => {
      const layout = layoutRef.current;
      const press = e.target as Element;
      const header = press.closest("[data-panel-header]");
      if (!layout || !header || e.button !== 0 || !e.isPrimary || e.ctrlKey) return;
      const control = press.closest(CONTROLS);
      if (control && header.contains(control) && !control.matches("[data-panel-grip]")) return;
      cancel.current?.();
      const pointer = e.pointerId;
      const touch = e.pointerType === "touch";
      const slot = e.currentTarget;
      const scroller = layout.closest('[data-slot="scroll-area-viewport"]');
      const start = { x: e.clientX, y: e.clientY };
      let at = start;
      let over: PanelDrop | null = null;
      let frame = 0;

      const follow = () => {
        const g = ghostRef.current;
        if (g) {
          // Beside the mouse, above the finger; kept inside the window.
          const x = touch ? at.x - g.offsetWidth / 2 : at.x + 14;
          const y = touch ? at.y - g.offsetHeight - 28 : at.y + 14;
          g.style.transform = `translate(${Math.max(8, Math.min(window.innerWidth - g.offsetWidth - 8, x))}px, ${Math.max(8, Math.min(window.innerHeight - g.offsetHeight - 8, y))}px)`;
        }
        const next = dropAt(layout, id, at.x, at.y);
        if (!sameDrop(next, over)) {
          over = next;
          setTo(next);
        }
      };
      // One loop while dragging: it also scrolls the page when the pointer rests near its edge.
      let last = 0;
      const tick = (now: number) => {
        const step = last ? (EDGE_SPEED * Math.min(50, now - last)) / 1000 : 0;
        last = now;
        if (scroller) {
          const r = scroller.getBoundingClientRect();
          if (at.y < r.top + EDGE_PX) scroller.scrollTop -= step;
          else if (at.y > r.bottom - EDGE_PX) scroller.scrollTop += step;
        }
        follow();
        frame = requestAnimationFrame(tick);
      };
      const lift = () => {
        active.current = true;
        try {
          slot.setPointerCapture(pointer);
        } catch {
          // Already released: the next event ends the drag.
        }
        setFrom(id);
        latest.current.onPhase(id, "lifted");
        frame = requestAnimationFrame(tick);
      };
      const hold = touch ? setTimeout(lift, HOLD_MS) : undefined;
      const stop = (released: boolean) => {
        clearTimeout(hold);
        cancelAnimationFrame(frame);
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", abort);
        window.removeEventListener("blur", abort);
        window.removeEventListener("keydown", key, true);
        window.removeEventListener("contextmenu", menu, true);
        cancel.current = null;
        if (!active.current) return false;
        active.current = false;
        setFrom(null);
        setTo(null);
        swallowClick(released);
        return true;
      };
      const abort = (ev?: Event) => {
        if (ev instanceof PointerEvent && ev.pointerId !== pointer) return;
        if (stop(ev?.type === "pointerup" || ev?.type === "pointercancel")) latest.current.onPhase(id, "cancelled");
      };
      const move = (ev: PointerEvent) => {
        if (ev.pointerId !== pointer) return;
        at = { x: ev.clientX, y: ev.clientY };
        if (active.current || Math.hypot(at.x - start.x, at.y - start.y) < DRAG_START_PX) return;
        if (touch) stop(false);
        else lift();
      };
      const up = (ev: PointerEvent) => {
        if (ev.pointerId !== pointer) return;
        const target = active.current ? dropAt(layout, id, ev.clientX, ev.clientY) : null;
        if (!target) return abort(ev);
        stop(true);
        latest.current.onDrop(id, target);
      };
      const key = (ev: KeyboardEvent) => {
        if (ev.key !== "Escape" || !active.current) return;
        // This Escape is the drag's: it must not also close or clear something else.
        ev.preventDefault();
        ev.stopImmediatePropagation();
        abort();
      };
      // A long press opens the browser's menu on Android, which would end the hold.
      const menu = (ev: Event) => {
        if (touch) ev.preventDefault();
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", abort);
      window.addEventListener("blur", abort);
      window.addEventListener("keydown", key, true);
      window.addEventListener("contextmenu", menu, true);
      cancel.current = abort;
    },
    [layoutRef],
  );
  const dragging = useCallback(() => active.current, []);
  return { from, to, onPointerDown, ghostRef, aim: setTo, dragging };
}

/** The release that ends a drag must not also press what is under it (the grip opens the move list). */
function swallowClick(released: boolean): void {
  const block = (e: Event) => {
    e.preventDefault();
    e.stopPropagation();
  };
  const done = () => {
    window.removeEventListener("pointerup", later, true);
    window.removeEventListener("pointercancel", later, true);
    window.removeEventListener("pointerdown", done, true);
    window.removeEventListener("click", block, true);
  };
  const later = () => setTimeout(done, 0);
  window.addEventListener("click", block, true);
  // The click follows the release at once. After Escape the button is still down: wait for it, or
  // for the next press if the release never comes.
  if (released) {
    later();
    return;
  }
  window.addEventListener("pointerup", later, true);
  window.addEventListener("pointercancel", later, true);
  window.addEventListener("pointerdown", done, true);
}

/** Where a panel sits, for the announcement: "right column, 2 of 3". */
export function placeOf(id: DashboardPanel, shown: Readonly<Record<PanelGroupId, readonly DashboardPanel[]>>): string {
  const g = PANEL_GROUPS.find((x) => shown[x].includes(id));
  return g ? `${g === "side" ? "right column" : "bottom row"}, ${shown[g].indexOf(id) + 1} of ${shown[g].length}` : "";
}
const groupName = (g: PanelGroupId) => PANEL_GROUP_LABEL[g].toLowerCase();
/** What a drop does, after the panel's name: beside the pointer ("swap with Runners"). */
export const dropWords = (to: PanelDrop): string => ("swap" in to ? `swap with ${PANEL_LABEL[to.swap as DashboardPanel]}` : `to the ${groupName(to.group)}`);
/** And once done, for the announcement. */
export const dropSentence = (id: DashboardPanel, to: PanelDrop): string => ("swap" in to ? `${PANEL_LABEL[id]} swapped with ${PANEL_LABEL[to.swap as DashboardPanel]}` : `${PANEL_LABEL[id]} moved`);
