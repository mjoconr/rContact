// One-tap Sync button for the main top bar (desktop and iPhone).
// Tap = sync now. While syncing the arrows spin; afterwards a short green tick
// confirms success, and a small red dot stays until the next good sync if it failed.
// When sync is not set up yet the button is muted and opens Settings → Sync.

export type SyncButtonState = "off" | "idle" | "syncing" | "ok" | "error";

function SyncIcon() {
  return (
    <svg
      className="sync-icon"
      width="19"
      height="19"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M21 12a9 9 0 0 0-15.3-6.4L3 8" />
      <path d="M3 3v5h5" />
      <path d="M3 12a9 9 0 0 0 15.3 6.4L21 16" />
      <path d="M21 21v-5h-5" />
    </svg>
  );
}

function CheckIcon() {
  return (
    <svg
      className="sync-icon"
      width="19"
      height="19"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M4.5 12.5l5 5L19.5 7" />
    </svg>
  );
}

export function SyncButton(props: { state: SyncButtonState; title: string; onClick: () => void }) {
  const { state } = props;
  const label =
    state === "off"
      ? "Set up sync"
      : state === "syncing"
        ? "Syncing…"
        : state === "error"
          ? `Sync failed — ${props.title}`
          : `Sync now — ${props.title}`;
  return (
    <button
      type="button"
      className={`sync-btn sync-${state}`}
      onClick={props.onClick}
      // Not `disabled`: a disabled button drops focus and greys out the spin.
      // Double taps are ignored by the sync guard in App.
      aria-disabled={state === "syncing" ? true : undefined}
      aria-busy={state === "syncing" ? true : undefined}
      aria-label={label}
      title={state === "off" ? "Set up sync" : props.title}
      data-sync-state={state}
    >
      {state === "ok" ? <CheckIcon /> : <SyncIcon />}
      {state === "error" && <span className="sync-dot" aria-hidden="true" />}
    </button>
  );
}
