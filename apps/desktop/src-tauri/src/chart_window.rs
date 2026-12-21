//! Dashboard charts in their own windows (owner, 2026-12-21: "make the chart panels detachable so
//! I drag them into a separate monitor if I need to").
//!
//! The web app decides when (apps/web `dashboard/chartWindows.ts`); this module only creates,
//! focuses and closes the windows. Like [`crate::notify::runners_notify`] these are app commands
//! that validate what they get, so the webview keeps `core:default` only
//! (`capabilities/main.json`): a page cannot open arbitrary windows or URLs through it, only one
//! of the eight chart windows (`chart-<dashboard|practice>-<0..3>`) on the app's own page.
//!
//! Each window loads the app's own `index.html`, told which chart to show by an initialization
//! script (`window.__stockwatcherPopout`) rather than a query string on the app URL, which is the
//! part of an asset URL least certain to survive on every platform. The window's close is reported
//! to the main window (`window.__stockwatcherChartWindowClosed`), because a WebView2 window that
//! closes may never run its page's `pagehide`, the web app's own goodbye.

use serde_json::json;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const KINDS: [&str; 2] = ["dashboard", "practice"];
const MAX_SLOTS: u8 = 4;
/// A window never opens smaller than a usable chart (the page itself adapts down to 320 px).
const MIN_W: f64 = 320.0;
const MIN_H: f64 = 240.0;
const MAX_SIDE: f64 = 16_384.0;

/// The window's label: the browser's window name too (`chartWindowName`).
pub fn label(kind: &str, slot: u8) -> Option<String> {
    (KINDS.contains(&kind) && slot < MAX_SLOTS).then(|| format!("chart-{kind}-{slot}"))
}

/// Every chart window label, for the window-state plugin's denylist: a chart window opens where it
/// was dropped, not where that label's last window happened to be.
pub fn all_labels() -> Vec<String> {
    KINDS
        .iter()
        .flat_map(|k| (0..MAX_SLOTS).map(move |s| format!("chart-{k}-{s}")))
        .collect()
}

/// A size side from the page: finite, within bounds.
fn side(v: f64, min: f64) -> f64 {
    if v.is_finite() {
        v.clamp(min, MAX_SIDE)
    } else {
        min
    }
}

/// The script that tells the page which chart it is (`parsePopout` in the web app).
fn popout_script(kind: &str, slot: u8, symbol: &str) -> String {
    format!(
        "window.__stockwatcherPopout = {};",
        json!({ "kind": kind, "slot": slot, "symbol": symbol })
    )
}

/// The main window's script for a closed chart window (only validated values reach it).
fn closed_script(kind: &str, slot: u8) -> String {
    format!(
        "window.__stockwatcherChartWindowClosed && window.__stockwatcherChartWindowClosed({}, {slot});",
        json!(kind)
    )
}

/// Whether the logical point lies on one of the monitors (a drop past every screen's edge opens centred instead).
fn on_a_monitor(app: &AppHandle, x: f64, y: f64) -> bool {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .any(|m| {
            let s = m.scale_factor();
            let p = m.position().to_logical::<f64>(s);
            let z = m.size().to_logical::<f64>(s);
            x >= p.x && y >= p.y && x < p.x + z.width && y < p.y + z.height
        })
}

/// Opens chart `slot` of panel `kind` in its own window, or focuses it if it is open already.
/// `x`/`y` are the top-left corner in logical pixels (the page's `screenX`/`screenY` space).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn chart_window_open(
    app: AppHandle,
    kind: String,
    slot: u8,
    symbol: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<&'static str, String> {
    let label = label(&kind, slot).ok_or("not a chart window")?;
    if !symbol.is_empty() && !crate::notify::valid_symbol(&symbol) {
        return Err("not a ticker".into());
    }
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok("focused");
    }
    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("index.html".into()))
        .title(if symbol.is_empty() {
            format!("stockwatcher · chart {}", slot + 1)
        } else {
            format!("{symbol} · stockwatcher")
        })
        .inner_size(side(width, MIN_W), side(height, MIN_H))
        .min_inner_size(MIN_W, MIN_H)
        .background_color(tauri::window::Color(0x0f, 0x12, 0x16, 0xff))
        .initialization_script(popout_script(&kind, slot, &symbol));
    builder = if x.is_finite() && y.is_finite() && on_a_monitor(&app, x + 40.0, y + 16.0) {
        builder.position(x, y)
    } else {
        builder.center()
    };
    let window = builder.build().map_err(|e| e.to_string())?;
    crate::titlebar::apply(&window);
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event
            && let Some(main) = handle.get_webview_window("main")
        {
            let _ = main.eval(closed_script(&kind, slot));
        }
    });
    log::info!("chart window {label} opened");
    Ok("opened")
}

/// Brings a chart window to the front; false when it is not open.
#[tauri::command]
pub fn chart_window_focus(app: AppHandle, kind: String, slot: u8) -> bool {
    let Some(w) = label(&kind, slot).and_then(|l| app.get_webview_window(&l)) else {
        return false;
    };
    let _ = w.unminimize();
    let _ = w.show();
    w.set_focus().is_ok()
}

/// Closes a chart window (Bring back on the dashboard, or its own goodbye).
#[tauri::command]
pub fn chart_window_close(app: AppHandle, kind: String, slot: u8) {
    if let Some(w) = label(&kind, slot).and_then(|l| app.get_webview_window(&l)) {
        let _ = w.close();
    }
}

/// The main window is gone: its chart windows go too (they belong to its dashboard, which takes
/// their charts back next time it opens).
pub fn close_all(app: &AppHandle) {
    for (label, w) in app.webview_windows() {
        if label.starts_with("chart-") {
            let _ = w.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_eight_chart_windows() {
        assert_eq!(label("dashboard", 0).as_deref(), Some("chart-dashboard-0"));
        assert_eq!(label("practice", 3).as_deref(), Some("chart-practice-3"));
        assert_eq!(label("dashboard", 4), None);
        assert_eq!(label("main", 0), None);
        assert_eq!(label("../x", 0), None);
        assert_eq!(all_labels().len(), 8);
    }

    #[test]
    fn scripts_carry_only_json_values() {
        assert_eq!(
            popout_script("dashboard", 1, "TSLA"),
            r#"window.__stockwatcherPopout = {"kind":"dashboard","slot":1,"symbol":"TSLA"};"#
        );
        assert_eq!(
            closed_script("dashboard", 2),
            r#"window.__stockwatcherChartWindowClosed && window.__stockwatcherChartWindowClosed("dashboard", 2);"#
        );
    }

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(side(f64::NAN, MIN_W), MIN_W);
        assert_eq!(side(100.0, MIN_W), MIN_W);
        assert_eq!(side(1e9, MIN_H), MAX_SIDE);
        assert_eq!(side(900.0, MIN_W), 900.0);
    }
}
