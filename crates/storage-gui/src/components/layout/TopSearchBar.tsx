import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowUpRight,
  Check,
  Maximize2,
  Minimize2,
  Minus,
  PanelRight,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import { useEffect, useState, type RefObject } from "react";
import type { UpdateCheckResult } from "../../api/types";
import { AppLogo } from "../common/AppLogo";
import { MorphingLoader } from "../m3/MorphingLoader";

interface TopSearchBarProps {
  searchQuery: string;
  onSearchChange: (q: string) => void;
  searchPlaceholder: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  isRefreshing: boolean;
  justRefreshed?: boolean;
  onRefresh: () => void;
  drawerOpen: boolean;
  hasDrawerContent: boolean;
  onToggleDrawer: () => void;
  updateStatus?: UpdateCheckResult | null;
  onOpenReleasePage?: (url: string) => void;
}

export function TopSearchBar({
  searchQuery,
  onSearchChange,
  searchPlaceholder,
  searchInputRef,
  isRefreshing,
  justRefreshed = false,
  onRefresh,
  drawerOpen,
  hasDrawerContent,
  onToggleDrawer,
  updateStatus,
  onOpenReleasePage,
}: TopSearchBarProps) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    let mounted = true;
    try {
      const win = getCurrentWindow();
      win
        .isMaximized()
        .then((val) => {
          if (mounted) setMaximized(val);
        })
        .catch(() => {});
    } catch {
      // Non-Tauri browser preview
    }
    return () => {
      mounted = false;
    };
  }, []);

  const handleMinimize = () => {
    try {
      void getCurrentWindow().minimize();
    } catch {
      // Ignore outside Tauri
    }
  };

  const handleToggleMaximize = () => {
    try {
      const win = getCurrentWindow();
      void win.toggleMaximize().then(() =>
        win.isMaximized().then((v) => setMaximized(v)).catch(() => {}),
      );
    } catch {
      // Ignore outside Tauri
    }
  };

  const handleClose = () => {
    try {
      void getCurrentWindow().close();
    } catch {
      // Ignore outside Tauri
    }
  };

  return (
    <header className="h-14 shrink-0 flex items-center justify-between gap-4 px-4 select-none">
      {/* Left Brand + Drag Handle */}
      <div
        data-tauri-drag-region
        className="flex items-center gap-3 min-w-[200px] py-1.5 cursor-default"
      >
        <div data-tauri-drag-region className="shrink-0 flex items-center">
          <AppLogo size={30} />
        </div>
        <span
          data-tauri-drag-region
          className="text-base font-semibold tracking-tight"
          style={{ color: "var(--md-sys-color-on-surface)" }}
        >
          Foldblock
        </span>
      </div>

      {/* Drag spacer */}
      <div data-tauri-drag-region className="flex-1 h-full max-w-[48px]" />

      {/* Center Search Pill */}
      <div
        className="flex-1 max-w-xl h-10 flex items-center gap-2.5 px-4 rounded-full transition-colors focus-within:ring-2"
        style={{
          backgroundColor: "var(--md-sys-color-surface-container-highest)",
          color: "var(--md-sys-color-on-surface)",
          outlineColor: "var(--md-sys-color-primary)",
        }}
      >
        <Search
          size={16}
          className="shrink-0"
          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
        />
        <input
          ref={searchInputRef}
          type="text"
          value={searchQuery}
          onChange={(e) => onSearchChange(e.target.value)}
          placeholder={searchPlaceholder}
          className="w-full bg-transparent text-sm focus:outline-none placeholder:opacity-65"
          style={{ color: "var(--md-sys-color-on-surface)" }}
        />
        {searchQuery ? (
          <button
            type="button"
            onClick={() => onSearchChange("")}
            aria-label="Clear search"
            className="p-1 rounded-full cursor-pointer hover:bg-[var(--md-sys-color-surface-container)]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <X size={14} />
          </button>
        ) : (
          <kbd
            className="hidden sm:inline-flex px-2 py-0.5 text-[11px] font-medium rounded-full shrink-0"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-low)",
              color: "var(--md-sys-color-on-surface-variant)",
            }}
          >
            Ctrl+K
          </kbd>
        )}
      </div>

      {/* Drag spacer */}
      <div data-tauri-drag-region className="flex-1 h-full max-w-[48px]" />

      {/* Right Status & Window Controls */}
      <div className="flex items-center gap-2 shrink-0">
        {updateStatus?.update_available &&
          updateStatus.latest_version &&
          updateStatus.release_url && (
            <button
              type="button"
              onClick={() => onOpenReleasePage?.(updateStatus.release_url!)}
              title={`Open Foldblock v${updateStatus.latest_version} release page`}
              className="h-8 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer transition-colors hover:brightness-110"
              style={{
                backgroundColor: "var(--md-sys-color-primary-container)",
                color: "var(--md-sys-color-on-primary-container)",
              }}
            >
              <span>Update v{updateStatus.latest_version} available</span>
              <ArrowUpRight size={13} />
            </button>
          )}

        {hasDrawerContent && (
          <button
            type="button"
            onClick={onToggleDrawer}
            title={drawerOpen ? "Hide Inspector" : "Show Inspector"}
            className="h-9 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer transition-colors"
            style={{
              backgroundColor: drawerOpen
                ? "var(--md-sys-color-secondary-container)"
                : "var(--md-sys-color-surface-container)",
              color: drawerOpen
                ? "var(--md-sys-color-on-secondary-container)"
                : "var(--md-sys-color-on-surface-variant)",
            }}
          >
            <PanelRight size={15} />
            <span className="hidden md:inline">Inspector</span>
          </button>
        )}

        <button
          type="button"
          onClick={onRefresh}
          disabled={isRefreshing}
          title="Refresh storage state"
          className="h-9 px-3.5 sm:min-w-[98px] justify-center rounded-full inline-flex items-center gap-2 text-xs font-medium cursor-pointer transition-colors duration-200 disabled:opacity-65"
          style={{
            backgroundColor:
              !isRefreshing && justRefreshed
                ? "var(--md-sys-color-secondary-container)"
                : "var(--md-sys-color-surface-container-high)",
            color:
              !isRefreshing && justRefreshed
                ? "var(--md-sys-color-on-secondary-container)"
                : "var(--md-sys-color-on-surface)",
          }}
        >
          {isRefreshing ? (
            <MorphingLoader size={18} label="Refreshing" />
          ) : justRefreshed ? (
            <Check size={14} />
          ) : (
            <RefreshCw size={14} />
          )}
          <span className="hidden sm:inline">
            {isRefreshing ? "Syncing" : justRefreshed ? "Updated" : "Refresh"}
          </span>
        </button>

        {/* Minimal Hyprland/Wayland Window Controls */}
        <div
          className="flex items-center gap-0.5 pl-1 ml-1 rounded-full p-0.5"
          style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
        >
          <button
            type="button"
            onClick={handleMinimize}
            aria-label="Minimize"
            className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-highest)]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <Minus size={14} />
          </button>
          <button
            type="button"
            onClick={handleToggleMaximize}
            aria-label={maximized ? "Restore window" : "Maximize window"}
            className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-highest)]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            {maximized ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
          </button>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Close"
            className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-error-container)] hover:text-[var(--md-sys-color-on-error-container)]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <X size={14} />
          </button>
        </div>
      </div>
    </header>
  );
}
