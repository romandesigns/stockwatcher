import type { ChartMessage, IndicatorDemand, OrderCancel, ServerIndicatorsChannel, OrderModify, OrderPlace, PaperMessage, PaperState, ReplayControl, Timeframe } from "@stockwatcher/chart-core";
import type { DetectionChannel, FavoritesChannel, HodChannel, OpportunitiesChannel, PendingChannel, PrewatchChannel, MoversChannel, NoticeStream, PracticeNoticeMessage, PressureChannel, QuoteSearchChannel, RocketChannel, RossChannel, NoticesChannel, RunnersNoticeMessage, SymbolsChannel, TickerChannel } from "@stockwatcher/shared";

export interface ChartSubscription {
  symbol: string;
  timeframe: Timeframe;
  /** Profile bin width in dollars; changing it re-subscribes (the server re-bins). */
  profileBin: number;
  /**
   * The chart slot, for several charts on one connection (the dashboard's panel; at most
   * MAX_CHARTS_PER_CONNECTION). Absent = the single default slot (the chart page).
   */
  id?: string;
  /**
   * What the chart wants the server to compute (`indicators.v1`; chart-core `indicatorDemand`).
   * Sent on `chart.subscribe` only when the server advertised it.
   */
  indicators?: IndicatorDemand;
}

export type ReplayCommand = Omit<ReplayControl, "type">;

/**
 * Where chart data comes from: the server feed (feed/serverFeed.ts), the only implementation since
 * the in-browser fixture was deleted; tests implement it with fakes. The optional channels stay
 * optional because a fake need not provide them.
 */
export interface ChartFeed {
  readonly kind: "server";
  /** Sends a snapshot first, then updates, until the returned function is called. */
  subscribe(sub: ChartSubscription, emit: (m: ChartMessage) => void): () => void;
  /** Checks the connection now and replaces a dead one (shared ws.ts `checkConnection`). */
  checkConnection?(): void;
  /**
   * Sends a replay command: "sent" now, or "held" while the socket is down, to go out on the
   * reconnect if still recent (chart-core `CONTROL_QUEUE_MS`).
   */
  control(cmd: ReplayCommand): "sent" | "held" | void;
  /** The simulated paper broker; absent (a test fake), trading stays off. */
  readonly paper?: PaperChannel;
  /** Searches ranked on the server (`quotes.search.v1`; server feed only): the ticker search's
   *  rows. The web never opens the whole quote board. */
  readonly quoteSearch?: QuoteSearchChannel;
  /** The server's Halt watcher board (server feed only); subscribing opts the connection in. */
  readonly pressure?: PressureChannel;
  /** The server's Ross Panel (server feed only); subscribing opts the connection in. */
  readonly ross?: RossChannel;
  /** The Favorites panel's rows (server feed only); subscribing opts the connection in. */
  readonly favorites?: FavoritesChannel;
  /** Top Gainers and Hot stocks Bull / Bear, ranked on the server (server feed only); subscribing opts the connection in. */
  readonly movers?: MoversChannel;
  /** The price-band candidate list, pushed (server feed with `symbols.v1` only; see useCandidates). */
  readonly symbols?: SymbolsChannel;
  /** Today's notification log, pushed (server feed with `notices.v1` only; see useNoticeLog). */
  readonly notices?: NoticesChannel;
  /** The Insights ticker page's package (server feed with `insights.ticker.v1` only). */
  readonly ticker?: TickerChannel;
  /** The server's Rocket watch (experimental; server feed only); subscribing opts the connection in. */
  readonly rocket?: RocketChannel;
  /** Independent Rust event discovery; subscribing never changes its monitored universe. */
  readonly detection?: DetectionChannel;
  /** The HOD Momentum scanner (server feed with `hod.v1`); subscribing opts the connection in. */
  readonly hod?: HodChannel;
  /** The AI panel (server feed with `ai.panel.v1`, live only); subscribing opts the connection in. */
  readonly ai?: import("@stockwatcher/shared").AiChannel;
  /** The News pending card (server feed with `pending.v1`): halted-for-news stocks through to the reopen. */
  readonly pending?: PendingChannel;
  /** The pre-open Watch card (server feed with `prewatch.v1`): AKAN-like stocks 04:00–09:30 ET. */
  readonly prewatch?: PrewatchChannel;
  /** The Opportunities list (server feed with `opportunities.v1`). */
  readonly opportunities?: OpportunitiesChannel;
  /** Server-computed chart indicators (`indicators.v1`). */
  readonly indicators?: ServerIndicatorsChannel;
  /**
   * The replay market's `practice.notice` frames (server feed on a replay connection: the
   * practice page). In-app toasts only: the feed takes them off the socket before anything else
   * reads it, so the live notifier (notify/runnersNotify.ts) never sees one.
   */
  readonly practiceNotices?: NoticeStream<PracticeNoticeMessage>;
  /** Every real `runners.notice` as it arrives on this connection (the practice page labels them "Live"). */
  readonly liveNotices?: NoticeStream<RunnersNoticeMessage>;
  close(): void;
}

export type PaperCommand = OrderPlace | OrderModify | OrderCancel | { type: "paper.reset" } | { type: "paper.trades.clear"; /** Only the replayed day's. */ today?: true };

/** docs/architecture/chart-trading-sim.md: state is broadcast whole; fills are events. */
export interface PaperChannel {
  /** Latest paper.state (it arrives right after welcome, before anyone may listen). */
  latest(): PaperState | null;
  subscribe(fn: (m: PaperMessage) => void): () => void;
  send(cmd: PaperCommand): void;
}
