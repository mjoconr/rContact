import { useEffect, useRef, useState } from "react";
import { backend } from "./api";
import type { UpdateProgress } from "./types";

/**
 * True when running inside the iPhone/Android app. Desktop-only features
 * (importing .MDB files, saving an encrypted backup through a file dialog,
 * auto-update) are hidden there.
 */
export function useIsMobileApp(): boolean {
  const [mobileApp, setMobileApp] = useState(false);
  useEffect(() => {
    let alive = true;
    backend
      .platformInfo()
      .then((p) => alive && setMobileApp(p.mobile))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);
  return mobileApp;
}

/** True when the viewport is phone-sized (< 768px). */
export function useIsMobile(): boolean {
  const query = "(max-width: 767px)";
  const [mobile, setMobile] = useState(() => window.matchMedia(query).matches);
  useEffect(() => {
    const mq = window.matchMedia(query);
    const on = () => setMobile(mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  return mobile;
}

/** How often (at most) user activity is reported to the Rust auto-lock. */
const HEARTBEAT_MS = 30_000;

/**
 * Calls `onIdle` after `minutes` without keyboard/mouse/touch activity (only while `enabled`).
 * Activity is always reported to the backend (throttled), which enforces its
 * own auto-lock shortly after this one in case the web view stops running.
 */
export function useIdleTimer(minutes: number, enabled: boolean, onIdle: () => void) {
  const cb = useRef(onIdle);
  cb.current = onIdle;
  useEffect(() => {
    const arm = () => (enabled ? window.setTimeout(() => cb.current(), minutes * 60_000) : 0);
    let t = arm();
    let lastBeat = 0;
    const reset = () => {
      window.clearTimeout(t);
      t = arm();
      const now = Date.now();
      if (now - lastBeat > HEARTBEAT_MS) {
        lastBeat = now;
        backend.touchActivity().catch(() => {});
      }
    };
    const events = ["mousemove", "keydown", "touchstart", "click", "scroll"];
    events.forEach((e) => window.addEventListener(e, reset, { passive: true }));
    return () => {
      window.clearTimeout(t);
      events.forEach((e) => window.removeEventListener(e, reset));
    };
  }, [minutes, enabled]);
}

/** Local calendar date as `YYYY-M-D`. */
export function localDay(d = new Date()): string {
  return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`;
}

/** How often the daily lock re-checks the date while the app is visible. */
const DAILY_CHECK_MS = 30_000;

/**
 * Daily lock: calls `onNewDay` once the local calendar date differs from the
 * date when `enabled` became true. Checked every 30 s and the moment the app
 * comes back to the foreground (a phone, tablet or laptop may have slept overnight).
 * The backend enforces the same rule a minute later as a backstop.
 */
export function useDailyLock(enabled: boolean, onNewDay: () => void) {
  const cb = useRef(onNewDay);
  cb.current = onNewDay;
  useEffect(() => {
    if (!enabled) return;
    const day = localDay();
    let fired = false;
    const check = () => {
      if (fired || localDay() === day) return;
      fired = true;
      cb.current();
    };
    const onVisible = () => document.visibilityState === "visible" && check();
    const every = window.setInterval(check, DAILY_CHECK_MS);
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("focus", check);
    return () => {
      window.clearInterval(every);
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("focus", check);
    };
  }, [enabled]);
}

/** Replace any secrets (passwords/PINs found by the scanner) with bullets. */
export function maskSecrets(text: string, secrets: string[]): string {
  let out = text;
  for (const s of [...secrets].sort((a, b) => b.length - a.length)) {
    if (s) out = out.split(s).join("••••••");
  }
  return out;
}

/** Button / status text while an update downloads and installs. */
export function updateProgressText(p: UpdateProgress | null): string {
  if (p?.phase === "installing") return "Installing & restarting…";
  if (p?.phase === "downloading" && p.total && p.total > 0) {
    const pct = Math.min(100, Math.floor((p.downloaded * 100) / p.total));
    return `Downloading update… ${pct}%`;
  }
  return "Downloading update…";
}

