import { useEffect, useState } from "react";
import { useApp } from "../lib/store";
import { ContextMenu, type ContextAction } from "./ui";

/**
 * The window's own right-click menu. WebView2 ships a browser menu full of
 * page-actions that mean nothing here, so it is replaced everywhere, and views
 * that have something better to offer open their own menu first.
 */
export function AppMenu() {
  const { back, route, notify, confirmRequest } = useApp();
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const [selection, setSelection] = useState("");

  useEffect(() => {
    const onMenu = (event: MouseEvent) => {
      // A view already claimed this click, so its menu is the one to show.
      // The locked/playing screen and an open confirm own their clicks too.
      if (event.defaultPrevented) return;
      // The player and an open confirm own the click, but the native menu
      // must still be suppressed or WebView2 shows its own over them.
      if (route.name === "player" || confirmRequest) {
        event.preventDefault();
        return;
      }
      event.preventDefault();
      setSelection(String(window.getSelection() ?? "").trim());
      setAt({ x: event.clientX, y: event.clientY });
    };
    window.addEventListener("contextmenu", onMenu);
    return () => window.removeEventListener("contextmenu", onMenu);
  }, [route.name, confirmRequest]);

  if (!at) return null;

  const copy = () => {
    if (!navigator.clipboard) {
      notify("Could not copy that", "error");
      return;
    }
    navigator.clipboard
      .writeText(selection)
      .then(() => notify("Copied"))
      .catch(() => notify("Could not copy that", "error"));
  };

  const actions: ContextAction[] = [];
  if (selection) actions.push({ label: "Copy", onSelect: copy });
  actions.push({
    label: "Back",
    icon: "back",
    disabled: route.name === "home",
    onSelect: back,
  });
  actions.push({
    label: "Reload",
    icon: "refresh",
    onSelect: () => window.location.reload(),
  });

  return (
    <ContextMenu
      x={at.x}
      y={at.y}
      actions={actions}
      onClose={() => setAt(null)}
    />
  );
}
