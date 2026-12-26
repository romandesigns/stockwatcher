import { parseEvidence, serverUrl, type SetupEvidence } from "@stockwatcher/shared";
import { useEffect, useState } from "react";
import { getToken } from "../feed/token.ts";

/** The records change once a night, so one answer serves every card for a while. */
const KEEP_MS = 10 * 60_000;
let cached: { at: number; evidence: Promise<Record<string, SetupEvidence>> } | null = null;

function load(): Promise<Record<string, SetupEvidence>> {
  if (cached && Date.now() - cached.at < KEEP_MS) return cached.evidence;
  const token = getToken();
  // One day: the evidence covers every kept day whatever `days` asks for.
  const evidence = fetch(serverUrl("/api/scorecard?days=1"), { headers: token ? { Authorization: `Bearer ${token}` } : {} })
    .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
    .then(parseEvidence);
  cached = { at: Date.now(), evidence };
  evidence.catch(() => (cached = null));
  return evidence;
}

/** Every alert kind's record after costs; null while loading, empty when it could not be read. */
export function useEvidence(): Record<string, SetupEvidence> | null {
  const [got, setGot] = useState<Record<string, SetupEvidence> | null>(null);
  useEffect(() => {
    let on = true;
    load().then(
      (e) => on && setGot(e),
      () => on && setGot({}),
    );
    return () => {
      on = false;
    };
  }, []);
  return got;
}
