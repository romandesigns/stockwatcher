import { serverUrl } from "./http.ts";

// Email sign-in against the Rust server (crates/server/src/signin.rs): ask for a code, trade it for
// a session token. The token is stored and sent exactly like the access token, so nothing else in a
// client knows the difference. `base` names the server on the phone; the web and desktop apps use
// serverUrl.

export type SignInError = "bad_request" | "too_many" | "wrong_code" | "code_expired" | "unavailable" | "not_configured";

/** Plain words for the form. */
export const SIGN_IN_ERROR: Readonly<Record<SignInError, string>> = {
  bad_request: "Check that and try again.",
  too_many: "Too many codes were asked for. Try again in ten minutes.",
  wrong_code: "That code isn't right. Check the email and try again.",
  code_expired: "That code no longer works. Ask for a new one.",
  unavailable: "Sign-in isn't answering right now. Try again in a minute.",
  not_configured: "Email sign-in isn't set up on this server.",
};

const isError = (v: unknown): v is SignInError => typeof v === "string" && v in SIGN_IN_ERROR;

type Fetch = (input: string, init?: RequestInit) => Promise<Response>;
export type SignInResult<T> = ({ ok: true } & T) | { ok: false; error: SignInError };

async function post<K extends string>(path: string, body: unknown, key: K, base: string, f: Fetch): Promise<SignInResult<Record<K, string>>> {
  try {
    const res = await f(base + serverUrl(path), { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
    const v = (await res.json().catch(() => null)) as Record<string, unknown> | null;
    const got = v?.[key];
    if (res.ok && typeof got === "string") return { ok: true, [key]: got } as { ok: true } & Record<K, string>;
    return { ok: false, error: isError(v?.error) ? v.error : "unavailable" };
  } catch {
    return { ok: false, error: "unavailable" };
  }
}

/** Whether the server can sign people in by email; false for an older or unreachable one. */
export async function emailSignInAvailable(base = "", f: Fetch = fetch): Promise<boolean> {
  try {
    const res = await f(base + serverUrl("/api/auth"));
    return res.ok && ((await res.json()) as { email?: unknown } | null)?.email === true;
  } catch {
    return false;
  }
}

export const startSignIn = (email: string, base = "", f: Fetch = fetch) => post("/api/auth/start", { email }, "flow", base, f);
export const verifySignIn = (flow: string, code: string, base = "", f: Fetch = fetch) => post("/api/auth/verify", { flow, code }, "token", base, f);

/** Ends the session on the server. The caller forgets the token whether or not this got through. */
export async function endSession(token: string, base = "", f: Fetch = fetch): Promise<void> {
  try {
    await f(base + serverUrl("/api/auth/sign-out"), { method: "POST", headers: { Authorization: `Bearer ${token}` } });
  } catch {
    // Offline: the token is gone from this device, and an unused session ends by itself.
  }
}
