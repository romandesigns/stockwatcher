import { DEFAULT_CHART_THEME, LIGHT_CHART_THEME, type ChartTheme, type Size } from "@stockwatcher/chart-core";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { readChartTheme } from "./theme.ts";

export type Paint = (ctx: CanvasRenderingContext2D, size: Size) => void;

/**
 * A DPR-aware canvas that fills its container. It paints once per animation
 * frame and only when something changed: a new `paint` function (memoize it
 * on your data), a resize, a devicePixelRatio change (zoom, moving between
 * monitors) or web fonts finishing loading. No continuous loop.
 */
export function useCanvas(paint: Paint) {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const [dpr, setDpr] = useState(() => (typeof window === "undefined" ? 1 : window.devicePixelRatio || 1));
  const paintRef = useRef(paint);
  const frame = useRef(0);
  const sizeRef = useRef(size);
  const dprRef = useRef(dpr);

  useLayoutEffect(() => {
    paintRef.current = paint;
    sizeRef.current = size;
    dprRef.current = dpr;
  });

  const schedule = useCallback(() => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      const canvas = canvasRef.current;
      const ctx = canvas?.getContext("2d");
      const { width, height } = sizeRef.current;
      if (!canvas || !ctx || width <= 0 || height <= 0) return;
      const ratio = dprRef.current;
      const w = Math.round(width * ratio);
      const h = Math.round(height * ratio);
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      ctx.clearRect(0, 0, width, height);
      paintRef.current(ctx, { width, height });
    });
  }, []);

  // Reset the handle too: StrictMode runs this cleanup and then re-mounts,
  // and a stale non-zero handle made schedule() think a frame was pending,
  // so the canvas never painted again in dev.
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
    },
    [],
  );

  useLayoutEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const measure = () => {
      const r = el.getBoundingClientRect();
      setSize((s) => (s.width === r.width && s.height === r.height ? s : { width: r.width, height: r.height }));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    // A resolution query only matches the current DPR, so re-arm on change.
    const mq = matchMedia(`(resolution: ${dpr}dppx)`);
    const onChange = () => setDpr(window.devicePixelRatio || 1);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, [dpr]);

  useEffect(() => {
    let alive = true;
    document.fonts?.ready.then(() => alive && schedule());
    return () => {
      alive = false;
    };
  }, [schedule]);

  useEffect(schedule, [paint, size, dpr, schedule]);

  return { containerRef, canvasRef, size };
}

/** The theme a document draws: `--chart-*` overrides on <html> over the base of its `data-theme` (light or dark). */
function documentChartTheme(): ChartTheme {
  if (typeof document === "undefined") return DEFAULT_CHART_THEME;
  const root = document.documentElement;
  return readChartTheme(root, root.dataset.theme === "light" ? LIGHT_CHART_THEME : DEFAULT_CHART_THEME);
}

/**
 * The chart theme from `--chart-*` CSS variables on <html>, over the light or dark base its
 * `data-theme` names (owner, 2026-12-06: light mode), re-read when the app switches theme (the
 * attribute) or the OS colour scheme changes.
 */
export function useChartTheme(override?: ChartTheme): ChartTheme {
  const [theme, setTheme] = useState<ChartTheme>(() => override ?? documentChartTheme());
  useEffect(() => {
    if (override) {
      setTheme(override);
      return;
    }
    const read = () => setTheme(documentChartTheme());
    read();
    const mq = matchMedia("(prefers-color-scheme: dark)");
    mq.addEventListener("change", read);
    const mo = typeof MutationObserver === "function" ? new MutationObserver(read) : null;
    mo?.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => {
      mq.removeEventListener("change", read);
      mo?.disconnect();
    };
  }, [override]);
  return theme;
}
