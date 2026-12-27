import { motion } from "framer-motion";
import { LayoutDashboard, PieChart, Settings, Sparkles } from "lucide-react";
import { useEffectiveReducedMotion } from "../theme/m3Theme";
import type { AndroidTabId } from "./androidHelpers";

interface AndroidBottomNavProps {
  activeTab: AndroidTabId;
  cleanupCount?: number;
  onSelectTab: (tab: AndroidTabId) => void;
}

const ITEMS: { id: AndroidTabId; label: string; icon: typeof LayoutDashboard }[] = [
  { id: "overview", label: "Overview", icon: LayoutDashboard },
  { id: "analyzer", label: "Analyzer", icon: PieChart },
  { id: "cleanup", label: "Cleanup", icon: Sparkles },
  { id: "settings", label: "Settings", icon: Settings },
];

export function AndroidBottomNav({
  activeTab,
  cleanupCount = 0,
  onSelectTab,
}: AndroidBottomNavProps) {
  const reducedMotion = useEffectiveReducedMotion();

  return (
    <nav
      aria-label="Mobile navigation"
      className="shrink-0 w-full px-2 pt-2 flex items-stretch justify-around select-none"
      style={{
        backgroundColor: "var(--md-sys-color-surface-container-low)",
        borderTop: "1px solid var(--md-sys-color-outline-variant)",
        paddingBottom: "max(0.65rem, env(safe-area-inset-bottom))",
      }}
    >
      {ITEMS.map((item) => {
        const Icon = item.icon;
        const active = item.id === activeTab;
        const badge = item.id === "cleanup" ? cleanupCount : 0;

        return (
          <button
            key={item.id}
            type="button"
            onClick={() => onSelectTab(item.id)}
            aria-current={active ? "page" : undefined}
            className="flex-1 flex flex-col items-center justify-center gap-1 py-1 cursor-pointer focus:outline-none"
          >
            <span className="relative flex items-center justify-center w-16 h-8 rounded-full">
              {active && (
                <motion.span
                  layoutId="android-bottom-nav-pill"
                  transition={
                    reducedMotion
                      ? { duration: 0.01 }
                      : { type: "spring", stiffness: 460, damping: 34 }
                  }
                  className="absolute inset-0 rounded-full"
                  style={{ backgroundColor: "var(--md-sys-color-secondary-container)" }}
                />
              )}
              <Icon
                size={20}
                strokeWidth={active ? 2.25 : 1.8}
                className="relative z-10"
                style={{
                  color: active
                    ? "var(--md-sys-color-on-secondary-container)"
                    : "var(--md-sys-color-on-surface-variant)",
                }}
              />
              {badge > 0 && (
                <span
                  className="absolute -top-0.5 right-2 z-20 min-w-[16px] h-4 px-1 rounded-full text-[10px] font-bold tabular-nums flex items-center justify-center"
                  style={{
                    backgroundColor: "var(--md-sys-color-primary)",
                    color: "var(--md-sys-color-on-primary)",
                  }}
                >
                  {badge > 99 ? "99+" : badge}
                </span>
              )}
            </span>
            <span
              className="text-[11px] font-medium"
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
  );
}
