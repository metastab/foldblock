import { motion } from "framer-motion";
import {
  HardDrive,
  Layers,
  LayoutDashboard,
  Menu,
  Package,
  Palette,
  PieChart,
  Sparkles,
} from "lucide-react";
import { useEffectiveReducedMotion, type ThemeMode } from "../../theme/m3Theme";

export type NavTabId =
  | "overview"
  | "devices"
  | "btrfs"
  | "cleanup"
  | "analyzer"
  | "apps";

interface NavItem {
  id: NavTabId;
  label: string;
  icon: typeof LayoutDashboard;
}

const NAV_ITEMS: NavItem[] = [
  { id: "overview", label: "Overview", icon: LayoutDashboard },
  { id: "devices", label: "Devices", icon: HardDrive },
  { id: "btrfs", label: "Btrfs", icon: Layers },
  { id: "cleanup", label: "Cleanup", icon: Sparkles },
  { id: "analyzer", label: "Analyzer", icon: PieChart },
  { id: "apps", label: "Apps", icon: Package },
];

interface NavRailProps {
  activeTab: NavTabId;
  hiddenTabs?: NavTabId[];
  expanded: boolean;
  onToggleExpanded: () => void;
  onSelectTab: (tab: NavTabId) => void;
  onOpenTheme: () => void;
  themeMode: ThemeMode;
  alertCount?: number;
  cleanupCount?: number;
}

function MenuOpenIcon() {
  return (
    <svg
      width="18"
      height="18"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M3 6h13" />
      <path d="M3 12h10" />
      <path d="M3 18h13" />
      <path d="m21 15-3-3 3-3" />
    </svg>
  );
}

/**
 * Metrolist / Material 3 Expressive collapsible navigation rail & drawer.
 * Sits directly on the outer window chrome alongside the elevated main workspace surface.
 */
