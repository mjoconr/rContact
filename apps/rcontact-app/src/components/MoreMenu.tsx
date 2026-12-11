import { useEffect, useId, useRef, useState } from "react";

export type MoreMenuItem = {
  key: string;
  label: string;
  onSelect: () => void;
  disabled?: boolean;
  /** Red styling for destructive items (the action must still go through ConfirmDialog). */
  danger?: boolean;
  /** Draw a divider above this item. */
  separated?: boolean;
};

/**
 * "⋯" overflow button with a small popover menu. Used by the phone toolbar so rarely used or
 * risky actions (New, Move, Delete) sit away from Save. Closes on outside tap, Escape or selection.
 */
export function MoreMenu(props: { items: MoreMenuItem[]; label?: string }) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuId = useId();

  useEffect(() => {
    if (!open) return;
    const onDown = (e: Event) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
        buttonRef.current?.focus();
      }
    };
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  return (
    <div className="more-menu" ref={wrapRef}>
      <button
        ref={buttonRef}
        type="button"
        className="more-btn"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        aria-label={props.label ?? "More actions"}
        onClick={() => setOpen((o) => !o)}
      >
        ⋯
      </button>
      {open && (
        <div className="more-popover" id={menuId} role="menu">
          {props.items.map((it) => (
            <button
              key={it.key}
              type="button"
              role="menuitem"
              className={`more-item${it.danger ? " danger-item" : ""}${it.separated ? " separated" : ""}`}
              disabled={it.disabled}
              onClick={() => {
                setOpen(false);
                it.onSelect();
              }}
            >
              {it.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
