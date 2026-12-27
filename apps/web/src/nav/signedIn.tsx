import type { SettingsDialogSection } from "@stockwatcher/chart-web";
import { Button } from "@stockwatcher/chart-web/ui";
import { endSession } from "@stockwatcher/shared";
import { clearToken, getToken } from "../feed/token.ts";

/** Settings → Sign-in: leave this device. The reload drops every open connection and shows the sign-in card. */
export function signedInSection(): SettingsDialogSection {
  return {
    id: "sign-in",
    label: "Sign-in",
    icon: "signOut",
    description: "This device's access to StockWatcher.",
    render: () => (
      <div className="flex flex-col items-start gap-2 px-0.5">
        <Button
          variant="secondary"
          className="pointer-coarse:h-11"
          onClick={() => {
            const token = getToken();
            clearToken();
            void (token ? endSession(token) : Promise.resolve()).finally(() => location.reload());
          }}
        >
          Sign out
        </Button>
        <p className="m-0 text-xs text-text-faint">You stay signed in on your other devices.</p>
      </div>
    ),
  };
}
