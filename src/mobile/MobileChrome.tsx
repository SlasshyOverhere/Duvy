import { useApp, type Route } from "../lib/store";
import { Icon, IconButton, type IconName } from "../components/ui";
import "./mobile.css";

// Android shell chrome: a slim top bar and a bottom tab bar. The desktop
// TopBar/dock never render here; routes, store and views stay shared.

const TABS: { route: Route; label: string; icon: IconName }[] = [
  { route: { name: "home" }, label: "Home", icon: "home" },
  { route: { name: "search" }, label: "Search", icon: "search" },
  { route: { name: "library" }, label: "Library", icon: "library" },
  { route: { name: "cloud" }, label: "Cloud", icon: "cloud" },
  { route: { name: "settings" }, label: "Settings", icon: "settings" },
];

// A title page keeps Home lit, and watched history lives inside Library.
function isActive(route: Route, target: Route) {
  if (target.name === "home")
    return route.name === "home" || route.name === "details" || route.name === "person";
  if (target.name === "library") return route.name === "library" || route.name === "watched";
  return route.name === target.name;
}

export function MobileTopBar() {
  const { back, route } = useApp();
  return (
    <header className="m-topbar">
      {route.name !== "home" ? (
        <IconButton icon="back" label="Back" onClick={back} />
      ) : (
        <span className="m-topbar-spacer" aria-hidden="true" />
      )}
      <span className="m-word">Duvy</span>
    </header>
  );
}

export function MobileTabBar() {
  const { navigate, route } = useApp();
  return (
    <nav className="m-tabbar" aria-label="Primary">
      {TABS.map((tab) => {
        const active = isActive(route, tab.route);
        return (
          <button
            key={tab.label}
            type="button"
            className={`m-tab${active ? " is-active" : ""}`}
            aria-label={tab.label}
            aria-current={active ? "page" : undefined}
            onClick={() => navigate(tab.route)}
          >
            <Icon name={tab.icon} size={22} />
            <span>{tab.label}</span>
          </button>
        );
      })}
    </nav>
  );
}
