import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";

/** How far the pointer must move before a press on the header counts as a drag (a tap stays a tap). */
const DRAG_START_PX = 8;

export type DragOutState = "idle" | "inside" | "outside";

/** Whether a point (client CSS pixels) lies outside a viewport of `w` × `h`. */
export const outsideViewport = (x: number, y: number, w: number, h: number): boolean => x < 0 || y < 0 || x >= w || y >= h;

/**
 * Dragging a chart's header out of the window (owner, 2026-12-21): release it outside and the chart
 * opens in its own window about where it was dropped. Mouse and pen only: a finger cannot leave
 * the screen. Below DRAG_START_PX it is not a drag at all, so the header's tap and hold (the
 * ticker's search and copy) work as before; past it the pointer is captured, so the drag keeps
 * reporting outside the window (Chromium delivers a captured pointer's moves and its release there)
 * and the press never ends as a click on whatever is under it. A release inside the window does
 * nothing, as a header drag did before.
 */
export function useDragOut(onDrop: (screenX: number, screenY: number) => void): { state: DragOutState; onPointerDown: (e: ReactPointerEvent<HTMLElement>) => void } {
  const [state, setState] = useState<DragOutState>("idle");
  const cleanup = useRef<(() => void) | null>(null);
  useEffect(() => () => cleanup.current?.(), []);
  const drop = useRef(onDrop);
  useEffect(() => {
    drop.current = onDrop;
  }, [onDrop]);

  const onPointerDown = useCallback((e: ReactPointerEvent<HTMLElement>) => {
    if (e.button !== 0 || e.pointerType === "touch" || e.shiftKey) return;
    cleanup.current?.();
    const el = e.currentTarget;
    const id = e.pointerId;
    const x0 = e.clientX;
    const y0 = e.clientY;
    let active = false;
    const outside = (ev: PointerEvent) => outsideViewport(ev.clientX, ev.clientY, window.innerWidth, window.innerHeight);
    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      if (!active) {
        if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < DRAG_START_PX) return;
        active = true;
        try {
          el.setPointerCapture(id);
        } catch {
          // Already released (the button came up between events): the next event ends the drag.
        }
      }
      setState(outside(ev) ? "outside" : "inside");
    };
    const end = (ev: PointerEvent, cancelled: boolean) => {
      if (ev.pointerId !== id) return;
      const out = active && !cancelled && outside(ev);
      stop();
      if (out) drop.current(ev.screenX, ev.screenY);
    };
    const up = (ev: PointerEvent) => end(ev, false);
    const cancel = (ev: PointerEvent) => end(ev, true);
    const stop = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      cleanup.current = null;
      setState("idle");
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    cleanup.current = stop;
  }, []);

  return { state, onPointerDown };
}