export function NavRail({
  activeTab,
  hiddenTabs = [],
  expanded,
  onToggleExpanded,
  onSelectTab,
  onOpenTheme,
  themeMode,
  alertCount = 0,
  cleanupCount = 0,
}: NavRailProps) {
  const reducedMotion = useEffectiveReducedMotion();

  const badgeFor = (id: NavTabId): number => {
    if (id === "overview") return alertCount;
    if (id === "cleanup") return cleanupCount;
    return 0;
  };

  return (
    <motion.aside
      aria-label="Primary navigation"
      initial={false}
      animate={{ width: expanded ? 212 : 72 }}
      transition={
        reducedMotion
          ? { duration: 0.01 }
          : { duration: 0.22, ease: [0.2, 0, 0, 1] }
      }
      className="shrink-0 h-full flex flex-col justify-between py-2 select-none overflow-hidden"
    >
      <div className="flex flex-col gap-3">
        {/* Top Hamburger / Collapse Row */}
        <div
          className={`flex items-center px-2.5 ${
            expanded ? "justify-between" : "justify-center"
          }`}
        >
          <button
            type="button"
            onClick={onToggleExpanded}
            aria-label={expanded ? "Collapse navigation panel" : "Expand navigation panel"}
            title={expanded ? "Collapse panel (Ctrl+B)" : "Expand panel (Ctrl+B)"}
            className="w-10 h-10 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            {expanded ? <MenuOpenIcon /> : <Menu size={18} />}
          </button>

          {expanded && (
            <button
              type="button"
              onClick={onOpenTheme}
              title="Customize Theme & Motion"
              aria-label="Customize Theme & Motion"
              className="w-9 h-9 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              <Palette size={16} />
            </button>
          )}
        </div>

        {/* Navigation Destinations */}
        <nav
          className={`flex flex-col ${
            expanded ? "gap-1 px-2" : "items-center gap-2 px-1.5"
          }`}
        >
          {NAV_ITEMS.filter((item) => !hiddenTabs.includes(item.id)).map((item) => {
            const Icon = item.icon;
            const active = item.id === activeTab;
            const badge = badgeFor(item.id);

            if (expanded) {
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onSelectTab(item.id)}
                  aria-current={active ? "page" : undefined}
                  className="group relative w-full h-11 px-4 rounded-full flex items-center justify-between gap-3 cursor-pointer focus:outline-none transition-colors"
                >
                  {active && (
                    <motion.span
                      layoutId="nav-drawer-active-pill"
                      transition={
                        reducedMotion
                          ? { duration: 0 }
                          : { type: "spring", stiffness: 460, damping: 34 }
                      }
                      className="absolute inset-0 rounded-full"
                      style={{
                        backgroundColor: "var(--md-sys-color-surface-container-highest)",
                      }}
                    />
                  )}
                  {!active && (
                    <span
                      className="absolute inset-0 rounded-full opacity-0 group-hover:opacity-100 transition-opacity"
                      style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
                    />
                  )}

                  <span className="relative z-10 flex items-center gap-3.5 min-w-0">
                    <Icon
                      size={18}
                      strokeWidth={active ? 2.2 : 1.85}
                      className="shrink-0"
                      style={{
                        color: active
                          ? "var(--md-sys-color-on-surface)"
                          : "var(--md-sys-color-on-surface-variant)",
                      }}
                    />
                    <span
                      className="text-[13.5px] font-medium truncate"
                      style={{
                        color: active
                          ? "var(--md-sys-color-on-surface)"
                          : "var(--md-sys-color-on-surface-variant)",
                      }}
                    >
                      {item.label}
                    </span>
                  </span>

                  {badge > 0 && (
                    <span
                      className="relative z-10 min-w-[20px] h-5 px-1.5 rounded-full text-[11px] font-semibold tabular-nums flex items-center justify-center shrink-0"
                      style={{
                        backgroundColor:
                          item.id === "overview"
                            ? "var(--md-sys-color-error)"
                            : "var(--md-sys-color-primary-container)",
                        color:
                          item.id === "overview"
                            ? "var(--md-sys-color-on-error)"
                            : "var(--md-sys-color-on-primary-container)",
                      }}
                    >
                      {badge > 99 ? "99+" : badge}
                    </span>
                  )}
                </button>
              );
            }

            // Collapsed 72px vertical rail item matching Metrolist collapsed bar
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => onSelectTab(item.id)}
                aria-current={active ? "page" : undefined}
                className="group relative flex flex-col items-center justify-center w-full py-1 cursor-pointer focus:outline-none"
              >
                <div className="relative flex items-center justify-center w-12 h-8 rounded-full">
                  {active && (
                    <motion.span
                      layoutId="nav-rail-active-pill"
                      transition={
                        reducedMotion
                          ? { duration: 0 }
                          : { type: "spring", stiffness: 460, damping: 32 }
                      }
                      className="absolute inset-0 rounded-full"
                      style={{ backgroundColor: "var(--md-sys-color-primary)" }}
                    />
                  )}
                  {!active && (
                    <span
                      className="absolute inset-0 rounded-full opacity-0 group-hover:opacity-100 transition-opacity"
                      style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
                    />
                  )}
                  <Icon
                    size={18}
                    strokeWidth={active ? 2.25 : 1.85}
                    className="relative z-10 transition-colors"
                    style={{
                      color: active
                        ? "var(--md-sys-color-on-primary)"
                        : "var(--md-sys-color-on-surface-variant)",
                    }}
                  />
                  {badge > 0 && (
                    <span
                      className="absolute -top-0.5 right-0.5 z-20 min-w-[16px] h-4 px-1 rounded-full text-[10px] font-semibold tabular-nums flex items-center justify-center"
                      style={{
                        backgroundColor:
                          item.id === "overview"
                            ? "var(--md-sys-color-error)"
                            : "var(--md-sys-color-primary-container)",
                        color:
                          item.id === "overview"
                            ? "var(--md-sys-color-on-error)"
                            : "var(--md-sys-color-on-primary-container)",
                      }}
                    >
                      {badge > 99 ? "99+" : badge}
                    </span>
                  )}
                </div>
                <span
                  className="mt-1 text-[11px] font-medium tracking-tight transition-colors"
                  style={{
                    color: active
                      ? "var(--md-sys-color-on-surface)"
                      : "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  {item.label}
                </span>
              </button>
            );
          })}
        </nav>
      </div>

      {/* Subtle Bottom Theme Control */}
      <div className={expanded ? "px-2" : "px-1.5 flex justify-center"}>
        {expanded ? (
          <button
            type="button"
            onClick={onOpenTheme}
            className="w-full h-10 px-4 rounded-full flex items-center justify-between gap-2 text-xs font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <span className="inline-flex items-center gap-3">
              <Palette size={16} />
              <span>Theme</span>
            </span>
            <span
              className="px-2 py-0.5 rounded-full text-[10px] font-medium capitalize"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container)",
                color: "var(--md-sys-color-on-surface)",
              }}
            >
              {themeMode}
            </span>
          </button>
        ) : (
          <button
            type="button"
            onClick={onOpenTheme}
            title={`Theme (${themeMode})`}
            aria-label="Theme settings"
            className="group flex flex-col items-center justify-center w-full py-1.5 rounded-2xl cursor-pointer transition-colors"
          >
            <div
              className="w-10 h-8 rounded-full flex items-center justify-center transition-colors group-hover:bg-[var(--md-sys-color-surface-container-high)]"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              <Palette size={17} />
            </div>
            <span
              className="mt-0.5 text-[10px] font-medium"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Theme
            </span>
          </button>
        )}
      </div>
    </motion.aside>
  );
}
