import { useEffect, useId, useRef, type ReactNode } from "react";

/** A pending confirmation (what the host app keeps in state while the dialog is open). */
export type ConfirmRequest = {
  title: string;
  message: ReactNode;
  confirmLabel: string;
  cancelLabel?: string;
  danger?: boolean;
  onConfirm: () => void;
};

export type ConfirmDialogProps = {
  title: string;
  message: ReactNode;
  confirmLabel: string;
  cancelLabel?: string;
  /** Style the confirm button red (destructive actions such as Delete). */
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
};

/**
 * In-app replacement for the browser's built-in confirm dialog. Tauri's macOS WebView does not show
 * the built-in confirm dialog reliably, so every destructive or discarding action must use
 * this dialog instead. The safe choice (Cancel) has focus when it opens, so an
 * accidental Enter or Space cancels rather than confirms.
 */
export function ConfirmDialog(props: ConfirmDialogProps) {
  const cancelRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const previousFocus = useRef<Element | null>(null);
  const onCancelRef = useRef(props.onCancel);
  onCancelRef.current = props.onCancel;
  const titleId = useId();
  const messageId = useId();

  useEffect(() => {
    previousFocus.current = document.activeElement;
    cancelRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onCancelRef.current();
        return;
      }
      // Keep Tab inside the dialog so focus can't wander behind it.
      if (e.key === "Tab" && dialogRef.current) {
        const items = Array.from(dialogRef.current.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
        if (items.length === 0) return;
        const first = items[0];
        const last = items[items.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        } else if (!dialogRef.current.contains(document.activeElement)) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      const prev = previousFocus.current;
      if (prev instanceof HTMLElement && document.contains(prev)) prev.focus();
    };
  }, []);

  return (
    <div className="modal-backdrop confirm-backdrop" onMouseDown={(e) => e.target === e.currentTarget && props.onCancel()}>
      <div
        ref={dialogRef}
        className="modal confirm-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={messageId}
      >
        <div className="modal-head">
          <h2 id={titleId}>{props.title}</h2>
        </div>
        <div className="modal-body">
          <p id={messageId} className="confirm-message">
            {props.message}
          </p>
          <div className="modal-actions">
            <button ref={cancelRef} type="button" className="confirm-cancel" onClick={props.onCancel}>
              {props.cancelLabel ?? "Cancel"}
            </button>
            <button type="button" className={props.danger ? "danger" : "primary"} onClick={props.onConfirm}>
              {props.confirmLabel}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
