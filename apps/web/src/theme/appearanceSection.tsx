import type { SettingsDialogSection } from "@stockwatcher/chart-web";
import { ToggleGroup, ToggleGroupItem } from "@stockwatcher/chart-web/ui";
import { parseThemePref, THEME_PREFS, type ThemePref } from "@stockwatcher/shared";

const NAME: Record<ThemePref, string> = { system: "System", dark: "Dark", light: "Light" };

/**
 * Settings → Appearance (owner, 2026-12-06): System (follow the device), Dark or Light. Synced
 * (app-state `themePref`), so every device shows the same choice; System resolves per device.
 */
export function appearanceSection(pref: ThemePref, onChange: (p: ThemePref) => void): SettingsDialogSection {
  return {
    id: "appearance",
    label: "Appearance",
    icon: "color",
    description: "Light or dark, or follow this device.",
    render: () => (
      <div className="flex flex-col gap-2 px-0.5">
        <ToggleGroup aria-label="Theme" size="sm" spacing={0.5} variant="segmented" value={[pref]} onValueChange={(v) => v[0] && onChange(parseThemePref(v[0]))} className="grid w-full auto-cols-fr grid-flow-col bg-background">
          {THEME_PREFS.map((p) => (
            <ToggleGroupItem key={p} value={p} aria-label={NAME[p]} className="h-8 px-3 text-xs transition-colors pointer-coarse:h-11" data-testid={`theme-${p}`}>
              {NAME[p]}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        <p className="m-0 text-xs text-text-faint">Applies on every device. System follows each device's own light or dark setting.</p>
      </div>
    ),
  };
}
