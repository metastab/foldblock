import { MotionConfig } from "framer-motion";
import { AlertCircle, CheckCircle2, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "./api/tauri";
import type {
  OverviewSnapshot,
  PolkitAuthPromptEvent,
  QueuedCleanupArtifact,
  UpdateCheckResult,
} from "./api/types";
import { PolkitAuthModal } from "./components/common/PolkitAuthModal";
import { NavRail, type NavTabId } from "./components/layout/NavRail";
import { ThemeModal } from "./components/layout/ThemeModal";
import { TopSearchBar } from "./components/layout/TopSearchBar";
import {
  ReducedMotionContext,
  applyM3DarkTheme,
  loadThemePreferences,
  normalizeHex,
  saveThemePreferences,
  useOsReducedMotion,
  type ThemePreferences,
} from "./theme/m3Theme";
import { AnalyzerView, type NotifyOptions } from "./views/AnalyzerView";
import { AppsView } from "./views/AppsView";
import { BtrfsView } from "./views/BtrfsView";
import { CleanupView } from "./views/CleanupView";
import { DevicesView } from "./views/DevicesView";
import { OverviewView } from "./views/OverviewView";
import { AndroidAppShell } from "./android/AndroidAppShell";

interface ToastMessage {
  id: number;
  kind: "success" | "error";
  text: string;
  durationMs?: number;
  undoAction?: { label: string; onClick: () => void };
}

const TAB_ORDER: NavTabId[] = [
  "overview",
  "devices",
  "btrfs",
  "cleanup",
  "analyzer",
  "apps",
];

const SEARCH_PLACEHOLDERS: Record<NavTabId, string> = {
  overview: "Search mounts, filesystems, or sources...",
  devices: "Search disks, partitions, labels, or mountpoints...",
  btrfs: "Search Btrfs subvolumes or Snapper snapshots...",
  cleanup: "Filter cleanup caches or target paths...",
  analyzer: "Filter scanned files and directories...",
  apps: "Search installed GUI, AUR, Flatpak, or local apps...",
};

export function App() {
  const [platform, setPlatform] = useState<"linux" | "windows" | "android">(() =>
    typeof navigator !== "undefined" && /android/i.test(navigator.userAgent)
      ? "android"
      : "linux",
  );
  const [activeTab, setActiveTab] = useState<NavTabId>("overview");
  const [searchQuery, setSearchQuery] = useState("");
  const [drawerOpen, setDrawerOpen] = useState(true);
  const [navExpanded, setNavExpanded] = useState<boolean>(() => {
    try {
      return localStorage.getItem("storagemgr.gui.navExpanded.v1") === "true";
    } catch {
      return false;
    }
  });
  const [refreshTick, setRefreshTick] = useState(0);
  const [overview, setOverview] = useState<OverviewSnapshot | null>(null);
  const [loadingOverview, setLoadingOverview] = useState(true);
  const [manualRefreshing, setManualRefreshing] = useState(false);
  const [justRefreshed, setJustRefreshed] = useState(false);
  const [cleanupCount, setCleanupCount] = useState(0);
  const [queuedArtifacts, setQueuedArtifacts] = useState<QueuedCleanupArtifact[]>([]);
  const [analyzerRequestedPath, setAnalyzerRequestedPath] = useState<string | null>(null);
  const [themeOpen, setThemeOpen] = useState(false);
  const [polkitPrompt, setPolkitPrompt] = useState<PolkitAuthPromptEvent | null>(null);
  const [prefs, setPrefs] = useState<ThemePreferences>(() => loadThemePreferences());
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const [updateStatus, setUpdateStatus] = useState<UpdateCheckResult | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);

  useEffect(() => {
    let cancelled = false;
    api
      .getCachedUpdateStatus()
      .then((cached) => {
        if (cancelled) return;
        setUpdateStatus(cached);
        const nowSecs = Math.floor(Date.now() / 1000);
        const isStale =
          cached.checked_at_unix === 0 || nowSecs - cached.checked_at_unix >= 86_400;
        if (cached.source !== "disabled" && isStale) {
          api
            .checkForUpdates(false)
            .then((fresh) => {
              if (!cancelled && fresh.source !== "offline") {
                setUpdateStatus(fresh);
              }
            })
            .catch(() => {});
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  const handleCheckForUpdates = useCallback(async () => {
    setCheckingUpdates(true);
    try {
      const [next] = await Promise.all([
        api.checkForUpdates(true),
        new Promise<void>((resolve) => window.setTimeout(resolve, 480)),
      ]);
      setUpdateStatus(next);
    } catch (err) {
      setUpdateStatus((prev) => ({
        current_version: prev?.current_version ?? "0.6.0",
        latest_version: null,
        release_url: null,
        update_available: false,
        checked_at_unix: Math.floor(Date.now() / 1000),
        source: "offline",
        message: String(err),
      }));
    } finally {
      setCheckingUpdates(false);
    }
  }, []);

  const handleOpenReleasePage = useCallback((url: string) => {
    api.openReleasePage(url).catch(() => {});
  }, []);

  useEffect(() => {
    api
      .getPlatform()
      .then((p) => {
        if (p === "windows" || p === "linux" || p === "android") {
          setPlatform(p);
          if (p === "windows") {
            setActiveTab((cur) => (cur === "btrfs" ? "overview" : cur));
          }
        }
      })
      .catch(() => {});
    api
      .getInitialScanPath()
      .then((initialPath) => {
        if (initialPath) {
          setAnalyzerRequestedPath(initialPath);
          setActiveTab("analyzer");
          setDrawerOpen(true);
        }
      })
      .catch(() => {});
  }, []);

  const hiddenTabs = useMemo<NavTabId[]>(
    () => (platform === "windows" ? ["btrfs"] : []),
    [platform],
  );
  const visibleTabOrder = useMemo(
    () => TAB_ORDER.filter((t) => !hiddenTabs.includes(t)),
    [hiddenTabs],
  );

  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const refreshFeedbackTimerRef = useRef<number | null>(null);
  const manualRefreshSeqRef = useRef(0);
  const osReducedMotion = useOsReducedMotion();
  const effectiveReducedMotion =
    prefs.reducedMotionOverride !== null
      ? prefs.reducedMotionOverride
      : osReducedMotion;

  useEffect(() => {
    applyM3DarkTheme(prefs.seedHex);
    saveThemePreferences(prefs);
  }, [prefs]);

  // Dynamic theme mode (default on desktop): sync from desktop wallpaper on launch & poll every 4s.
  useEffect(() => {
    if (platform === "android" || prefs.mode !== "dynamic") return;
    let cancelled = false;

    const syncDesktopSeed = async () => {
      try {
        const seed = await api.readSystemThemeSeed();
        if (cancelled || !seed) return;
        const normalized = normalizeHex(seed);
        setPrefs((cur) => {
          if (
            cur.mode !== "dynamic" ||
            cur.seedHex.toLowerCase() === normalized.toLowerCase()
          ) {
            return cur;
          }
          return { ...cur, seedHex: normalized, presetId: "wallpaper" };
        });
      } catch {
        // Ignore transient rewrite gaps while wallpaper engine writes color files
      }
    };

    void syncDesktopSeed();
    const interval = window.setInterval(() => {
      void syncDesktopSeed();
    }, 4000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
    };
  }, [prefs.mode]);

  const notify = useCallback(
    (
      kind: "success" | "error",
      text: string,
      opts?: NotifyOptions & { durationMs?: number },
    ) => {
      const id = Date.now();
      setToast({
        id,
        kind,
        text,
        durationMs: opts?.durationMs,
        undoAction: opts?.undoAction,
      });
    },
    [],
  );

  useEffect(() => {
    if (!toast) return;
    const duration = toast.durationMs ?? (toast.undoAction ? 7500 : 5200);
    const timer = window.setTimeout(() => {
      setToast((cur) => (cur?.id === toast.id ? null : cur));
    }, duration);
    return () => window.clearTimeout(timer);
  }, [toast]);

  useEffect(() => {
    return () => {
      if (refreshFeedbackTimerRef.current !== null) {
        window.clearTimeout(refreshFeedbackTimerRef.current);
      }
    };
  }, []);

  const loadOverview = useCallback(async (): Promise<OverviewSnapshot | null> => {
    setLoadingOverview(true);
    try {
      const snap = await api.getOverview();
      setOverview(snap);
      return snap;
    } catch (err) {
      notify("error", `Overview refresh failed: ${String(err)}`);
      return null;
    } finally {
      setLoadingOverview(false);
    }
  }, [notify]);

  useEffect(() => {
    if (platform === "android") return;
    let unlistenPrompt: (() => void) | undefined;
    let unlistenClosed: (() => void) | undefined;
    void api
      .onPolkitAuthPrompt((ev) => setPolkitPrompt(ev))
      .then((fn) => {
        unlistenPrompt = fn;
      });
    void api
      .onPolkitAuthClosed((closedId) =>
        setPolkitPrompt((cur) =>
          cur && (closedId === 0 || cur.request_id === closedId) ? null : cur,
        ),
      )
      .then((fn) => {
        unlistenClosed = fn;
      });
    return () => {
      unlistenPrompt?.();
      unlistenClosed?.();
    };
  }, [platform]);

  useEffect(() => {
    if (platform === "android") return;
    void loadOverview();
  }, [loadOverview, platform]);

  // Global keyboard shortcuts (Ctrl+K, 1-6 tabs, Esc, and mouse side button prevention)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        setNavExpanded((prev) => {
          const next = !prev;
          try {
            localStorage.setItem("storagemgr.gui.navExpanded.v1", String(next));
          } catch {}
          return next;
        });
        return;
      }

      if (e.key === "Escape") {
        if (polkitPrompt) {
          return;
        }
        if (themeOpen) {
          setThemeOpen(false);
        } else if (document.activeElement === searchInputRef.current && searchQuery) {
          setSearchQuery("");
        }
        return;
      }

      const target = e.target as HTMLElement | null;
      const inInput =
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        target?.isContentEditable;
      if (inInput || themeOpen || polkitPrompt !== null || e.ctrlKey || e.metaKey || e.altKey) {
        return;
      }

      if (e.key >= "1" && e.key <= "6") {
        const nextTab = visibleTabOrder[Number(e.key) - 1];
        if (nextTab) {
          e.preventDefault();
          setActiveTab(nextTab);
          setSearchQuery("");
        }
      }
    };

    const onPreventBrowserHistoryMouseNav = (e: MouseEvent) => {
      if (e.button === 3 || e.button === 4 || e.button === 8 || e.button === 9) {
        e.preventDefault();
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("mousedown", onPreventBrowserHistoryMouseNav, true);
    window.addEventListener("auxclick", onPreventBrowserHistoryMouseNav, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("mousedown", onPreventBrowserHistoryMouseNav, true);
      window.removeEventListener("auxclick", onPreventBrowserHistoryMouseNav, true);
    };
  }, [polkitPrompt, searchQuery, themeOpen, visibleTabOrder]);

  const handleAnalyzeMount = useCallback((mountPoint: string) => {
    setAnalyzerRequestedPath(mountPoint);
    setActiveTab("analyzer");
    setDrawerOpen(true);
  }, []);

  const handleSendToCleanup = useCallback(
    (items: QueuedCleanupArtifact[]) => {
      setQueuedArtifacts((prev) => {
        const byPath = new Map(prev.map((i) => [i.path, i]));
        for (const it of items) {
          byPath.set(it.path, it);
        }
        return Array.from(byPath.values());
      });
      notify(
        "success",
        `Queued ${items.length} folder(s) for cleanup`,
        {
          undoAction: {
            label: "Open Cleanup",
            onClick: () => setActiveTab("cleanup"),
          },
        },
      );
    },
    [notify],
  );

  const handleRefreshAll = useCallback(() => {
    if (manualRefreshing) return;
    const seq = ++manualRefreshSeqRef.current;
    if (refreshFeedbackTimerRef.current !== null) {
      window.clearTimeout(refreshFeedbackTimerRef.current);
      refreshFeedbackTimerRef.current = null;
    }
    setJustRefreshed(false);
    setManualRefreshing(true);
    setRefreshTick((t) => t + 1);

    const minSpinMs = effectiveReducedMotion ? 180 : 480;
    void Promise.all([
      loadOverview(),
      new Promise<void>((resolve) => {
        window.setTimeout(resolve, minSpinMs);
      }),
    ]).then(([snap]) => {
      if (manualRefreshSeqRef.current !== seq) return;
      setManualRefreshing(false);
      if (snap) {
        setJustRefreshed(true);
        notify(
          "success",
          `Refreshed (${snap.mounts.length} mounts, ${snap.devices.length} disks)`,
          { durationMs: 2400 },
        );
        refreshFeedbackTimerRef.current = window.setTimeout(() => {
          setJustRefreshed(false);
          refreshFeedbackTimerRef.current = null;
        }, 1500);
      }
    });
  }, [effectiveReducedMotion, loadOverview, manualRefreshing, notify]);

  const alertCount = useMemo(() => overview?.alerts.length ?? 0, [overview]);
  const desktopPlatform: "linux" | "windows" = platform === "windows" ? "windows" : "linux";

  if (platform === "android") {
    return (
      <ReducedMotionContext.Provider value={effectiveReducedMotion}>
        <MotionConfig reducedMotion={effectiveReducedMotion ? "always" : "never"}>
          <AndroidAppShell
            prefs={prefs}
            onUpdatePrefs={setPrefs}
            updateStatus={updateStatus}
            checkingUpdates={checkingUpdates}
            onCheckForUpdates={() => void handleCheckForUpdates()}
            onOpenReleasePage={handleOpenReleasePage}
          />
        </MotionConfig>
      </ReducedMotionContext.Provider>
    );
  }

  return (
    <ReducedMotionContext.Provider value={effectiveReducedMotion}>
      <MotionConfig reducedMotion={effectiveReducedMotion ? "always" : "never"}>
        <div
          className="w-screen h-screen flex flex-col overflow-hidden p-2 gap-1.5"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-lowest)",
            color: "var(--md-sys-color-on-surface)",
          }}
        >
          <TopSearchBar
            searchQuery={searchQuery}
            onSearchChange={setSearchQuery}
            searchPlaceholder={
              desktopPlatform === "windows" && activeTab === "apps"
                ? "Search installed Windows applications..."
                : SEARCH_PLACEHOLDERS[activeTab]
            }
            searchInputRef={searchInputRef}
            isRefreshing={loadingOverview || manualRefreshing}
            justRefreshed={justRefreshed}
            onRefresh={handleRefreshAll}
            drawerOpen={drawerOpen}
            hasDrawerContent
            onToggleDrawer={() => setDrawerOpen((d) => !d)}
            updateStatus={updateStatus}
            onOpenReleasePage={handleOpenReleasePage}
          />

          <div className="flex-1 min-h-0 flex gap-2 pr-1 pb-1">
            <NavRail
              activeTab={activeTab}
              hiddenTabs={hiddenTabs}
              expanded={navExpanded}
              onToggleExpanded={() => {
                setNavExpanded((prev) => {
                  const next = !prev;
                  try {
                    localStorage.setItem("storagemgr.gui.navExpanded.v1", String(next));
                  } catch {}
                  return next;
                });
              }}
              onSelectTab={(tab) => {
                setActiveTab(tab);
                setSearchQuery("");
              }}
              onOpenTheme={() => setThemeOpen(true)}
              themeMode={prefs.mode}
              alertCount={alertCount}
              cleanupCount={cleanupCount + queuedArtifacts.length}
            />

            <main
              className="flex-1 min-w-0 min-h-0 flex flex-col rounded-[26px] p-3"
              style={{ backgroundColor: "var(--md-sys-color-surface)" }}
            >
              {activeTab === "overview" && (
                <OverviewView
                  platform={desktopPlatform}
                  refreshTick={refreshTick}
                  overview={overview}
                  loading={loadingOverview}
                  searchQuery={searchQuery}
                  drawerOpen={drawerOpen}
                  onOpenDrawer={() => setDrawerOpen(true)}
                  onCloseDrawer={() => setDrawerOpen(false)}
                  onAnalyzeMount={handleAnalyzeMount}
                  onNavigateTab={setActiveTab}
                  onNotify={notify}
                />
              )}

              {activeTab === "devices" && (
                <DevicesView
                  platform={desktopPlatform}
                  refreshTick={refreshTick}
                  searchQuery={searchQuery}
                  drawerOpen={drawerOpen}
                  onOpenDrawer={() => setDrawerOpen(true)}
                  onCloseDrawer={() => setDrawerOpen(false)}
                  onAnalyzeMount={handleAnalyzeMount}
                  onNotify={notify}
                />
              )}

              {activeTab === "btrfs" && desktopPlatform !== "windows" && (
                <BtrfsView
                  refreshTick={refreshTick}
                  searchQuery={searchQuery}
                  drawerOpen={drawerOpen}
                  onOpenDrawer={() => setDrawerOpen(true)}
                  onCloseDrawer={() => setDrawerOpen(false)}
                  onNotify={notify}
                />
              )}

              {activeTab === "cleanup" && (
                <CleanupView
                  platform={desktopPlatform}
                  refreshTick={refreshTick}
                  searchQuery={searchQuery}
                  drawerOpen={drawerOpen}
                  queuedArtifacts={queuedArtifacts}
                  onRemoveQueuedArtifact={(p) =>
                    setQueuedArtifacts((prev) => prev.filter((x) => x.path !== p))
                  }
                  onOpenDrawer={() => setDrawerOpen(true)}
                  onCloseDrawer={() => setDrawerOpen(false)}
                  onPlanCountChange={(c) => setCleanupCount(c)}
                  onNotify={notify}
                />
              )}

              {activeTab === "analyzer" && (
                <AnalyzerView
                  platform={desktopPlatform}
                  mounts={overview?.mounts ?? []}
                  requestedPath={analyzerRequestedPath}
                  onClearRequestedPath={() => setAnalyzerRequestedPath(null)}
                  searchQuery={searchQuery}
                  drawerOpen={drawerOpen}
                  seedHex={prefs.seedHex}
                  onOpenDrawer={() => setDrawerOpen(true)}
                  onCloseDrawer={() => setDrawerOpen(false)}
                  onSendToCleanup={handleSendToCleanup}
                  onNotify={notify}
                />
              )}

              {activeTab === "apps" && (
                <AppsView
                  platform={desktopPlatform}
                  refreshTick={refreshTick}
                  searchQuery={searchQuery}
                  drawerOpen={drawerOpen}
                  onOpenDrawer={() => setDrawerOpen(true)}
                  onCloseDrawer={() => setDrawerOpen(false)}
                  onNotify={notify}
                />
              )}
            </main>
          </div>

          <ThemeModal
            platform={desktopPlatform}
            open={themeOpen}
            prefs={prefs}
            onUpdatePrefs={setPrefs}
            onClose={() => setThemeOpen(false)}
            updateStatus={updateStatus}
            checkingUpdates={checkingUpdates}
            onCheckForUpdates={() => void handleCheckForUpdates()}
            onOpenReleasePage={handleOpenReleasePage}
          />

          <PolkitAuthModal
            prompt={polkitPrompt}
            onSubmit={async (requestId, password) => {
              await api.submitPolkitAuth(requestId, password);
              setPolkitPrompt((cur) => (cur?.request_id === requestId ? null : cur));
            }}
          />

          {/* Floating Tonal Snackbar Notification with Optional Undo/Action */}
          {toast && (
            <div
              role="status"
              className="fixed bottom-5 right-5 z-50 max-w-md rounded-[20px] px-4 py-3 shadow-xl flex items-center gap-3 text-xs"
              style={{
                backgroundColor:
                  toast.kind === "error"
                    ? "var(--md-sys-color-error-container)"
                    : "var(--md-sys-color-surface-container-highest)",
                color:
                  toast.kind === "error"
                    ? "var(--md-sys-color-on-error-container)"
                    : "var(--md-sys-color-on-surface)",
              }}
            >
              {toast.kind === "error" ? (
                <AlertCircle size={16} className="shrink-0" />
              ) : (
                <CheckCircle2
                  size={16}
                  className="shrink-0"
                  style={{ color: "var(--md-sys-color-success)" }}
                />
              )}
              <span className="flex-1 selectable-text">{toast.text}</span>
              {toast.undoAction && (
                <button
                  type="button"
                  onClick={() => {
                    const act = toast.undoAction;
                    setToast(null);
                    act?.onClick();
                  }}
                  className="px-2.5 py-1 rounded-full font-semibold cursor-pointer shrink-0 transition-colors"
                  style={{
                    backgroundColor: "var(--md-sys-color-primary-container)",
                    color: "var(--md-sys-color-on-primary-container)",
                  }}
                >
                  {toast.undoAction.label}
                </button>
              )}
              <button
                type="button"
                onClick={() => setToast(null)}
                aria-label="Dismiss message"
                className="p-1 rounded-full cursor-pointer opacity-75 hover:opacity-100"
              >
                <X size={14} />
              </button>
            </div>
          )}
        </div>
      </MotionConfig>
    </ReducedMotionContext.Provider>
  );
}
export default App;
