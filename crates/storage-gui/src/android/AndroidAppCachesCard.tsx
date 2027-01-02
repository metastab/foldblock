import { AppWindow, ChevronRight, ExternalLink, Search, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../api/tauri";
import { SquircleButton } from "../components/m3/SquircleButton";
import { AndroidAppIcon } from "./AndroidMediaIcon";
import {
  type AndroidAppCacheEntry,
  type AndroidAppCachesResponse,
  formatBytesDecimalOrIec,
} from "./androidHelpers";

type AppSortKey = "cache" | "data" | "total";

interface AndroidAppCachesCardProps {
  active?: boolean;
  cachedData: AndroidAppCachesResponse | null;
  onDataChange: (next: AndroidAppCachesResponse) => void;
  refreshSignal: number;
  onNotify: (kind: "success" | "error", text: string) => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

const PREVIEW_LIMIT = 8;

function appTotalBytes(app: AndroidAppCacheEntry): number {
  return app.cacheBytes + app.dataBytes + app.appBytes;
}

export function AndroidAppCachesCard({
  active = true,
  cachedData,
  onDataChange,
  refreshSignal,
  onNotify,
  onRegisterBackHandler,
}: AndroidAppCachesCardProps) {
  const [loading, setLoading] = useState(active && cachedData === null);
  const [sheetOpen, setSheetOpen] = useState(false);
  const [allApps, setAllApps] = useState<AndroidAppCacheEntry[] | null>(null);
  const [loadingAll, setLoadingAll] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [sortBy, setSortBy] = useState<AppSortKey>("cache");
  const lastRefreshSignalRef = useRef(refreshSignal);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadPreview = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.androidGetTopAppCaches(PREVIEW_LIMIT);
      if (mountedRef.current) {
        onDataChange(res);
      }
    } catch {
      if (mountedRef.current) {
        onDataChange({ apps: [], hasUsageStats: false, statsSupported: false, totalApps: 0 });
      }
    } finally {
      if (mountedRef.current) {
        setLoading(false);
      }
    }
  }, [onDataChange]);

  // Defer initial fetch past first paint and skip re-querying if cached data is already present.
  useEffect(() => {
    const refreshRequested = refreshSignal !== lastRefreshSignalRef.current;
    lastRefreshSignalRef.current = refreshSignal;
    if (!active && !refreshRequested) return;
    if (!refreshRequested && cachedData !== null) {
      setLoading(false);
      return;
    }

    let cancelled = false;
    let timer: number | null = null;
    const raf = window.requestAnimationFrame(() => {
      timer = window.setTimeout(() => {
        if (!cancelled) {
          void loadPreview();
        }
      }, 0);
    });
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(raf);
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [active, cachedData, loadPreview, refreshSignal]);

  // Re-check Usage Access when returning from Android Settings (only if not granted yet).
  useEffect(() => {
    const onVis = () => {
      if (document.visibilityState === "visible" && !cachedData?.hasUsageStats) {
        void loadPreview();
      }
    };
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, [cachedData?.hasUsageStats, loadPreview]);

  useEffect(() => {
    if (!onRegisterBackHandler) return;
    if (sheetOpen) {
      onRegisterBackHandler(() => {
        setSheetOpen(false);
        return true;
      });
    } else {
      onRegisterBackHandler(null);
    }
    return () => onRegisterBackHandler(null);
  }, [sheetOpen, onRegisterBackHandler]);

  const handleRequestUsageAccess = async () => {
    try {
      await api.androidRequestUsageStatsAccess();
    } catch (err) {
      onNotify("error", `Could not open Usage Access settings: ${String(err)}`);
    }
  };

  const handleOpenAppInfo = async (pkg: string) => {
    try {
      await api.androidOpenAppInfo(pkg);
    } catch (err) {
      onNotify("error", `Could not open App Info: ${String(err)}`);
    }
  };

  const handleOpenAllSheet = async () => {
    setSheetOpen(true);
    setLoadingAll(true);
    try {
      const res = await api.androidGetTopAppCaches(0);
      if (!mountedRef.current) return;
      setAllApps(res.apps);
      onDataChange({
        apps: cachedData?.apps.length ? cachedData.apps : res.apps.slice(0, PREVIEW_LIMIT),
        hasUsageStats: res.hasUsageStats,
        statsSupported: res.statsSupported,
        totalApps: res.totalApps,
      });
    } catch (err) {
      onNotify("error", `Could not load installed apps: ${String(err)}`);
    } finally {
      if (mountedRef.current) {
        setLoadingAll(false);
      }
    }
  };

  const data = cachedData;
  const showSizes = Boolean(data?.hasUsageStats && data?.statsSupported);

  const filteredSheetApps = useMemo(() => {
    const base = allApps ?? data?.apps ?? [];
    const q = searchQuery.trim().toLowerCase();
    const filtered = q
      ? base.filter(
          (a) =>
            a.appName.toLowerCase().includes(q) || a.packageName.toLowerCase().includes(q),
        )
      : base;

    return [...filtered].sort((a, b) => {
      if (!showSizes) {
        return a.appName.localeCompare(b.appName);
      }
      if (sortBy === "data") return b.dataBytes - a.dataBytes || a.appName.localeCompare(b.appName);
      if (sortBy === "total") {
        return appTotalBytes(b) - appTotalBytes(a) || a.appName.localeCompare(b.appName);
      }
      return b.cacheBytes - a.cacheBytes || a.appName.localeCompare(b.appName);
    });
  }, [allApps, data?.apps, searchQuery, showSizes, sortBy]);

  return (
    <>
      <section
        className="rounded-[26px] p-4 space-y-3"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
      >
        <div className="space-y-1">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <AppWindow size={16} style={{ color: "var(--md-sys-color-primary)" }} />
              <h2 className="text-sm font-semibold">App Caches</h2>
            </div>
            {data && data.totalApps > 0 && (
              <span
                className="text-[11px] tabular-nums"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {data.totalApps} apps
              </span>
            )}
          </div>
          <p className="text-[11px] leading-snug" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
            Android blocks apps from clearing other apps&apos; caches automatically. Tap an app to open its Storage &amp; cache screen.
          </p>
        </div>

        {loading && (
          <div className="space-y-1.5" aria-busy="true" aria-label="Loading installed apps">
            {[0, 1, 2].map((idx) => (
              <div
                key={idx}
                className="h-12 rounded-2xl animate-pulse"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
              />
            ))}
          </div>
        )}

        {!loading && !data?.hasUsageStats && (
          <div className="space-y-2.5">
            <SquircleButton
              variant="tonal"
              size="sm"
              onClick={() => void handleRequestUsageAccess()}
              className="w-full justify-center"
            >
              Show cache sizes
            </SquircleButton>
            {data && data.apps.length > 0 && (
              <div className="space-y-1.5">
                <div
                  className="text-[10px] font-medium uppercase tracking-wide px-1"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  Open App Info
                </div>
                {data.apps.slice(0, 5).map((app) => (
                  <button
                    key={app.packageName}
                    type="button"
                    onClick={() => void handleOpenAppInfo(app.packageName)}
                    className="w-full rounded-2xl px-3 py-2 flex items-center justify-between gap-2 text-left cursor-pointer active:scale-[0.99] transition-transform"
                    style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      <AndroidAppIcon packageName={app.packageName} size={32} />
                      <div className="min-w-0">
                        <div className="text-xs font-medium truncate">{app.appName}</div>
                        <div
                          className="text-[10px] truncate"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          {app.packageName}
                        </div>
                      </div>
                    </div>
                    <span
                      className="text-[11px] font-medium inline-flex items-center gap-1 shrink-0"
                      style={{ color: "var(--md-sys-color-primary)" }}
                    >
                      Open
                      <ExternalLink size={11} />
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

        {!loading && data?.hasUsageStats && (
          <div className="space-y-1.5">
            {!data.statsSupported && (
              <div
                className="text-[11px] rounded-xl px-3 py-2"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-high)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                Cache sizes aren&apos;t reported by this Android build. Tap an app to check Storage &amp; cache directly.
              </div>
            )}

            {data.apps.map((app) => (
              <div
                key={app.packageName}
                className="rounded-2xl px-3 py-2.5 flex items-center justify-between gap-2"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
              >
                <div className="flex items-center gap-2.5 min-w-0 flex-1">
                  <AndroidAppIcon packageName={app.packageName} size={34} />
                  <div className="min-w-0 flex-1">
                    <div className="text-xs font-medium truncate">
                      {app.appName}
                      {showSizes ? (
                        <span
                          className="font-semibold tabular-nums"
                          style={{ color: "var(--md-sys-color-primary)" }}
                        >
                          {" "}· {formatBytesDecimalOrIec(app.cacheBytes)}
                        </span>
                      ) : null}
                    </div>
                    <div
                      className="text-[10px] truncate tabular-nums"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {showSizes
                        ? `Data ${formatBytesDecimalOrIec(app.dataBytes)} · Total ${formatBytesDecimalOrIec(appTotalBytes(app))}`
                        : app.packageName}
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void handleOpenAppInfo(app.packageName)}
                  className="h-8 px-3 rounded-full text-[11px] font-medium cursor-pointer shrink-0 active:scale-95 transition-transform"
                  style={{
                    backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    color: "var(--md-sys-color-on-surface)",
                  }}
                >
                  Open
                </button>
              </div>
            ))}
          </div>
        )}

        {!loading && data && data.totalApps > 0 && (
          <button
            type="button"
            onClick={() => void handleOpenAllSheet()}
            className="w-full h-9 rounded-full flex items-center justify-center gap-1 text-xs font-medium cursor-pointer active:scale-[0.99] transition-transform"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-high)",
              color: "var(--md-sys-color-primary)",
            }}
          >
            <span>Show all apps</span>
            <ChevronRight size={14} />
          </button>
        )}
      </section>

      {sheetOpen &&
        typeof document !== "undefined" &&
        createPortal(
          <div
            data-swipe-block="true"
            data-android-overlay="true"
            style={{
              position: "fixed",
              inset: 0,
              width: "100vw",
              height: "100dvh",
              zIndex: 70,
              backgroundColor: "rgba(0, 0, 0, 0.52)",
            }}
            onClick={() => setSheetOpen(false)}
            role="dialog"
            aria-modal="true"
            aria-label="All Apps"
          >
            <div
              className="rounded-t-[28px] flex flex-col overflow-hidden shadow-2xl"
              style={{
                position: "fixed",
                left: 0,
                right: 0,
                bottom: 0,
                width: "100%",
                maxWidth: "100vw",
                boxSizing: "border-box",
                maxHeight: "82dvh",
                backgroundColor: "var(--md-sys-color-surface-container-low)",
                paddingBottom: "max(1rem, env(safe-area-inset-bottom))",
              }}
              onClick={(e) => e.stopPropagation()}
            >
              <div className="shrink-0 px-4 pt-3 pb-2 space-y-2.5">
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-sm font-semibold">All Apps ({filteredSheetApps.length})</h3>
                <button
                  type="button"
                  onClick={() => setSheetOpen(false)}
                  aria-label="Close app list"
                  className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer"
                  style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
                >
                  <X size={15} />
                </button>
              </div>

              <div
                className="h-9 px-3 rounded-full flex items-center gap-2"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
              >
                <Search size={14} style={{ color: "var(--md-sys-color-on-surface-variant)" }} />
                <input
                  type="text"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Search apps or package name"
                  className="flex-1 bg-transparent outline-none text-xs"
                  style={{ color: "var(--md-sys-color-on-surface)" }}
                />
                {searchQuery && (
                  <button
                    type="button"
                    onClick={() => setSearchQuery("")}
                    aria-label="Clear search"
                    className="cursor-pointer"
                  >
                    <X size={13} />
                  </button>
                )}
              </div>

              {showSizes && (
                <div className="flex items-center gap-1.5">
                  {(
                    [
                      { id: "cache", label: "Cache" },
                      { id: "data", label: "Data" },
                      { id: "total", label: "Total" },
                    ] as const
                  ).map((opt) => {
                    const active = sortBy === opt.id;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => setSortBy(opt.id)}
                        className="h-7 px-3 rounded-full text-[11px] font-medium cursor-pointer"
                        style={{
                          backgroundColor: active
                            ? "var(--md-sys-color-primary)"
                            : "var(--md-sys-color-surface-container-high)",
                          color: active
                            ? "var(--md-sys-color-on-primary)"
                            : "var(--md-sys-color-on-surface-variant)",
                        }}
                      >
                        {opt.label}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            <div className="flex-1 min-h-0 overflow-y-auto px-4 pb-3 space-y-1.5">
              {loadingAll ? (
                <div
                  className="py-10 text-center text-xs"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  Loading apps...
                </div>
              ) : filteredSheetApps.length === 0 ? (
                <div
                  className="py-10 text-center text-xs"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  No matching apps.
                </div>
              ) : (
                filteredSheetApps.map((app) => (
                  <div
                    key={app.packageName}
                    className="rounded-2xl px-3 py-2.5 flex items-center justify-between gap-2"
                    style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
                  >
                    <div className="flex items-center gap-2.5 min-w-0 flex-1">
                      <AndroidAppIcon packageName={app.packageName} size={34} />
                      <div className="min-w-0 flex-1">
                        <div className="text-xs font-medium truncate">
                          {app.appName}
                          {showSizes ? (
                            <span
                              className="font-semibold tabular-nums"
                              style={{ color: "var(--md-sys-color-primary)" }}
                            >
                              {" "}· {formatBytesDecimalOrIec(
                                sortBy === "data"
                                  ? app.dataBytes
                                  : sortBy === "total"
                                    ? appTotalBytes(app)
                                    : app.cacheBytes,
                              )}
                            </span>
                          ) : null}
                        </div>
                        <div
                          className="text-[10px] truncate tabular-nums"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          {showSizes
                            ? `Cache ${formatBytesDecimalOrIec(app.cacheBytes)} · Data ${formatBytesDecimalOrIec(app.dataBytes)}`
                            : app.packageName}
                        </div>
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleOpenAppInfo(app.packageName)}
                      className="h-8 px-3 rounded-full text-[11px] font-medium cursor-pointer shrink-0 active:scale-95 transition-transform"
                      style={{
                        backgroundColor: "var(--md-sys-color-surface-container-highest)",
                        color: "var(--md-sys-color-on-surface)",
                      }}
                    >
                      Open
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>,
          document.body,
        )}
    </>
  );
}
