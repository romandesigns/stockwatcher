import { Icon } from "@stockwatcher/chart-web";
import { cn, Input, TOUCH_HIT } from "@stockwatcher/chart-web/ui";
import type { IconName } from "@stockwatcher/chart-core";
import { filterHelp, HELP_ITEMS, HELP_SECTIONS, helpItemsIn, type HelpItem, type HelpSection, type HelpTone } from "@stockwatcher/shared";
import { useDeferredValue, useMemo, useState } from "react";
import { useMediaQuery } from "../lib/useMediaQuery.ts";
import { NavToggle } from "../nav/NavToggle.tsx";
import { useHasRail } from "../nav/navRail.ts";
import { SettingsButton } from "../nav/settings.tsx";
import { HelpVisual } from "./HelpVisual.tsx";

// Help (owner, 2026-12-07): every visual item in the app, what it means, its colours and states,
// where it shows and what tapping or hovering it does. The words live in ONE registry shared with
// the phone (packages/shared help.ts); each item is drawn by the app's own renderer (HelpVisual),
// so the page cannot drift from the screens. It needs no server connection.
//
// Layout: light (regions on the page background; fills only on the sample tiles and controls), a
// search that filters as you type, and a jump-to index of the sections. Items sit in a grid that
// follows the page's own width (container queries): one column on a phone or the Fold's cover
// screen, two from 48rem, three from 80rem.

const TONE_TEXT: Record<HelpTone, string> = {
  good: "text-good",
  warning: "text-warning",
  danger: "text-critical",
  accent: "text-primary",
  neutral: "text-foreground",
};

export function HelpPage() {
  const hasRail = useHasRail();
  const [query, setQuery] = useState("");
  const q = useDeferredValue(query);
  const shown = useMemo(() => filterHelp(HELP_ITEMS, q), [q]);
  const reduced = useMediaQuery("(prefers-reduced-motion: reduce)");
  const sections = HELP_SECTIONS.map((s) => ({ s, items: helpItemsIn(shown, s.id) })).filter((x) => x.items.length > 0);
  const jump = (id: string) => document.getElementById(`help-${id}`)?.scrollIntoView({ behavior: reduced ? "auto" : "smooth", block: "start" });

  return (
    <div className="@container/help flex flex-col gap-4 p-3 text-foreground @3xl/help:px-6 @3xl/help:py-4">
      <header className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {hasRail && <NavToggle />}
        <h1 className="m-0 text-base font-semibold tracking-tight">Help</h1>
        <p className="m-0 text-xs text-muted-foreground">
          {HELP_ITEMS.length} items in {HELP_SECTIONS.length} sections
        </p>
        {!hasRail && (
          <div className="ml-auto">
            <SettingsButton />
          </div>
        )}
      </header>

      {/* Search stays at hand while reading: sticky on the page's own background, no fill or line. */}
      <div className="sticky top-0 z-10 -mx-3 bg-background px-3 py-1.5 @3xl/help:-mx-6 @3xl/help:px-6">
        <label className="relative block max-w-xl">
          <span className="sr-only">Search help</span>
          <span className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-text-faint [&_svg]:size-3.5" aria-hidden>
            <Icon name="search" />
          </span>
          <Input type="text" enterKeyHint="search" autoComplete="off" spellCheck={false} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search icons, colours, words…" className="h-9 pl-8 pr-9" aria-describedby="help-count" />
          {query && (
            <button
              type="button"
              aria-label="Clear search"
              onClick={() => setQuery("")}
              className={cn("absolute top-1/2 right-1 inline-grid size-7 -translate-y-1/2 place-items-center rounded-md text-muted-foreground outline-none hover:bg-bg-raised hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring [&_svg]:size-3", TOUCH_HIT)}
            >
              <Icon name="clear" />
            </button>
          )}
        </label>
        <p id="help-count" className="sr-only" aria-live="polite">
          {q ? `${shown.length} matching items` : ""}
        </p>
      </div>

      <nav aria-label="Jump to section" className="-mt-1">
        <ul className="m-0 grid list-none grid-cols-2 gap-1.5 p-0 @lg/help:grid-cols-4">
          {HELP_SECTIONS.map((s) => {
            const n = helpItemsIn(shown, s.id).length;
            return (
              <li key={s.id} className="flex min-w-0">
                <button
                  type="button"
                  disabled={n === 0}
                  onClick={() => jump(s.id)}
                  className="flex min-h-9 w-full min-w-0 items-center gap-2 rounded-lg bg-card px-2.5 py-1.5 text-left text-xs font-medium text-muted-foreground outline-none transition-colors duration-150 hover:bg-bg-row hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-40 pointer-coarse:min-h-11 motion-reduce:transition-none [&_svg]:size-3.5 [&_svg]:shrink-0"
                >
                  <Icon name={s.icon as IconName} />
                  <span className="line-clamp-2 min-w-0 flex-1 leading-tight">{s.title}</span>
                  <span className="font-mono text-[10px] text-text-faint tabular-nums">{n}</span>
                </button>
              </li>
            );
          })}
        </ul>
      </nav>

      {sections.length === 0 && <p className="m-0 py-8 text-center text-sm text-muted-foreground">Nothing matches “{q}”. Try a colour, a shape or a panel name.</p>}

      {sections.map(({ s, items }) => (
        <HelpSectionView key={s.id} section={s} items={items} />
      ))}
    </div>
  );
}

