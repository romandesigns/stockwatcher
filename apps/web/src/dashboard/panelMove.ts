import { type DashboardPanel, type PanelGroupId, type PanelOrder, PANEL_GROUPS, PANEL_LABEL, samePanelOrder } from "@stockwatcher/shared";
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, type Dispatch, type PointerEvent as ReactPointerEvent, type RefObject, type SetStateAction } from "react";

// Moving panels (owner, 2026-12-26): grab one by its header, drop it on another, and the two swap
// places. Pointer events and the Web Animations API, no library: a swap needs one hit test and no
// sorting, and the drag libraries bring their own sortable model, motion and markup.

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

export interface MoveTarget {
  id: DashboardPanel;
  group: PanelGroupId;
}

/** What a panel's header needs to offer moving it; null where the panels cannot move. */
export interface PanelMove {
  id: DashboardPanel;
  /** The other panels on screen, in reading order. */
  targets: readonly MoveTarget[];
  swap: (from: DashboardPanel, to: DashboardPanel) => void;
  /** Marks the panel the list points at (null: none). */
  aim: (to: DashboardPanel | null) => void;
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
 * change all look the same). A size belongs to the place, so in the wide layout the two swapped
 * panels also grow or shrink into theirs; the rest stand still. While they travel the slots' own
 * transitions are off (`data-swapping`): the slots do not move, only what is in them.
 */
export function useMovingOrder(order: PanelOrder, layoutRef: RefObject<HTMLDivElement | null>): { order: PanelOrder; focusAfter: (id: DashboardPanel) => void } {
  const [drawn, setDrawn] = useState(order);
  const before = useRef<Map<string, Place> | null>(null);
  const running = useRef<Animation[]>([]);
  const focus = useRef<string | null>(null);

  useLayoutEffect(() => {
    if (samePanelOrder(order, drawn)) return;
    const layout = layoutRef.current;
    if (layout) {
      before.current = new Map(openPanels(layout).map(([id, el]) => [id, { rect: el.getBoundingClientRect(), scroll: viewports(el).map((v) => v.scrollTop) }]));
      layout.dataset.swapping = "";
    }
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
    const moves = openPanels(layout).map(([id, el]) => ({ el, was: from.get(id), now: el.getBoundingClientRect() }));
    const started: Animation[] = [];
    for (const { el, was, now } of moves) {
      if (!was) continue;
      // Moving a node resets its scroll positions.
      viewports(el).forEach((v, i) => {
        if (was.scroll[i]) v.scrollTop = was.scroll[i];
      });
      const dx = was.rect.left - now.left;
      const dy = was.rect.top - now.top;
      const resized = wide && (Math.abs(was.rect.width - now.width) > 0.5 || Math.abs(was.rect.height - now.height) > 0.5);
      if (still || (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5 && !resized)) continue;
      const size = (r: DOMRect) => (resized ? { width: `${r.width}px`, height: `${r.height}px` } : {});
      started.push(el.animate([{ transform: `translate(${dx}px, ${dy}px)`, zIndex: 20, ...size(was.rect) }, { transform: "translate(0, 0)", zIndex: 20, ...size(now) }], SWAP_MOTION));
    }
    running.current = started;
    void Promise.allSettled(started.map((a) => a.finished)).then(() => {
      // A later swap took over: it clears the mark when it ends.
      if (running.current === started) delete layout.dataset.swapping;
    });
    if (focus.current) layout.querySelector<HTMLElement>(`[data-slot-panel="${focus.current}"] [data-panel-grip]`)?.focus({ preventScroll: true });
    focus.current = null;
  }, [drawn, layoutRef]);

  const focusAfter = useCallback((id: DashboardPanel) => {
    focus.current = id;
  }, []);
  return { order: drawn, focusAfter };
}

// ---- The drag ----------------------------------------------------------------------------------

export interface PanelDrag {
  /** The panel being dragged, and the one it would swap with now. */
  from: DashboardPanel | null;
  to: DashboardPanel | null;
  /** A slot's press: the start of a drag when it lands on that panel's header. */
  onPointerDown: (id: DashboardPanel, e: ReactPointerEvent<HTMLElement>) => void;
  /** The label that follows the pointer. */
  ghostRef: RefObject<HTMLDivElement | null>;
  aim: (to: DashboardPanel | null) => void;
  dragging: () => boolean;
}

/** The panel under a point that `from` can be dropped on. */
function targetAt(layout: HTMLElement, from: DashboardPanel, x: number, y: number): DashboardPanel | null {
  const slot = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-slot-panel]");
  if (!slot || !layout.contains(slot) || slot.dataset.show !== "open") return null;
  const id = slot.dataset.slotPanel as DashboardPanel;
  return id === from ? null : id;
}

/**
 * Dragging a panel by its header. Mouse and pen: past DRAG_START_PX. Touch: after a still hold of
 * HOLD_MS, so scrolling the page or a list never lifts one. Dropped anywhere but on another panel,
 * on Escape, when the window loses focus or when the panel itself goes away, nothing changes.
 */
export function usePanelDrag(layoutRef: RefObject<HTMLDivElement | null>, shown: readonly DashboardPanel[], onDrop: (from: DashboardPanel, to: DashboardPanel) => void, onPhase: (from: DashboardPanel, phase: "lifted" | "cancelled") => void): PanelDrag {
  const [from, setFrom] = useState<DashboardPanel | null>(null);
  const [to, setTo] = useState<DashboardPanel | null>(null);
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
      let over: DashboardPanel | null = null;
      let frame = 0;

      const follow = () => {
        const g = ghostRef.current;
        if (g) {
          // Beside the mouse, above the finger; kept inside the window.
          const x = touch ? at.x - g.offsetWidth / 2 : at.x + 14;
          const y = touch ? at.y - g.offsetHeight - 28 : at.y + 14;
          g.style.transform = `translate(${Math.max(8, Math.min(window.innerWidth - g.offsetWidth - 8, x))}px, ${Math.max(8, Math.min(window.innerHeight - g.offsetHeight - 8, y))}px)`;
        }
        const next = targetAt(layout, id, at.x, at.y);
        if (next !== over) {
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
        const target = active.current ? targetAt(layout, id, ev.clientX, ev.clientY) : null;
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
export const swapSentence = (from: DashboardPanel, to: DashboardPanel): string => `${PANEL_LABEL[from]} swapped with ${PANEL_LABEL[to]}`;
