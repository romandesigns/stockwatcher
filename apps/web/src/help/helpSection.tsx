import type { SettingsDialogSection } from "@stockwatcher/chart-web";
import { Button } from "@stockwatcher/chart-web/ui";
import { HELP_ITEMS } from "@stockwatcher/shared";

/**
 * Settings → Help (owner, 2026-12-07): the way to the Help page on a phone, whose bottom bar has
 * no room for a fifth item at 320 px (desktop and tablet also have it in the rail). Closes the
 * dialog and opens the page.
 */
export function helpSection(close: () => void): SettingsDialogSection {
  return {
    id: "help",
    label: "Help",
    icon: "help",
    description: "Every icon, mark and colour explained.",
    render: () => (
      <div className="flex flex-col gap-2 px-0.5">
        <p className="m-0 text-xs text-muted-foreground">{HELP_ITEMS.length} items: row marks, sparklines, chips, halt and LULD tags, chart controls, status, notifications and settings icons, with search.</p>
        <Button
          variant="secondary"
          className="h-9 self-start px-3 text-xs pointer-coarse:h-11"
          onClick={() => {
            close();
            window.location.hash = "#/help";
          }}
        >
          Open Help
        </Button>
      </div>
    ),
  };
}
