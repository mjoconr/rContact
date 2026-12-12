import type { QuarantinedRecord } from "../types";

// Warnings that must never be hidden behind a quiet "Synced" status:
// * records the sync server sent that failed verification and were not applied, and
// * records stored in this vault that this device could not load (kept untouched).

export function syncRejectedText(n: number): string {
  return `Sync skipped ${n} record${n === 1 ? "" : "s"} from the server that could not be verified with this vault's key.`;
}

export function VaultWarnings(props: { syncRejected: number; quarantined: QuarantinedRecord[] }) {
  const { syncRejected, quarantined } = props;
  if (syncRejected <= 0 && quarantined.length === 0) return null;
  const q = quarantined.length;
  const damaged = quarantined.filter((r) => r.unreadable).length;
  return (
    <div className="vault-warnings">
      {syncRejected > 0 && (
        <div className="banner warn" role="alert" data-testid="sync-rejected-banner">
          <strong>⚠ {syncRejectedText(syncRejected)}</strong>
          <p>
            {syncRejected === 1 ? "It was" : "They were"} not applied and nothing on this device was deleted. Sync keeps
            retrying {syncRejected === 1 ? "it" : "them"} instead of skipping ahead, so this warning stays until the server
            holds a valid copy. If it doesn't clear, check that every device is connected to the same vault and server.
          </p>
        </div>
      )}
      {q > 0 && (
        <div className="banner warn" role="alert" data-testid="quarantined-banner">
          <strong>
            ⚠ {q} record{q === 1 ? "" : "s"} in this vault can't be read on this device.
          </strong>
          <p>
            {q === 1 ? "It is" : "They are"} kept untouched in the vault file (never edited, deleted
            {damaged > 0 ? " or sent to the sync server" : ""} from here), and all your other contacts work normally.
            {damaged > 0
              ? " Damaged records can be recovered from a backup or by syncing a good copy from another device."
              : " Updating rContact on this device should make them readable."}
          </p>
          <details>
            <summary>Details</summary>
            <ul className="quarantine-list">
              {quarantined.map((r) => (
                <li key={r.id}>
                  <code>{r.id}</code>
                  {r.kind_hint ? ` (${r.kind_hint})` : ""}: {r.reason}
                </li>
              ))}
            </ul>
          </details>
        </div>
      )}
    </div>
  );
}
