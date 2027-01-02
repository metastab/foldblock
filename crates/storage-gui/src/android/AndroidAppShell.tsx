import { AlertCircle, CheckCircle2, Menu, Search, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../api/tauri";
import type { ScanReport, UpdateCheckResult } from "../api/types";
import { type ThemePreferences } from "../theme/m3Theme";
import { AndroidAnalyzerView } from "./AndroidAnalyzerView";
import {
  type AndroidCategoryId,
  type AndroidFileCategoryId,
  buildAndroidFileIndex,
  computeClampedCategoryEntries,
} from "./androidCategories";
import { AndroidCategoryFilesSheet } from "./AndroidCategoryFilesSheet";
import { AndroidCleanupView } from "./AndroidCleanupView";
import {
  ANDROID_PRIMARY_ROOT,
  type AndroidAppCachesResponse,
  type AndroidDuplicateReport,
  type AndroidJunkReport,
  type AndroidMediaStoreOverview,
  type AndroidRecentFile,
  type AndroidStorageSummary,
  type AndroidTabId,
} from "./androidHelpers";
import { AndroidNavDrawer } from "./AndroidNavDrawer";
import { AndroidOverviewView } from "./AndroidOverviewView";
import { AndroidPermissionGate } from "./AndroidPermissionGate";
import { AndroidSearchOverlay } from "./AndroidSearchOverlay";
import { AndroidSettingsView } from "./AndroidSettingsView";

export interface AndroidCleanupCache {
  junkReport: AndroidJunkReport | null;
  dupReport: AndroidDuplicateReport | null;
  appCaches: AndroidAppCachesResponse | null;
  selectedJunkPaths: Set<string>;
  selectedDupPaths: Set<string>;
  keepByHash: Record<string, string>;
}

declare global {
  interface Window {
    __FOLDBLOCK_ON_BACK__?: () => boolean;
    __FOLDBLOCK_ON_RESUME__?: () => void;
  }
}

const TAB_ORDER: readonly AndroidTabId[] = [
  "overview",
  "analyzer",
  "cleanup",
  "settings",
] as const;

const AXIS_LOCK_PX = 8;
const EDGE_SWIPE_ZONE_PX = 28;
const DRAWER_MAX_WIDTH_PX = 300;
const PAGER_SNAP_RATIO = 0.25;
const DRAWER_SNAP_RATIO = 0.35;
const FLING_VELOCITY_PX_MS = 0.35;

interface GestureState {
  startX: number;
  startY: number;
  startTime: number;
  lastX: number;
  fromEdge: boolean;
  inHorizScroll: boolean;
  inRecentCarousel: boolean;
  recentAtStart: boolean;
  axis: "none" | "v" | "h" | "blocked";
  mode: "none" | "pager" | "drawer";
  drawerProgress: number;
  pagerDx: number;
}

interface AndroidAppShellProps {
  prefs: ThemePreferences;
  onUpdatePrefs: (next: ThemePreferences) => void;
  updateStatus: UpdateCheckResult | null;
  checkingUpdates: boolean;
  onCheckForUpdates: () => void;
  onOpenReleasePage: (url: string) => void;
}

interface ToastMsg {
  id: number;
  kind: "success" | "error";
  text: string;
}

export function AndroidAppShell({
  prefs,
  onUpdatePrefs,
  updateStatus,
  checkingUpdates,
  onCheckForUpdates,
  onOpenReleasePage,
}: AndroidAppShellProps) {
  const [permissionGranted, setPermissionGranted] = useState<boolean | null>(null);
  const [checkingPerm, setCheckingPerm] = useState(false);
  const [activeTab, setActiveTab] = useState<AndroidTabId>("overview");
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [drawerDragProgress, setDrawerDragProgress] = useState<number | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [activeCategory, setActiveCategory] = useState<AndroidFileCategoryId | null>(null);
  const [scrollToAppCachesSignal, setScrollToAppCachesSignal] = useState(0);

  const [summary, setSummary] = useState<AndroidStorageSummary | null>(null);
  const [loadingSummary, setLoadingSummary] = useState(false);
  const [bgSyncing, setBgSyncing] = useState(false);
  const [lastReport, setLastReport] = useState<ScanReport | null>(null);
  const [liveMediaStore, setLiveMediaStore] = useState<AndroidMediaStoreOverview | null>(null);
  const [recentFiles, setRecentFiles] = useState<AndroidRecentFile[]>([]);
  const [deletedPaths, setDeletedPaths] = useState<Set<string>>(() => new Set());
  const [appsSummary, setAppsSummary] = useState<AndroidAppCachesResponse | null>(null);

  const [analyzerRequestedPath, setAnalyzerRequestedPath] = useState<string | null>(null);
  const [cleanupCount, setCleanupCount] = useState(0);
  const [cleanupCache, setCleanupCache] = useState<AndroidCleanupCache>({
    junkReport: null,
    dupReport: null,
    appCaches: null,
    selectedJunkPaths: new Set(),
    selectedDupPaths: new Set(),
    keepByHash: {},
  });
  const [autoScanSignal, setAutoScanSignal] = useState(0);
  const [toast, setToast] = useState<ToastMsg | null>(null);

  const overviewBackRef = useRef<(() => boolean) | null>(null);
  const analyzerBackRef = useRef<(() => boolean) | null>(null);
  const cleanupBackRef = useRef<(() => boolean) | null>(null);
  const settingsBackRef = useRef<(() => boolean) | null>(null);
  const searchBackHandlerRef = useRef<(() => boolean) | null>(null);
  const categoryBackHandlerRef = useRef<(() => boolean) | null>(null);

  const refreshingRef = useRef(false);
  const bgSyncingRef = useRef(false);
  const liveQueryingRef = useRef(false);
  const bootedRef = useRef(false);
  const mountedRef = useRef(true);
  const trackRef = useRef<HTMLDivElement | null>(null);
  const gestureRef = useRef<GestureState | null>(null);

  const activeTabIndex = TAB_ORDER.indexOf(activeTab);

  // Scope CSS scrollbar hiding strictly to Android WebView so desktop keeps native/styled scrollbars.
  useEffect(() => {
    mountedRef.current = true;
    document.documentElement.classList.add("foldblock-android");
    return () => {
      mountedRef.current = false;
      document.documentElement.classList.remove("foldblock-android");
    };
  }, []);

  // Keep pager track snapped to activeTab whenever state changes outside an active drag.
  useEffect(() => {
    const el = trackRef.current;
    if (!el) return;
    el.style.transition = "transform 240ms cubic-bezier(0.2, 0.8, 0.2, 1)";
    el.style.transform = `translate3d(${-(activeTabIndex * 25)}%, 0, 0)`;
  }, [activeTabIndex]);

  const notify = useCallback((kind: "success" | "error", text: string) => {
    setToast({ id: Date.now(), kind, text });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = window.setTimeout(() => setToast(null), 4800);
    return () => window.clearTimeout(t);
  }, [toast]);

  // Fast Kotlin MediaStore query (~20–80 ms) for instant Recent & Categories on launch and onResume.
  const refreshLiveMediaStore = useCallback(async () => {
    if (liveQueryingRef.current) return;
    liveQueryingRef.current = true;
    try {
      const overview = await api.androidGetMediaStoreOverview(20);
      if (!mountedRef.current || !overview) return;
      setLiveMediaStore(overview);
      setRecentFiles(overview.recentFiles ?? []);
    } catch {
      // Fallback gracefully to Rust-indexed recent files if MediaStore is unavailable.
    } finally {
      liveQueryingRef.current = false;
    }
  }, []);

  // Fallback recent list from the cached Rust scan index whenever MediaStore hasn't returned entries yet.
  useEffect(() => {
    if (!lastReport) return;
    setDeletedPaths(new Set());
    if (liveMediaStore && liveMediaStore.recentFiles.length > 0) return;
    let cancelled = false;
    void api
      .androidGetRecentFiles(20)
      .then((items) => {
        if (!cancelled && items.length > 0) {
          setRecentFiles((prev) => (prev.length > 0 ? prev : items));
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [lastReport, liveMediaStore]);

  // Lazily fetch total installed app storage (appBytes + dataBytes + cacheBytes) past first paint.
  const loadAppsSummary = useCallback(async () => {
    try {
      const res = await api.androidGetTopAppCaches(0);
      if (mountedRef.current) setAppsSummary(res);
    } catch {
      // Leave null; Apps tile gracefully displays "—" / "Tap to inspect".
    }
  }, []);

  const checkPermission = useCallback(async () => {
    setCheckingPerm(true);
    try {
      const granted = await api.androidHasAllFilesAccess();
      if (mountedRef.current) setPermissionGranted(granted);
    } catch {
      if (mountedRef.current) setPermissionGranted(false);
    } finally {
      if (mountedRef.current) setCheckingPerm(false);
    }
  }, []);

  const refreshSummary = useCallback(
    async (manual = false) => {
      if (refreshingRef.current) return;
      refreshingRef.current = true;
      setLoadingSummary(true);
      try {
        const minSpin = manual
          ? new Promise<void>((resolve) => window.setTimeout(resolve, 500))
          : Promise.resolve();
        const [s] = await Promise.all([api.androidGetStorageSummary(), minSpin]);
        if (mountedRef.current) setSummary(s);
        if (manual) {
          void refreshLiveMediaStore();
          void loadAppsSummary();
          notify("success", "Storage summary refreshed");
        }
      } catch (err) {
        if (manual) {
          await new Promise<void>((resolve) => window.setTimeout(resolve, 300));
        }
        notify("error", `Storage summary unavailable: ${String(err)}`);
      } finally {
        refreshingRef.current = false;
        if (mountedRef.current) setLoadingSummary(false);
      }
    },
    [loadAppsSummary, notify, refreshLiveMediaStore],
  );

  // Silent background Rust reconciliation — keeps UI responsive & morphs Refresh button while syncing.
  const runBackgroundSync = useCallback(async () => {
    if (bgSyncingRef.current) return;
    bgSyncingRef.current = true;
    if (mountedRef.current) setBgSyncing(true);
    try {
      const res = await api.startAnalyze(ANDROID_PRIMARY_ROOT, {
        one_file_system: true,
        apparent_size: false,
        excludes: [],
        force_refresh: true,
        scan_mode: "walker",
      });
      const cancelled = Boolean(
        res.fallback_reason && res.fallback_reason.toLowerCase().includes("cancelled"),
      );
      if (mountedRef.current && !cancelled) {
        setLastReport(res);
      }
    } catch {
      // Silent background sync must never disrupt the user; manual Rescan surfaces errors.
    } finally {
      bgSyncingRef.current = false;
      if (mountedRef.current) setBgSyncing(false);
    }
  }, []);

  // Hybrid Instant Launch:
  // 1) StatFs + live Kotlin MediaStore + StorageStatsManager (Apps) in parallel
  // 2) Immediately hydrate Analyzer & Search from persisted Rust binary snapshot
  // 3) Past first paint, run silent background Rust reconciliation
  useEffect(() => {
    if (permissionGranted !== true || bootedRef.current) return;
    bootedRef.current = true;

    void refreshSummary(false);
    void refreshLiveMediaStore();

    let cancelled = false;
    let appsTimer: number | null = null;
    let syncTimer: number | null = null;

    void api
      .androidLoadScanSnapshot()
      .then((snap) => {
        if (!cancelled && snap) {
          setLastReport((prev) => prev ?? snap);
        }
      })
      .catch(() => {});

    const raf = window.requestAnimationFrame(() => {
      appsTimer = window.setTimeout(() => {
        if (!cancelled) void loadAppsSummary();
      }, 90);
      syncTimer = window.setTimeout(() => {
        if (!cancelled) void runBackgroundSync();
      }, 260);
    });

    return () => {
      cancelled = true;
      window.cancelAnimationFrame(raf);
      if (appsTimer !== null) window.clearTimeout(appsTimer);
      if (syncTimer !== null) window.clearTimeout(syncTimer);
    };
  }, [loadAppsSummary, permissionGranted, refreshLiveMediaStore, refreshSummary, runBackgroundSync]);

  // Re-check permissions + refresh live MediaStore & storage summary on every app resume.
  const handleResume = useCallback(() => {
    void checkPermission();
    if (permissionGranted === true) {
      void refreshLiveMediaStore();
      void refreshSummary(false);
      if (!appsSummary?.hasUsageStats) {
        void loadAppsSummary();
      }
    }
  }, [appsSummary?.hasUsageStats, checkPermission, loadAppsSummary, permissionGranted, refreshLiveMediaStore, refreshSummary]);

  useEffect(() => {
    void checkPermission();
    window.__FOLDBLOCK_ON_RESUME__ = handleResume;
    const onVis = () => {
      if (document.visibilityState === "visible") {
        handleResume();
      }
    };
    document.addEventListener("visibilitychange", onVis);
    return () => {
      document.removeEventListener("visibilitychange", onVis);
      delete window.__FOLDBLOCK_ON_RESUME__;
    };
  }, [checkPermission, handleResume]);

  const rawFileIndex = useMemo(() => buildAndroidFileIndex(lastReport), [lastReport]);

  const fileIndex = useMemo(() => {
    if (deletedPaths.size === 0) return rawFileIndex;
    const filterList = (list: typeof rawFileIndex.allFiles) =>
      list.filter((f) => !deletedPaths.has(f.path));
    const downloads = filterList(rawFileIndex.byCategory.downloads);
    const images = filterList(rawFileIndex.byCategory.images);
    const videos = filterList(rawFileIndex.byCategory.videos);
    const audio = filterList(rawFileIndex.byCategory.audio);
    const documents = filterList(rawFileIndex.byCategory.documents);
    const sum = (list: typeof rawFileIndex.allFiles) =>
      list.reduce((s, f) => s + f.sizeBytes, 0);
    return {
      allFiles: filterList(rawFileIndex.allFiles),
      byCategory: { downloads, images, videos, audio, documents },
      categoryBytes: {
        downloads: sum(downloads),
        images: sum(images),
        videos: sum(videos),
        audio: sum(audio),
        documents: sum(documents),
      },
    };
  }, [deletedPaths, rawFileIndex]);

  const visibleRecentFiles = useMemo(
    () =>
      deletedPaths.size === 0
        ? recentFiles
        : recentFiles.filter((f) => !deletedPaths.has(f.path)),
    [deletedPaths, recentFiles],
  );

  const effectiveAppsSummary = appsSummary ?? cleanupCache.appCaches;

  const categoryEntries = useMemo(
    () =>
      computeClampedCategoryEntries(
        fileIndex,
        lastReport !== null,
        effectiveAppsSummary,
        liveMediaStore,
      ),
    [effectiveAppsSummary, fileIndex, lastReport, liveMediaStore],
  );

  const handleFileDeleted = useCallback(
    (path: string) => {
      setDeletedPaths((prev) => {
        const next = new Set(prev);
        next.add(path);
        return next;
      });
      setRecentFiles((prev) => prev.filter((f) => f.path !== path));
      void refreshLiveMediaStore();
    },
    [refreshLiveMediaStore],
  );

  const handleStartScan = useCallback(() => {
    setAutoScanSignal((n) => n + 1);
    setActiveTab("analyzer");
  }, []);

  const handleRevealInAnalyzer = useCallback((path: string) => {
    setAnalyzerRequestedPath(path);
    setActiveTab("analyzer");
  }, []);

  const handleSelectCategory = useCallback((id: AndroidCategoryId) => {
    if (id === "apps") {
      setActiveTab("cleanup");
      setScrollToAppCachesSignal((n) => n + 1);
      return;
    }
    setActiveCategory(id);
  }, []);

  const handleManualRefreshAll = useCallback(() => {
    void refreshSummary(true);
    if (!bgSyncingRef.current) {
      void runBackgroundSync();
    }
  }, [refreshSummary, runBackgroundSync]);

  // Hardware back button priority stack (per-tab ref slots so mounted pager tabs never collide).
  useEffect(() => {
    window.__FOLDBLOCK_ON_BACK__ = () => {
      if (drawerOpen) {
        setDrawerOpen(false);
        return true;
      }
      if (searchOpen && searchBackHandlerRef.current && searchBackHandlerRef.current()) {
        return true;
      }
      if (activeCategory && categoryBackHandlerRef.current && categoryBackHandlerRef.current()) {
        return true;
      }
      const tabRef =
        activeTab === "overview"
          ? overviewBackRef
          : activeTab === "analyzer"
            ? analyzerBackRef
            : activeTab === "cleanup"
              ? cleanupBackRef
              : settingsBackRef;
      if (tabRef.current && tabRef.current()) {
        return true;
      }
      if (activeTab !== "overview") {
        setActiveTab("overview");
        return true;
      }
      return false;
    };
    return () => {
      delete window.__FOLDBLOCK_ON_BACK__;
    };
  }, [activeCategory, activeTab, drawerOpen, searchOpen]);

  const requestAllFiles = useCallback(() => {
    void api.androidRequestAllFilesAccess().catch((err) => {
      notify("error", `Could not open Android Settings: ${String(err)}`);
    });
  }, [notify]);

  const setOverviewBack = useCallback((fn: (() => boolean) | null) => {
    overviewBackRef.current = fn;
  }, []);
  const setAnalyzerBack = useCallback((fn: (() => boolean) | null) => {
    analyzerBackRef.current = fn;
  }, []);
  const setCleanupBack = useCallback((fn: (() => boolean) | null) => {
    cleanupBackRef.current = fn;
  }, []);
  const setSettingsBack = useCallback((fn: (() => boolean) | null) => {
    settingsBackRef.current = fn;
  }, []);
  const setSearchBackHandler = useCallback((fn: (() => boolean) | null) => {
    searchBackHandlerRef.current = fn;
  }, []);
  const setCategoryBackHandler = useCallback((fn: (() => boolean) | null) => {
    categoryBackHandlerRef.current = fn;
  }, []);

  // --- Real-Time Swipe Pager & Edge-Swipe Drawer Gesture Handlers ---
  const handleTouchStart = useCallback(
    (e: React.TouchEvent<HTMLElement>) => {
      if (drawerOpen || searchOpen || activeCategory !== null) return;
      if (typeof document !== "undefined" && document.querySelector('[data-android-overlay="true"]')) {
        return;
      }
      if (e.touches.length !== 1) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest('[data-swipe-block="true"]')) return;

      const t = e.touches[0];
      const horizEl = target?.closest('[data-horizontal-scroll="true"]') as HTMLElement | null;
      const recentEl = target?.closest('[data-recent-carousel="true"]') as HTMLElement | null;

      gestureRef.current = {
        startX: t.clientX,
        startY: t.clientY,
        startTime: performance.now(),
        lastX: t.clientX,
        fromEdge: t.clientX <= EDGE_SWIPE_ZONE_PX,
        inHorizScroll: Boolean(horizEl),
        inRecentCarousel: Boolean(recentEl),
        recentAtStart: recentEl ? recentEl.scrollLeft <= 1 : false,
        axis: "none",
        mode: "none",
        drawerProgress: 0,
        pagerDx: 0,
      };
    },
    [activeCategory, drawerOpen, searchOpen],
  );

  const handleTouchMove = useCallback(
    (e: React.TouchEvent<HTMLElement>) => {
      const g = gestureRef.current;
      if (!g || e.touches.length !== 1) return;
      if (g.axis === "v" || g.axis === "blocked") return;

      const t = e.touches[0];
      const dx = t.clientX - g.startX;
      const dy = t.clientY - g.startY;
      g.lastX = t.clientX;

      if (g.axis === "none") {
        if (Math.abs(dx) < AXIS_LOCK_PX && Math.abs(dy) < AXIS_LOCK_PX) {
          return;
        }
        if (Math.abs(dy) > Math.abs(dx)) {
          g.axis = "v";
          return;
        }
        g.axis = "h";

        if (g.inHorizScroll) {
          if (g.inRecentCarousel && g.recentAtStart && dx > 0) {
            g.mode = "drawer";
          } else {
            g.axis = "blocked";
            return;
          }
        } else if (g.fromEdge && dx > 0) {
          g.mode = "drawer";
        } else if (activeTabIndex === 0 && dx > 0) {
          g.mode = "drawer";
        } else {
          g.mode = "pager";
        }
      }

      if (g.mode === "drawer") {
        const drawerWidth = Math.min(DRAWER_MAX_WIDTH_PX, window.innerWidth * 0.78);
        const progress = Math.max(0, Math.min(1, dx / Math.max(180, drawerWidth)));
        g.drawerProgress = progress;
        setDrawerDragProgress(progress);
      } else if (g.mode === "pager") {
        const atLast = activeTabIndex === TAB_ORDER.length - 1;
        const atFirst = activeTabIndex === 0;
        let visualDx = dx;
        if ((atLast && dx < 0) || (atFirst && dx > 0)) {
          visualDx = dx * 0.28;
        }
        g.pagerDx = visualDx;
        const el = trackRef.current;
        if (el) {
          el.style.transition = "none";
          el.style.transform = `translate3d(calc(${-(activeTabIndex * 25)}% + ${visualDx.toFixed(1)}px), 0, 0)`;
        }
      }
    },
    [activeTabIndex],
  );

  const finishGesture = useCallback(() => {
    const g = gestureRef.current;
    gestureRef.current = null;
    if (!g) return;

    const dt = Math.max(1, performance.now() - g.startTime);
    const vx = (g.lastX - g.startX) / dt; // px/ms

    if (g.mode === "drawer") {
      const shouldOpen = g.drawerProgress >= DRAWER_SNAP_RATIO || vx >= FLING_VELOCITY_PX_MS;
      setDrawerDragProgress(null);
      if (shouldOpen) {
        setDrawerOpen(true);
      }
      return;
    }

    if (g.mode === "pager") {
      const vw = Math.max(1, window.innerWidth);
      const rawDx = g.lastX - g.startX;
      let nextIdx = activeTabIndex;
      if (
        (rawDx <= -vw * PAGER_SNAP_RATIO || vx <= -FLING_VELOCITY_PX_MS) &&
        activeTabIndex < TAB_ORDER.length - 1
      ) {
        nextIdx = activeTabIndex + 1;
      } else if (
        (rawDx >= vw * PAGER_SNAP_RATIO || vx >= FLING_VELOCITY_PX_MS) &&
        activeTabIndex > 0
      ) {
        nextIdx = activeTabIndex - 1;
      }

      const el = trackRef.current;
      if (el) {
        el.style.transition = "transform 240ms cubic-bezier(0.2, 0.8, 0.2, 1)";
        el.style.transform = `translate3d(${-(nextIdx * 25)}%, 0, 0)`;
      }
      if (nextIdx !== activeTabIndex) {
        setActiveTab(TAB_ORDER[nextIdx]);
      }
    }
  }, [activeTabIndex]);

  if (permissionGranted !== true) {
    return (
      <AndroidPermissionGate
        checking={checkingPerm}
        onRequestPermission={requestAllFiles}
        onRecheck={() => void checkPermission()}
      />
    );
  }

  const appVersion = updateStatus?.current_version ?? "0.6.1";

  return (
    <div
      className="w-screen h-screen flex flex-col overflow-hidden"
      style={{
        backgroundColor: "var(--md-sys-color-surface)",
        color: "var(--md-sys-color-on-surface)",
      }}
    >
      {/* Top Pill Search Bar (replaces bottom navigation bar) */}
      <header
        className="shrink-0 px-4 pb-2.5 select-none"
        style={{ paddingTop: "max(0.75rem, env(safe-area-inset-top))" }}
      >
        <div
          className="w-full h-12 rounded-full px-1.5 flex items-center gap-1 shadow-sm"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-high)",
            border: "1px solid var(--md-sys-color-outline-variant)",
          }}
        >
          <button
            type="button"
            onClick={() => setDrawerOpen(true)}
            aria-label="Open navigation menu"
            className="w-9 h-9 rounded-full flex items-center justify-center shrink-0 cursor-pointer active:scale-95 transition-transform"
          >
            <Menu size={20} />
          </button>

          <button
            type="button"
            onClick={() => setSearchOpen(true)}
            className="flex-1 min-w-0 h-full px-2 flex items-center justify-between gap-2 text-left cursor-pointer"
            aria-label="Search files"
          >
            <span
              className="text-sm truncate"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Search files...
            </span>
            <span
              className="w-8 h-8 rounded-full flex items-center justify-center shrink-0"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              <Search size={18} />
            </span>
          </button>
        </div>
      </header>

      {/* Real-Time Horizontally Swipeable 4-View Pager Track */}
      <main
        className="flex-1 min-h-0 relative overflow-hidden"
        onTouchStart={handleTouchStart}
        onTouchMove={handleTouchMove}
        onTouchEnd={finishGesture}
        onTouchCancel={finishGesture}
      >
        <div
          ref={trackRef}
          className="h-full flex"
          style={{
            width: "400%",
            willChange: "transform",
            transform: `translate3d(${-(activeTabIndex * 25)}%, 0, 0)`,
          }}
        >
          <div className="h-full min-h-0 flex flex-col overflow-hidden" style={{ width: "25%", flex: "0 0 25%" }}>
            <AndroidOverviewView
              summary={summary}
              loading={loadingSummary}
              bgSyncing={bgSyncing}
              hasScan={lastReport !== null}
              scannedBytes={lastReport?.total_scanned_bytes ?? 0}
              recentFiles={visibleRecentFiles}
              categoryEntries={categoryEntries}
              onRefreshSummary={handleManualRefreshAll}
              onOpenAnalyzer={() => setActiveTab("analyzer")}
              onScanSharedStorage={handleStartScan}
              onSelectCategory={handleSelectCategory}
              onRevealInAnalyzer={handleRevealInAnalyzer}
              onFileDeleted={handleFileDeleted}
              onNotify={notify}
              onRegisterBackHandler={setOverviewBack}
            />
          </div>

          <div className="h-full min-h-0 flex flex-col overflow-hidden" style={{ width: "25%", flex: "0 0 25%" }}>
            <AndroidAnalyzerView
              report={lastReport}
              onReportChange={setLastReport}
              summary={summary}
              seedHex={prefs.seedHex}
              autoScanSignal={autoScanSignal}
              bgSyncing={bgSyncing}
              requestedPath={analyzerRequestedPath}
              onClearRequestedPath={() => setAnalyzerRequestedPath(null)}
              onNotify={notify}
              onRegisterBackHandler={setAnalyzerBack}
            />
          </div>

          <div className="h-full min-h-0 flex flex-col overflow-hidden" style={{ width: "25%", flex: "0 0 25%" }}>
            <AndroidCleanupView
              active={activeTab === "cleanup"}
              cache={cleanupCache}
              onUpdateCache={setCleanupCache}
              onCountChange={setCleanupCount}
              scrollToAppCachesSignal={scrollToAppCachesSignal}
              onNotify={notify}
              onRegisterBackHandler={setCleanupBack}
            />
          </div>

          <div className="h-full min-h-0 flex flex-col overflow-hidden" style={{ width: "25%", flex: "0 0 25%" }}>
            <AndroidSettingsView
              prefs={prefs}
              onUpdatePrefs={onUpdatePrefs}
              updateStatus={updateStatus}
              checkingUpdates={checkingUpdates}
              onCheckForUpdates={onCheckForUpdates}
              onOpenReleasePage={onOpenReleasePage}
              onRequestAllFilesAccess={requestAllFiles}
              onRegisterBackHandler={setSettingsBack}
            />
          </div>
        </div>
      </main>

      <AndroidNavDrawer
        open={drawerOpen}
        dragProgress={drawerDragProgress}
        activeTab={activeTab}
        cleanupCount={cleanupCount}
        version={appVersion}
        loadingSummary={loadingSummary || bgSyncing}
        onSelectTab={setActiveTab}
        onRefreshSummary={handleManualRefreshAll}
        onClose={() => setDrawerOpen(false)}
      />

      <AndroidSearchOverlay
        open={searchOpen}
        hasScan={lastReport !== null}
        allFiles={fileIndex.allFiles}
        onClose={() => setSearchOpen(false)}
        onStartScan={handleStartScan}
        onRevealInAnalyzer={handleRevealInAnalyzer}
        onFileDeleted={handleFileDeleted}
        onNotify={notify}
        onRegisterBackHandler={setSearchBackHandler}
      />

      <AndroidCategoryFilesSheet
        categoryId={activeCategory}
        hasScan={lastReport !== null}
        files={activeCategory ? fileIndex.byCategory[activeCategory] : []}
        onClose={() => setActiveCategory(null)}
        onStartScan={handleStartScan}
        onRevealInAnalyzer={handleRevealInAnalyzer}
        onFileDeleted={handleFileDeleted}
        onNotify={notify}
        onRegisterBackHandler={setCategoryBackHandler}
      />

      {toast &&
        typeof document !== "undefined" &&
        createPortal(
          <div
            role="status"
            className="rounded-2xl px-3.5 py-2.5 shadow-xl flex items-center gap-2.5 text-xs"
            style={{
              position: "fixed",
              left: "1rem",
              right: "1rem",
              bottom: "calc(1.25rem + env(safe-area-inset-bottom))",
              zIndex: 85,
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
              <AlertCircle size={15} className="shrink-0" />
            ) : (
              <CheckCircle2
                size={15}
                className="shrink-0"
                style={{ color: "var(--md-sys-color-success)" }}
              />
            )}
            <span className="flex-1">{toast.text}</span>
            <button
              type="button"
              onClick={() => setToast(null)}
              aria-label="Dismiss message"
              className="p-1 rounded-full cursor-pointer"
            >
              <X size={13} />
            </button>
          </div>,
          document.body,
        )}
    </div>
  );
}
