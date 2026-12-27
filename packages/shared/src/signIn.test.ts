import { expect, test } from "bun:test";
import { emailSignInAvailable, endSession, startSignIn, verifySignIn } from "./signIn.ts";

const reply = (status: number, body: unknown) => async () => new Response(JSON.stringify(body), { status });

test("a code is asked for and traded for a token at the server's own routes", async () => {
  const seen: [string, unknown][] = [];
  const f = async (url: string, init?: RequestInit) => {
    seen.push([url, JSON.parse(String(init?.body))]);
    return new Response(JSON.stringify(url.endsWith("start") ? { flow: "f1" } : { token: "sws_1" }));
  };
  expect(await startSignIn("me@example.com", "https://s", f)).toEqual({ ok: true, flow: "f1" });
  expect(await verifySignIn("f1", "123456", "https://s", f)).toEqual({ ok: true, token: "sws_1" });
  expect(seen).toEqual([["https://s/api/auth/start", { email: "me@example.com" }], ["https://s/api/auth/verify", { flow: "f1", code: "123456" }]]);
});

test("failures come back as a known reason, whatever the server or network says", async () => {
  expect(await verifySignIn("f", "1", "", reply(422, { error: "wrong_code" }))).toEqual({ ok: false, error: "wrong_code" });
  expect(await verifySignIn("f", "1", "", reply(500, { error: "boom" }))).toEqual({ ok: false, error: "unavailable" });
  expect(await startSignIn("a", "", async () => Promise.reject(new Error("offline")))).toEqual({ ok: false, error: "unavailable" });
  expect(await startSignIn("a", "", async () => new Response("<html>"))).toEqual({ ok: false, error: "unavailable" });
});

test("an older server without the route means the access token form", async () => {
  expect(await emailSignInAvailable("", reply(200, { email: true }))).toBe(true);
  expect(await emailSignInAvailable("", reply(200, { email: false }))).toBe(false);
  expect(await emailSignInAvailable("", reply(404, { error: "not found" }))).toBe(false);
  await endSession("t", "", async () => Promise.reject(new Error("offline")));
});
