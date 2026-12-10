import { useEffect, useRef } from "react";
import { useApp } from "../lib/store";
import { useFocusTrap } from "./ui";

/**
 * The app's own yes/no card.
 *
 * A native confirmation goes through the dialog plugin, which rejects at the
 * ACL layer when the grant is missing and leaves an unhandled rejection behind.
 * Destructive actions ask here instead, where a missing plugin cannot break
 * them.
 */
export function ConfirmHost() {
  const { confirmRequest, settleConfirm } = useApp();
  const open = Boolean(confirmRequest);
  const trap = useFocusTrap<HTMLDivElement>(open);
  const opener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    opener.current =
      confirmRequest?.opener ??
      (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // One Escape closes one layer: stop it reaching the shell and player.
      event.preventDefault();
      event.stopPropagation();
      settleConfirm(false);
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      const target = opener.current;
      if (target?.isConnected) target.focus({ preventScroll: true });
      else document.getElementById("content")?.focus({ preventScroll: true });
      opener.current = null;
    };
  }, [open, confirmRequest, settleConfirm]);

  if (!confirmRequest) return null;
  const {
    title,
    body,
    confirmLabel = "Continue",
    cancelLabel = "Cancel",
    danger = false,
  } = confirmRequest;

  return (
    <div className="consent">
      <div
        ref={trap}
        className="consent-card"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="confirm-title"
        aria-describedby={body ? "confirm-body" : undefined}
      >
        <h2 id="confirm-title">{title}</h2>
        {body ? <p id="confirm-body">{body}</p> : null}
        <div className="consent-actions">
          <button
            type="button"
            className={danger ? "btn btn-danger" : "btn btn-primary"}
            autoFocus={!danger}
            onClick={() => settleConfirm(true)}
          >
            {confirmLabel}
          </button>
          <button
            type="button"
            className="btn btn-ghost"
            autoFocus={danger}
            onClick={() => settleConfirm(false)}
          >
            {cancelLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
