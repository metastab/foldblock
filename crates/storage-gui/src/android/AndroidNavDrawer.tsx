import {
  FolderSearch,
  HardDrive,
  RefreshCw,
  Settings,
  Sparkles,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AppLogo } from "../components/common/AppLogo";
import type { AndroidTabId } from "./androidHelpers";

interface AndroidNavDrawerProps {
  open: boolean;
  /** Live left-edge swipe pull progress in `[0, 1]` while dragging closed → open, or `null` when idle. */
  dragProgress?: number | null;
  activeTab: AndroidTabId;
  cleanupCount: number;
  version: string;
  loadingSummary: boolean;
  onSelectTab: (tab: AndroidTabId) => void;
  onRefreshSummary: () => void;
  onClose: () => void;
}

const DRAWER_ITEMS: { id: AndroidTabId; label: string; icon: typeof HardDrive }[] = [
  { id: "overview", label: "Overview", icon: HardDrive },
  { id: "analyzer", label: "Analyzer", icon: FolderSearch },
  { id: "cleanup", label: "Cleanup", icon: Sparkles },
  { id: "settings", label: "Settings", icon: Settings },
];

export function AndroidNavDrawer({
  open,
  dragProgress = null,
  activeTab,
  cleanupCount,
  version,
  loadingSummary,
  onSelectTab,
  onRefreshSummary,
  onClose,
}: AndroidNavDrawerProps) {
  const [rendered, setRendered] = useState(open);
  const [visible, setVisible] = useState(false);
  const [dragOffsetX, setDragOffsetX] = useState(0);
  const touchStartRef = useRef<{ x: number; y: number; t: number } | null>(null);

  const isEdgeDragging = dragProgress !== null && dragProgress > 0 && !open;

  useEffect(() => {
    if (open) {
      setRendered(true);
      setDragOffsetX(0);
      const raf = window.requestAnimationFrame(() => setVisible(true));
      return () => window.cancelAnimationFrame(raf);
    }
    setVisible(false);
    setDragOffsetX(0);
    const timer = window.setTimeout(() => setRendered(false), 260);
    return () => window.clearTimeout(timer);
  }, [open]);

  if (!rendered && !isEdgeDragging) return null;
  if (typeof document === "undefined") return null;

  const handleTouchStart = (e: React.TouchEvent<HTMLElement>) => {
    const t = e.touches[0];
    if (!t) return;
    touchStartRef.current = { x: t.clientX, y: t.clientY, t: performance.now() };
  };

  const handleTouchMove = (e: React.TouchEvent<HTMLElement>) => {
    const start = touchStartRef.current;
    const t = e.touches[0];
    if (!start || !t) return;
    const dx = t.clientX - start.x;
    const dy = Math.abs(t.clientY - start.y);
    if (dx < 0 && Math.abs(dx) > dy) {
      setDragOffsetX(Math.max(-300, dx));
    }
  };

  const handleTouchEnd = (e: React.TouchEvent<HTMLElement>) => {
    const start = touchStartRef.current;
    const changed = e.changedTouches[0];
    const dt = start ? Math.max(1, performance.now() - start.t) : 1000;
    const vx = start && changed ? (changed.clientX - start.x) / dt : 0;
    const shouldClose = dragOffsetX < -72 || vx < -0.45;
    touchStartRef.current = null;
    setDragOffsetX(0);
    if (shouldClose) {
      onClose();
    }
  };

  let translateStyle: string;
  let backdropOpacity: number;
  let disableTransition = false;

  if (isEdgeDragging) {
    const p = Math.max(0, Math.min(1, dragProgress ?? 0));
    translateStyle = `translateX(${((p - 1) * 100).toFixed(2)}%)`;
    backdropOpacity = p;
    disableTransition = true;
  } else if (visible) {
    const pctClose = Math.max(0, Math.min(1, -dragOffsetX / 280));
    translateStyle = `translateX(${dragOffsetX}px)`;
    backdropOpacity = 1 - pctClose;
    disableTransition = dragOffsetX !== 0;
  } else {
    translateStyle = "translateX(-100%)";
    backdropOpacity = 0;
  }

  return createPortal(
    <div
      data-swipe-block="true"
      data-android-overlay={open ? "true" : undefined}
      className="flex"
      style={{
        position: "fixed",
        inset: 0,
        width: "100vw",
        height: "100dvh",
        zIndex: 65,
        backgroundColor: "rgba(0, 0, 0, 0.54)",
        opacity: backdropOpacity,
        transition: disableTransition ? "none" : "opacity 240ms cubic-bezier(0.2, 0.8, 0.2, 1)",
        pointerEvents: isEdgeDragging ? "none" : "auto",
      }}
      onClick={onClose}
      role="dialog"
      aria-modal="true"
      aria-label="Navigation menu"
    >
      <aside
        className="w-[78vw] max-w-[300px] h-full flex flex-col shadow-2xl overflow-hidden"
        style={{
          backgroundColor: "var(--md-sys-color-surface-container-low)",
          paddingTop: "max(1rem, env(safe-area-inset-top))",
          paddingBottom: "max(1.25rem, env(safe-area-inset-bottom))",
          transform: translateStyle,
          willChange: "transform",
          transition: disableTransition
            ? "none"
            : "transform 240ms cubic-bezier(0.2, 0.8, 0.2, 1)",
        }}
        onClick={(e) => e.stopPropagation()}
        onTouchStart={handleTouchStart}
        onTouchMove={handleTouchMove}
        onTouchEnd={handleTouchEnd}
        onTouchCancel={handleTouchEnd}
      >
        {/* Header with Foldblock Logo + Version */}
        <div
          className="px-5 pt-2 pb-4 flex items-center justify-between gap-2"
          style={{ borderBottom: "1px solid var(--md-sys-color-outline-variant)" }}
        >
          <div className="flex items-center gap-3 min-w-0">
            <AppLogo size={34} />
            <div className="min-w-0">
              <div className="text-base font-semibold tracking-tight truncate">Foldblock</div>
              <div
                className="text-[11px] tabular-nums"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                v{version}
              </div>
            </div>
          </div>

          <button
            type="button"
            onClick={onClose}
            aria-label="Close navigation menu"
            className="w-8 h-8 rounded-full flex items-center justify-center shrink-0 cursor-pointer active:scale-95 transition-transform"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <X size={15} />
          </button>
        </div>

        {/* Destinations */}
        <nav className="flex-1 overflow-y-auto px-3 py-4 space-y-1.5" aria-label="Main navigation">
          {DRAWER_ITEMS.map((item) => {
            const Icon = item.icon;
            const active = activeTab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => {
                  onSelectTab(item.id);
                  onClose();
                }}
                className="w-full h-12 px-4 rounded-full flex items-center justify-between gap-3 text-sm font-medium cursor-pointer active:scale-[0.98] transition-all"
                style={{
                  backgroundColor: active
                    ? "var(--md-sys-color-secondary-container)"
                    : "transparent",
                  color: active
                    ? "var(--md-sys-color-on-secondary-container)"
                    : "var(--md-sys-color-on-surface)",
                }}
              >
                <span className="flex items-center gap-3.5">
                  <Icon size={19} strokeWidth={active ? 2.4 : 1.9} />
                  <span>{item.label}</span>
                </span>
                {item.id === "cleanup" && cleanupCount > 0 && (
                  <span
                    className="px-2 py-0.5 rounded-full text-[11px] font-semibold tabular-nums"
                    style={{
                      backgroundColor: "var(--md-sys-color-error-container)",
                      color: "var(--md-sys-color-on-error-container)",
                    }}
                  >
                    {cleanupCount > 99 ? "99+" : cleanupCount}
                  </span>
                )}
              </button>
            );
          })}
        </nav>

        {/* Footer */}
        <div
          className="px-4 pt-3"
          style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
        >
          <button
            type="button"
            disabled={loadingSummary}
            onClick={() => {
              onRefreshSummary();
              onClose();
            }}
            className="w-full h-10 px-4 rounded-full inline-flex items-center justify-center gap-2 text-xs font-medium cursor-pointer active:scale-95 transition-transform disabled:opacity-65"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-high)",
              color: "var(--md-sys-color-on-surface)",
            }}
          >
            <RefreshCw size={14} className={loadingSummary ? "animate-spin" : ""} />
            <span>{loadingSummary ? "Refreshing..." : "Refresh storage"}</span>
          </button>
        </div>
      </aside>
    </div>,
    document.body,
  );
}
