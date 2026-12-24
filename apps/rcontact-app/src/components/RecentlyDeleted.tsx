import { useCallback, useEffect, useState } from "react";
import { backend, errorText } from "../api";
import type { ContactSummary } from "../types";
import { contactKey, TRASH_RETENTION_DAYS, trashAge } from "../types";
import type { ConfirmRequest } from "./ConfirmDialog";
import { Modal } from "./Modal";

function nameOf(c: ContactSummary): string {
  return c.display_name || c.company || "(no name)";
}

/**
 * "Recently Deleted": contacts moved here by Delete stay restorable for 30 days
 * (the record is kept, encrypted, and the trash state syncs to every device).
 * Permanent deletion always goes through a confirmation dialog.
 */
export function RecentlyDeleted(props: {
  onClose: () => void;
  /** Ask the host to show a confirmation dialog (Cancel is focused by default). */
  askConfirm: (req: ConfirmRequest) => void;
  /** Something changed: refresh the contact list / counts and schedule a sync. */
  onChanged: (message: string) => void;
  notify: (msg: string) => void;
}) {
  const { askConfirm, onChanged, notify } = props;
  const [items, setItems] = useState<ContactSummary[] | null>(null);

  const reload = useCallback(async () => {
    try {
      setItems(await backend.listTrashed());
    } catch (e) {
      notify(errorText(e));
      setItems([]);
    }
  }, [notify]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const restore = async (c: ContactSummary) => {
    try {
      await backend.restoreContact(c.id, c.vault_id);
      await reload();
      onChanged(`Restored "${nameOf(c)}"`);
    } catch (e) {
      notify(errorText(e));
    }
  };

  const purge = (c: ContactSummary) =>
    askConfirm({
      title: "Delete Permanently?",
      message: (
        <>
          Permanently delete <strong>"{nameOf(c)}"</strong>? It will be removed from all your devices and cannot be restored.
        </>
      ),
      confirmLabel: "Delete Permanently",
      danger: true,
      onConfirm: async () => {
        try {
          await backend.purgeContact(c.id, c.vault_id);
          await reload();
          onChanged(`Permanently deleted "${nameOf(c)}"`);
        } catch (e) {
          notify(errorText(e));
        }
      },
    });

  const emptyAll = () => {
    const n = items?.length ?? 0;
    askConfirm({
      title: "Empty Recently Deleted?",
      message:
        n === 1
          ? "Permanently delete this 1 contact? It will be removed from all your devices and cannot be restored."
          : `Permanently delete all ${n} contacts? They will be removed from all your devices and cannot be restored.`,
      confirmLabel: "Empty Trash",
      danger: true,
      onConfirm: async () => {
        try {
          const removed = await backend.emptyTrash();
          await reload();
          onChanged(`Permanently deleted ${removed} contact${removed === 1 ? "" : "s"}`);
        } catch (e) {
          notify(errorText(e));
        }
      },
    });
  };

  return (
    <Modal title="Recently Deleted" onClose={props.onClose} wide>
      <p className="muted trash-intro">
        Deleted contacts stay here for {TRASH_RETENTION_DAYS} days, then are removed permanently.
      </p>
      {items === null ? (
        <p className="muted center">Loading…</p>
      ) : items.length === 0 ? (
        <p className="muted center trash-empty">Nothing here. Deleted contacts will appear in this list.</p>
      ) : (
        <ul className="trash-list">
          {items.map((c) => {
            const age = trashAge(c.deleted_at);
            return (
              <li key={contactKey(c)} className="trash-row">
                <div className="trash-info">
                  <span className="trash-name">{nameOf(c)}</span>
                  {c.linked && c.vault_name && <span className="vault-badge">{c.vault_name}</span>}
                  {c.company && c.display_name !== c.company && <span className="trash-company">{c.company}</span>}
                  <span className="trash-age">
                    {age.ago} · {age.left}
                  </span>
                </div>
                <div className="trash-actions">
                  <button className="primary" onClick={() => void restore(c)}>
                    Restore
                  </button>
                  <button className="btn-danger-ghost" onClick={() => purge(c)}>
                    Delete Permanently
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      <div className="modal-actions trash-footer">
        {items && items.length > 0 && (
          <button className="btn-danger-ghost" onClick={emptyAll}>
            Empty Trash
          </button>
        )}
        <button onClick={props.onClose}>Close</button>
      </div>
    </Modal>
  );
}
