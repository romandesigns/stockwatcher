/**
 * The Top Gainers session picker (owner, 2026-12-08: "a separate icon on the row with the filters
 * above, so when tapped it shows a popover where I can select the session I want displayed"). It
 * replaced the full-width Day / Night / Pre / Reg / After switch under the title.
 *
 * The cell sits on the sort row in the same track as the sort control (chart-native Segmented's
 * look: the page background, one surface step up while it is open, never accent): the clock icon,
 * the picked session's short label, and the good-green dot when the picked session is the one open
 * now. 38 dp drawn and 46 dp with its hit slop, like the sort segments beside it.
 *
 * Tapping opens a popover anchored under its right edge (measured in the window, kept on screen):
 * the five picks with their ET ranges, the live one marked by the same green dot, the picked one on
 * the raised surface with an accent check (the one accent). Picking closes it and applies the pick;
 * tapping outside or the Android back closes it. It fades and scales from its corner on
 * popoverTiming; with reduced motion it snaps. A transparent Modal, so it draws above every panel
 * and the back button reaches it (no native picker).
 */
import { Icon, UI, themed, useThemeVersion } from "@stockwatcher/chart-native";
import { GAINERS_PICK_LABEL, GAINERS_PICK_SHORT, GAINERS_PICKS, gainersRange, liveSession, type GainersPick, type MoversState } from "@stockwatcher/shared";
import { useCallback, useEffect, useRef, useState, type ComponentRef } from "react";
import { Modal, Pressable, StyleSheet, Text, useWindowDimensions, View } from "react-native";
import Animated, { useAnimatedStyle, useSharedValue, withTiming } from "react-native-reanimated";

import { popoverTiming } from "../motion/transitions";
import { fonts } from "../theme";

/** The popover's width and its distance from the window's edges. */
const POP_W = 232;
const EDGE = 8;

export function SessionPicker({ pick, state, onPick, reducedMotion }: { pick: GainersPick; state: MoversState; onPick: (p: GainersPick) => void; reducedMotion: boolean }) {
  useThemeVersion();
  const live = liveSession(state);
  const anchor = useRef<ComponentRef<typeof Pressable>>(null);
  const [open, setOpen] = useState(false);
  // Kept mounted while it closes, so it can fade out instead of vanishing.
  const [shown, setShown] = useState(false);
  const [at, setAt] = useState<{ top: number; right: number } | null>(null);
  const { width: winW } = useWindowDimensions();
  const progress = useSharedValue(0);

  const unmount = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => () => {
    if (unmount.current) clearTimeout(unmount.current);
  }, []);

  const show = useCallback(() => {
    anchor.current?.measureInWindow((x, y, w, h) => {
      // Under the cell, its right edge on the cell's, never past either side of the window.
      const right = Math.max(EDGE, Math.min(winW - (x + w), winW - POP_W - EDGE));
      if (unmount.current) clearTimeout(unmount.current);
      setAt({ top: y + h + 6, right });
      setShown(true);
      setOpen(true);
      progress.set(reducedMotion ? 1 : withTiming(1, popoverTiming));
    });
  }, [winW, reducedMotion, progress]);
  const close = useCallback(() => {
    setOpen(false);
    if (reducedMotion) {
      progress.set(0);
      setShown(false);
      return;
    }
    progress.set(withTiming(0, popoverTiming));
    if (unmount.current) clearTimeout(unmount.current);
    unmount.current = setTimeout(() => setShown(false), popoverTiming.duration);
  }, [reducedMotion, progress]);

  const popStyle = useAnimatedStyle(() => ({ opacity: progress.get(), transform: [{ scale: 0.94 + 0.06 * progress.get() }] }));

  const isLive = pick !== "day" && pick === live;
  const what = pick === "day" ? "Day, change against the previous close" : `${GAINERS_PICK_LABEL[pick]}, ${gainersRange(state, pick)} ET`;
  return (
    <>
      <Pressable
        ref={anchor}
        accessibilityRole="button"
        accessibilityLabel={`Trading session: ${what}${isLive ? ", live now" : ""}`}
        accessibilityHint="Opens the session list"
        accessibilityState={{ expanded: open }}
        hitSlop={4}
        onPress={show}
        style={styles.track}
        testID="session-picker"
      >
        <View style={[styles.cell, open && styles.cellOn]}>
          <Icon name="session" color={open ? UI.text : UI.textDim} size={15} />
          <Text style={[styles.cellText, { color: UI.text }]}>{GAINERS_PICK_SHORT[pick]}</Text>
          {isLive && <View style={styles.liveDot} />}
        </View>
      </Pressable>
      <Modal visible={shown} transparent animationType="none" onRequestClose={close} statusBarTranslucent navigationBarTranslucent>
        <Pressable style={StyleSheet.absoluteFill} onPress={close} accessibilityLabel="Close" accessibilityRole="button" />
        {at && (
          <Animated.View style={[styles.pop, { top: at.top, right: at.right }, popStyle]} accessibilityViewIsModal accessibilityRole="radiogroup" accessibilityLabel="Trading session" testID="session-popover">
            {GAINERS_PICKS.map((p) => {
              const on = p === pick;
              const pLive = p !== "day" && p === live;
              const range = p === "day" ? "vs close" : gainersRange(state, p);
              return (
                <Pressable
                  key={p}
                  accessibilityRole="radio"
                  accessibilityState={{ selected: on }}
                  accessibilityLabel={`${GAINERS_PICK_LABEL[p]}, ${p === "day" ? "change against the previous close" : `${range} ET`}${pLive ? ", live now" : ""}`}
                  onPress={() => {
                    onPick(p);
                    close();
                  }}
                  style={({ pressed }) => [styles.item, (on || pressed) && styles.itemOn]}
                >
                  <View style={styles.dotSlot}>{pLive && <View style={styles.liveDot} />}</View>
                  <Text style={[styles.itemText, { color: on ? UI.text : UI.textDim }]}>{GAINERS_PICK_LABEL[p]}</Text>
                  <Text style={styles.range}>{range}</Text>
                  <View style={styles.checkSlot}>{on && <Icon name="check" color={UI.accent} size={13} />}</View>
                </Pressable>
              );
            })}
          </Animated.View>
        )}
      </Modal>
    </>
  );
}

const styles = themed(() =>
  StyleSheet.create({
    // chart-native Segmented's track and segment, one cell wide.
    track: { backgroundColor: UI.bg, borderRadius: 10, padding: 3 },
    cell: { height: 32, paddingHorizontal: 9, borderRadius: 8, alignItems: "center", justifyContent: "center", flexDirection: "row", gap: 5 },
    cellOn: { backgroundColor: UI.raised },
    cellText: { fontSize: 12, fontFamily: fonts.semibold },
    liveDot: { width: 6, height: 6, borderRadius: 3, backgroundColor: UI.good },
    pop: { position: "absolute", width: POP_W, padding: 4, gap: 2, borderRadius: 12, backgroundColor: UI.row, boxShadow: "0 8px 24px rgba(0,0,0,0.4)" },
    item: { minHeight: 44, flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 10, borderRadius: 8 },
    itemOn: { backgroundColor: UI.raised },
    dotSlot: { width: 6, alignItems: "center" },
    itemText: { fontSize: 13, fontFamily: fonts.semibold },
    range: { marginLeft: "auto", color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
    checkSlot: { width: 14, alignItems: "flex-end" },
  }),
);
