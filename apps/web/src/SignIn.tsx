import { Button, Input } from "@stockwatcher/chart-web/ui";
import { emailSignInAvailable, SIGN_IN_ERROR, startSignIn, verifySignIn } from "@stockwatcher/shared";
import { useEffect, useRef, useState, type FormEvent } from "react";

type Step = "email" | "code" | "token";

// 16 px on touch: iOS zooms the page into any focused field set smaller.
const FIELD = "h-11 rounded-lg bg-bg-row px-3 text-sm outline-none placeholder:text-text-faint focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:text-base";
const QUIET = "h-9 self-center text-xs font-normal text-muted-foreground pointer-coarse:h-11";

/**
 * Signing in (owner, 2026-12-27): your email, then the 6-digit code sent to it. The server's access
 * token stays as the second way in, and is the only one on a server without email sign-in. Either
 * way `onSubmit` gets a token the page stores and sends (feed/token.ts).
 */
export function SignIn({ rejected, onSubmit }: { rejected: boolean; onSubmit: (token: string) => void }) {
  // Null while the server is asked what it offers: nothing flashes by that is about to change.
  const [email, setEmail] = useState<boolean | null>(null);
  const [step, setStep] = useState<Step>("email");
  useEffect(() => {
    let alive = true;
    void emailSignInAvailable().then((ok) => {
      if (!alive) return;
      setEmail(ok);
      if (!ok) setStep("token");
    });
    return () => {
      alive = false;
    };
  }, []);
  return email === null ? null : <SignInForm step={step} onStep={setStep} canEmail={email} rejected={rejected} onSubmit={onSubmit} />;
}

export function SignInForm({ step, onStep, canEmail, rejected, onSubmit }: { step: Step; onStep: (s: Step) => void; canEmail: boolean; rejected: boolean; onSubmit: (token: string) => void }) {
  const [address, setAddress] = useState("");
  const [flow, setFlow] = useState("");
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => field.current?.focus(), [step]);

  const go = (s: Step) => {
    setValue("");
    setError(null);
    onStep(s);
  };
  const send = async () => {
    setBusy(true);
    setError(null);
    const r = await startSignIn(address.trim());
    setBusy(false);
    if (!r.ok) return setError(SIGN_IN_ERROR[r.error]);
    setFlow(r.flow);
    go("code");
  };
  const check = async (code: string) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    const r = await verifySignIn(flow, code);
    setBusy(false);
    if (r.ok) return onSubmit(r.token);
    setValue("");
    setError(SIGN_IN_ERROR[r.error]);
    field.current?.focus();
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (step === "email") void send();
    else if (step === "code") void check(value);
    else onSubmit(value.trim());
  };
  const ready = step === "email" ? address.trim().includes("@") : step === "code" ? value.length === 6 : !!value.trim();
  const shown = error ?? (step === "token" && rejected ? "That token wasn't accepted. Check it and try again." : step === "email" && rejected ? "You've been signed out. Sign in again." : null);
  return (
    <div className="flex min-h-full items-center justify-center bg-background p-4 text-foreground">
      <form className="flex w-full max-w-sm flex-col gap-3 rounded-2xl bg-card p-5" onSubmit={submit} noValidate>
        <div className="flex flex-col gap-1">
          <h1 className="m-0 text-lg font-semibold">{step === "code" ? "Check your email" : "Sign in to StockWatcher"}</h1>
          <p className="m-0 text-[13px] break-words text-muted-foreground">
            {step === "email" ? "We'll email you a 6-digit code." : step === "code" ? `If ${address.trim()} has access, a code is on its way. It works for 10 minutes.` : "Enter the server's access token."}
          </p>
        </div>
        {step === "email" && <Input ref={field} aria-label="Email" type="email" name="email" autoComplete="email" inputMode="email" value={address} onChange={(e) => setAddress(e.target.value)} placeholder="Email" className={FIELD} />}
        {step === "code" && (
          <Input
            ref={field}
            aria-label="6-digit code"
            name="code"
            inputMode="numeric"
            autoComplete="one-time-code"
            value={value}
            aria-invalid={!!error}
            onChange={(e) => {
              const v = e.target.value.replace(/\D/g, "").slice(0, 6);
              setValue(v);
              if (v.length === 6 && v !== value) void check(v);
            }}
            placeholder="000000"
            className={`${FIELD} h-12 text-center font-mono text-xl tracking-[0.4em] pointer-coarse:text-xl`}
          />
        )}
        {step === "token" && <Input ref={field} aria-label="Access token" type="password" autoComplete="current-password" value={value} aria-invalid={rejected} onChange={(e) => setValue(e.target.value)} placeholder="Access token" className={`${FIELD} font-mono`} />}
        <p role="status" className={shown ? "m-0 text-[13px] text-critical" : "sr-only"}>
          {shown}
        </p>
        <Button type="submit" disabled={!ready || busy} className="h-11 text-sm font-semibold">
          {busy ? (step === "email" ? "Sending…" : "Checking…") : step === "email" ? "Email me a code" : "Sign in"}
        </Button>
        {step === "code" && (
          <Button type="button" variant="ghost" disabled={busy} onClick={() => go("email")} className={QUIET}>
            Use another email or get a new code
          </Button>
        )}
        {canEmail && step !== "code" && (
          <Button type="button" variant="ghost" onClick={() => go(step === "token" ? "email" : "token")} className={QUIET}>
            {step === "token" ? "Use your email instead" : "Use an access token instead"}
          </Button>
        )}
      </form>
    </div>
  );
}
