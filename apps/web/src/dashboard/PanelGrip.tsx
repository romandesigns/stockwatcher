import { Icon } from "@stockwatcher/chart-web";
import { cn, DropdownMenu, DropdownMenuContent, DropdownMenuGroup, DropdownMenuItem, DropdownMenuLabel } from "@stockwatcher/chart-web/ui";
import { PANEL_GROUP_LABEL, PANEL_LABEL } from "@stockwatcher/shared";
import { useContext, useEffect, useRef, useState } from "react";
import { PanelMoveContext } from "./panelMove.ts";

/**
 * A panel header's handle for moving the panel (owner, 2026-12-26). It sits in the panel's own left
 * padding, so no header gives up room for it: shown on hover and focus with a mouse, always on
 * touch. Dragging it is dragging the header (panelMove.ts); pressing it (click, tap, Enter or
 * Space) lists the other group to move to and the panels to swap with, which is the way without a pointer and the quick way
 * on a phone, where the panels are screens apart. The header carries
 * `data-panel-header`; the title's own row is `relative`, so the grip stays beside the title when the
 * header wraps (`className` moves it where that row starts further in). Draws nothing where the panel cannot move.
 */
export function PanelGrip({ className }: { className?: string }) {
  const move = useContext(PanelMoveContext);
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  const dragging = move?.dragging;
  // Once a held panel is lifted the finger drags it, not the page. React's touch listeners are
  // passive, and only the header's needs to be blocking, so lists keep scrolling off the main thread.
  useEffect(() => {
    const header = ref.current?.closest<HTMLElement>("[data-panel-header]");
    if (!header || !dragging) return;
    const stay = (e: TouchEvent) => {
      if (dragging() && e.cancelable) e.preventDefault();
    };
    header.addEventListener("touchmove", stay, { passive: false });
    return () => header.removeEventListener("touchmove", stay);
  }, [dragging]);
  if (!move) return null;
  const { id, other, targets, drop, aim } = move;
  const label = PANEL_LABEL[id];
  const change = (next: boolean) => {
    setOpen(next);
    if (!next) aim(null);
  };
  return (
    <>
      <button
        ref={ref}
        type="button"
        data-panel-grip
        aria-label={`Move ${label}`}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => change(!open)}
        className={cn(
          "absolute top-1/2 -left-2 grid h-6 w-3 -translate-y-1/2 cursor-grab touch-manipulation place-items-center rounded text-text-faint opacity-0 outline-none transition-[opacity,color] duration-150 group-hover/slot:opacity-100 hover:text-foreground focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none pointer-coarse:opacity-100",
          // 44px to tap, from the panel's own top left corner (the panel clips what leaves it): over
          // the title, which is not a control, and the first few px of the list under it.
          "pointer-coarse:z-10 pointer-coarse:after:absolute pointer-coarse:after:top-[calc(50%+3px)] pointer-coarse:after:-left-0.5 pointer-coarse:after:size-11 pointer-coarse:after:-translate-y-1/2",
          open && "text-foreground opacity-100",
          className,
        )}
      >
        <Icon name="grip" className="size-3.5" />
      </button>
      <DropdownMenu open={open} onOpenChange={change}>
        {/* A panel is bg-card like the menu's own surface: one step up, so the list reads as on top of it. */}
        <DropdownMenuContent anchor={ref} finalFocus={ref} className="bg-bg-raised" aria-label={`Move ${label}`}>
          <DropdownMenuGroup>
            <DropdownMenuLabel>Move to</DropdownMenuLabel>
            <DropdownMenuItem onFocus={() => aim(other)} onClick={() => drop(other)}>
              {PANEL_GROUP_LABEL[other.group]}
            </DropdownMenuItem>
          </DropdownMenuGroup>
          {targets.length > 0 && (
            <DropdownMenuGroup>
              <DropdownMenuLabel>Swap with</DropdownMenuLabel>
              {targets.map((t) => (
                <DropdownMenuItem key={t} onFocus={() => aim({ swap: t })} onClick={() => drop({ swap: t })}>
                  {PANEL_LABEL[t]}
                </DropdownMenuItem>
              ))}
            </DropdownMenuGroup>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </>
  );
}
