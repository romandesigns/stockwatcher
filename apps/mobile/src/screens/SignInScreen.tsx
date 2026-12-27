import { themed, useThemeVersion } from "@stockwatcher/chart-native";
import { emailSignInAvailable, SIGN_IN_ERROR, startSignIn, verifySignIn } from "@stockwatcher/shared";
import { useEffect, useState } from "react";
import { KeyboardAvoidingView, Platform, Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { SERVER_URL } from "../feed/server";
import { colors, fonts, keyboardAppearance } from "../theme";

type Step = "email" | "code" | "token";

/**
 * Shown when the server refuses the connection (owner, 2026-12-27): your email, then the 6-digit
 * code sent to it. The server's access token stays as the second way in, and is the only one on a
 * server without email sign-in. Either way the token goes to the keystore (expo-secure-store),
 * never to AsyncStorage, and is never shown back. The web's is apps/web SignIn.tsx.
 */
export function SignInScreen({ rejected, onSubmit }: { rejected: boolean; onSubmit: (token: string) => void }) {
  useThemeVersion();
  const insets = useSafeAreaInsets();
  // Null while the server is asked what it offers: nothing flashes by that is about to change.
  const [canEmail, setCanEmail] = useState<boolean | null>(null);
  const [step, setStep] = useState<Step>("email");
  const [address, setAddress] = useState("");
  const [flow, setFlow] = useState("");
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    void emailSignInAvailable(SERVER_URL).then((ok) => {
      if (!alive) return;
      setCanEmail(ok);
      if (!ok) setStep("token");
    });
    return () => {
      alive = false;
    };
  }, []);

  const go = (to: Step) => {
    setValue("");
    setError(null);
    setStep(to);
  };
  const send = async () => {
    setBusy(true);
    setError(null);
    const r = await startSignIn(address.trim(), SERVER_URL);
    setBusy(false);
    if (!r.ok) return setError(SIGN_IN_ERROR[r.error]);
    setFlow(r.flow);
    go("code");
  };
  const check = async (code: string) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    const r = await verifySignIn(flow, code, SERVER_URL);
    setBusy(false);
    if (r.ok) return onSubmit(r.token);
    setValue("");
    setError(SIGN_IN_ERROR[r.error]);
  };
  const ok = !busy && (step === "email" ? address.trim().includes("@") : step === "code" ? value.length === 6 : value.trim().length > 0);
  const submit = () => {
    if (!ok) return;
    if (step === "email") void send();
    else if (step === "code") void check(value);
    else onSubmit(value.trim());
  };
  const shown = error ?? (rejected && step === "token" ? "That token wasn't accepted. Check it and try again." : rejected && step === "email" ? "You've been signed out. Sign in again." : null);
  const field = { placeholderTextColor: colors.textFaint, keyboardAppearance: keyboardAppearance(), autoCapitalize: "none", autoCorrect: false, autoFocus: true, returnKeyType: "go", onSubmitEditing: submit } as const;
  const quiet = (label: string, to: Step) => (
    <Pressable accessibilityRole="button" disabled={busy} onPress={() => go(to)} style={({ pressed }) => [s.quiet, pressed && { opacity: 0.6 }]}>
      <Text style={s.quietText}>{label}</Text>
    </Pressable>
  );
  return (
    <KeyboardAvoidingView style={[s.screen, { paddingTop: insets.top, paddingBottom: insets.bottom }]} behavior={Platform.OS === "ios" ? "padding" : undefined}>
      {canEmail !== null && (
        <View style={s.card}>
          <Text style={s.title} accessibilityRole="header">
            {step === "code" ? "Check your email" : "Sign in to StockWatcher"}
          </Text>
          <Text style={s.body}>{step === "email" ? "We'll email you a 6-digit code." : step === "code" ? `If ${address.trim()} has access, a code is on its way. It works for 10 minutes.` : "Enter the server's access token."}</Text>
          {step === "email" && <TextInput key="email" {...field} value={address} onChangeText={setAddress} placeholder="Email" keyboardType="email-address" autoComplete="email" textContentType="emailAddress" accessibilityLabel="Email" style={s.input} />}
          {step === "code" && (
            <TextInput
              key="code"
              {...field}
              value={value}
              onChangeText={(t) => {
                const v = t.replace(/\D/g, "").slice(0, 6);
                setValue(v);
                if (v.length === 6 && v !== value) void check(v);
              }}
              placeholder="000000"
              keyboardType="number-pad"
              autoComplete="one-time-code"
              textContentType="oneTimeCode"
              accessibilityLabel="6-digit code"
              style={[s.input, s.code]}
            />
          )}
          {step === "token" && <TextInput key="token" {...field} value={value} onChangeText={setValue} placeholder="Access token" secureTextEntry accessibilityLabel="Access token" style={s.input} />}
          {shown && (
            <Text style={s.error} accessibilityLiveRegion="polite">
              {shown}
            </Text>
          )}
          <Pressable accessibilityRole="button" accessibilityState={{ disabled: !ok, busy }} disabled={!ok} onPress={submit} style={({ pressed }) => [s.button, !ok && { opacity: 0.5 }, pressed && { opacity: 0.85 }]}>
            <Text style={s.buttonText}>{busy ? (step === "email" ? "Sending…" : "Checking…") : step === "email" ? "Email me a code" : "Sign in"}</Text>
          </Pressable>
          {step === "code" ? quiet("Use another email or get a new code", "email") : canEmail ? (step === "token" ? quiet("Use your email instead", "email") : quiet("Use an access token instead", "token")) : null}
        </View>
      )}
    </KeyboardAvoidingView>
  );
}

const s = themed(() => StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.bg, justifyContent: "center", paddingHorizontal: 8 },
  // Unfolded or a tablet: the card keeps a readable width in the middle.
  card: { width: "100%", maxWidth: 420, alignSelf: "center", backgroundColor: colors.bgPanel, borderRadius: 16, padding: 20, gap: 12 },
  title: { color: colors.text, fontFamily: fonts.semibold, fontSize: 18 },
  body: { color: colors.textDim, fontSize: 13 },
  input: { height: 46, borderRadius: 12, backgroundColor: colors.bgRow, paddingHorizontal: 14, color: colors.text, fontSize: 15 },
  code: { height: 54, fontSize: 22, letterSpacing: 8, textAlign: "center" },
  quiet: { minHeight: 44, alignItems: "center", justifyContent: "center" },
  quietText: { color: colors.textDim, fontSize: 13 },
  error: { color: colors.critical, fontSize: 13 },
  button: { height: 48, borderRadius: 12, backgroundColor: colors.accent, alignItems: "center", justifyContent: "center" },
  buttonText: { color: colors.accentFg, fontSize: 15, fontWeight: "600" },
}));
