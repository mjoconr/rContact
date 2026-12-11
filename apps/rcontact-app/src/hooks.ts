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
 * Calls `onIdle` after `minutes` without keyboard/mouse/touch activity.
 * Activity is also reported to the backend (throttled), which enforces its
 * own auto-lock shortly after this one in case the web view stops running.
 */
export function useIdleTimer(minutes: number, onIdle: () => void) {
  const cb = useRef(onIdle);
  cb.current = onIdle;
  useEffect(() => {
    let t = window.setTimeout(() => cb.current(), minutes * 60_000);
    let lastBeat = 0;
    const reset = () => {
      window.clearTimeout(t);
      t = window.setTimeout(() => cb.current(), minutes * 60_000);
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
  }, [minutes]);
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

