import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { SignInForm } from "./SignIn.tsx";

const html = (step: "email" | "code" | "token", canEmail = true, rejected = false) => renderToStaticMarkup(<SignInForm step={step} onStep={() => {}} canEmail={canEmail} rejected={rejected} onSubmit={() => {}} />);

test("email first, the access token one press away", () => {
  expect(html("email")).toContain('aria-label="Email"');
  expect(html("email")).toContain("Email me a code");
  expect(html("email")).toContain("Use an access token instead");
  expect(html("email", true, true)).toContain("been signed out");
});

test("the code field takes the phone's or browser's one-time code", () => {
  expect(html("code")).toContain('autoComplete="one-time-code"');
  expect(html("code")).toContain('inputMode="numeric"');
});

test("a server without email sign-in offers only the token", () => {
  expect(html("token", false)).toContain('aria-label="Access token"');
  expect(html("token", false)).not.toContain("instead");
});