function HelpSectionView({ section: s, items }: { section: HelpSection; items: readonly HelpItem[] }) {
  return (
    <section id={`help-${s.id}`} aria-labelledby={`help-${s.id}-title`} className="flex scroll-mt-14 flex-col gap-3 pt-3">
      <div className="flex flex-col gap-0.5">
        <h2 id={`help-${s.id}-title`} className="m-0 flex items-center gap-2 text-sm font-semibold tracking-tight [&_svg]:size-4 [&_svg]:text-muted-foreground">
          <Icon name={s.icon as IconName} />
          {s.title}
        </h2>
        <p className="m-0 text-xs text-muted-foreground">{s.blurb}</p>
      </div>
      <div className="grid grid-cols-1 gap-x-8 gap-y-6 @3xl/help:grid-cols-2 @7xl/help:grid-cols-3">
        {items.map((i) => (
          <HelpItemView key={i.id} item={i} />
        ))}
      </div>
    </section>
  );
}

function HelpItemView({ item: i }: { item: HelpItem }) {
  return (
    <article aria-labelledby={`help-item-${i.id}`} className="flex min-w-0 flex-wrap items-start gap-3 transition-opacity duration-200 starting:opacity-0 motion-reduce:transition-none" data-testid="help-item" data-help-id={i.id}>
      {/* The sample tile: a fill, because it is a stage for the live item (light layouts). */}
      <div className="flex min-h-12 min-w-24 max-w-full shrink-0 items-center justify-center rounded-lg bg-card px-2.5 py-2">
        <HelpVisual v={i.visual} />
      </div>
      <div className="flex min-w-0 flex-1 basis-56 flex-col gap-1.5">
        <h3 id={`help-item-${i.id}`} className="m-0 text-[13.5px] leading-snug font-semibold">
          {i.name}
        </h3>
        <p className="m-0 text-[13px] leading-snug text-muted-foreground">{i.meaning}</p>
        {i.states && i.states.length > 0 && (
          <ul className="m-0 flex list-none flex-col gap-1 p-0">
            {i.states.map((st, k) => (
              <li key={k} className="grid grid-cols-[3.75rem_minmax(0,1fr)] items-center gap-x-2">
                <span className="flex min-h-6 items-center justify-center">{st.visual ? <HelpVisual v={st.visual} size="sm" /> : <span className={cn("size-1.5 rounded-full bg-current", TONE_TEXT[st.tone ?? "neutral"])} aria-hidden />}</span>
                <span className="text-xs leading-snug">
                  <b className="font-semibold text-foreground">{st.name}</b>
                  <span className="text-muted-foreground"> · {st.meaning}</span>
                </span>
              </li>
            ))}
          </ul>
        )}
        <dl className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-2 gap-y-0.5 text-xs leading-snug">
          <dt className="text-text-faint">Where</dt>
          <dd className="m-0 text-muted-foreground">{i.where}</dd>
          <dt className="text-text-faint">Tap / hover</dt>
          <dd className="m-0 text-muted-foreground">{i.action}</dd>
        </dl>
      </div>
    </article>
  );
}
