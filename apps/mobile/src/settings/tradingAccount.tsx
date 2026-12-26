import type { BrokerStatus, LiveAccount } from "@stockwatcher/app-state";
import type { SettingsSheetSection } from "@stockwatcher/chart-native";

import { TradingAccountPanel } from "./TradingAccountPanel";

/**
 * Settings → Trading (owner, 2026-10-29): the live market's account, the simulator or the owner's
 * Alpaca paper account. Synced (app-state `tradingAccount`), the web's Trading tab too.
 */
export function tradingAccountSection(account: LiveAccount, status: BrokerStatus, onChange: (a: LiveAccount) => void, cash: number, onCash: (dollars: number) => void): SettingsSheetSection {
  return {
    id: "trading",
    label: "Trading",
    icon: "trade",
    description: "Which account your orders go to, and how much the simulator starts with.",
    render: () => <TradingAccountPanel account={account} status={status} onChange={onChange} cash={cash} onCash={onCash} />,
  };
}
