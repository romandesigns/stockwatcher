import { formatEtTime12, type IconName } from "@stockwatcher/chart-core";
import { confidenceView, quoteWarningView, lateAlert, latencyText, noticeEvidence, noticeIcon, noticeKind, pathText, rowHeldText, rowStatus, type NoticeItemWire } from "@stockwatcher/shared";
import { BREAKOUT_LABEL, noticeChartContext, type ConfidenceView, type QuoteWarningView, type NoticeChartContext, noticeAlert, type OpportunityAlert } from "@stockwatcher/shared";

// One notification-log row on the phone (the web's NoticeRow, apps/web/src/insights): what the
// row shows, derived once so the screen stays layout only and the wording is tested.

export interface NoticeRowView {
  key: string;
  time: string;
  symbol: string | null;
  kind: string;
  icon: IconName;
  sent: boolean;
  /** "Sent" or "Held". */
  status: string;
  /** Second line: the hold reason in plain words when held, else the notice text. */
  detail: string;
  /** Per path: label for the indicator, and whether that path sent it; null when it never saw it. */
  phone: { label: string; sent: boolean } | null;
  desk: { label: string; sent: boolean } | null;
  /** Everything plain, for the screen reader and the read-out sheet. */
  a11y: string;
  /** One plain evidence line with the key numbers ("New high $8.81 above alert $8.68 · volume 80× normal"), or null. */
  line: string | null;
  /** The full technical record, only in the read-out sheet ("Details" or a long press; owner, 2026-10-30: no debug walls). */
  details: string[];
  noticeContext?: NoticeChartContext;
  /** What the opportunity sheet opens for, or null when the notice is not a setup. */
  alert: OpportunityAlert | null;
  /** b-good-1's "High confidence" tag of this notice, 30 s after it (packages/shared confidence.ts), or null. */
  confidence: ConfidenceView | null;
  /** "No live quote" when the notice fired with none (packages/shared quoteWarning.ts), or null. */
  noQuote: QuoteWarningView | null;
  /** "12 s late" when it left the server more than 5 s after its trade, or null. */
  late: string | null;
}

export function noticeRowView(item: NoticeItemWire, past = false): NoticeRowView {
  const kind = noticeKind(item.notice);
  const context = noticeChartContext(item);
  const label = context ? BREAKOUT_LABEL : kind.label;
  // Shared with the web row (packages/shared noticeEvidence): one plain line, the rest as details.
  const { line, details } = noticeEvidence(item, (ms) => formatEtTime12(ms, true));
  // Sent or held, and why: the server's (notices.rows.v1).
  const sent = rowStatus(item) === "sent";
  const held = rowHeldText(item);
  const text = item.body ? `${item.title ?? ""} · ${item.body}` : (item.title ?? "");
  const path = (name: string, p: NoticeItemWire["phone"]) => {
    const t = pathText(p);
    return t ? { label: `${name}: ${t}`, sent: p?.decision === "sent" } : null;
  };
  const phone = path("Phones", item.phone);
  const desk = path("Desktop and web", item.desk);
  const latency = latencyText(item);
  const confidence = confidenceView(item.confidence?.tier, item.confidence?.held);
  const noQuote = quoteWarningView(item.no_quote);
  const detail = sent ? (item.failed ? `${text} · push service refused it` : text) : `Held: ${held}`;
  return {
    key: item.event_id,
    alert: noticeAlert(item, past),
    time: item.at ? formatEtTime12(item.at, true) : "—",
    symbol: item.symbol ?? null,
    kind: label,
    // The Settings → Alerts switch's icon (one shared table, packages/shared ALERT_SWITCH_ICON).
    icon: noticeIcon(item.notice),
    sent,
    status: sent ? "Sent" : "Held",
    detail,
    phone,
    desk,
    line,
    details,
    noticeContext: context,
    confidence,
    noQuote,
    late: lateAlert(item),
    a11y: [`${item.symbol ?? "Notice"}, ${label}`, sent ? "sent" : `held, ${held}`, confidence?.aria, noQuote?.aria, phone?.label, desk?.label, latency && sent ? latency : null, text, line].filter(Boolean).join(". "),
  };
}
