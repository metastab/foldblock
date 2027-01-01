import { AlertCircle, CheckCircle2, Menu, Search, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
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
import type {
  AndroidAppCachesResponse,
  AndroidDuplicateReport,
  AndroidJunkReport,
  AndroidRecentFile,
  AndroidStorageSummary,
  AndroidTabId,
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
  }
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
  const [searchOpen, setSearchOpen] = useState(false);
  const [activeCategory, setActiveCategory] = useState<AndroidFileCategoryId | null>(null);
  const [scrollToAppCachesSignal, setScrollToAppCachesSignal] = useState(0);

  const [summary, setSummary] = useState<AndroidStorageSummary | null>(null);
  const [loadingSummary, setLoadingSummary] = useState(false);
  const [lastReport, setLastReport] = useState<ScanReport | null>(null);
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

  const tabBackHandlerRef = useRef<(() => boolean) | null>(null);
  const searchBackHandlerRef = useRef<(() => boolean) | null>(null);
  const categoryBackHandlerRef = useRef<(() => boolean) | null>(null);
  const refreshingRef = useRef(false);

  // Pull top 20 recent files from the cached Rust scan index whenever a scan completes.
  useEffect(() => {
    if (!lastReport) return;
    setDeletedPaths(new Set());
    let cancelled = false;
    void api
      .androidGetRecentFiles(20)
      .then((items) => {
        if (!cancelled) setRecentFiles(items);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [lastReport]);

  // Lazily fetch total installed app storage (appBytes + dataBytes + cacheBytes) past first paint
  // so the Apps tile in Categories reflects real installed size when Usage Access is granted.
  const loadAppsSummary = useCallback(async () => {
    try {
      const res = await api.androidGetTopAppCaches(0);
      setAppsSummary(res);
    } catch {
      // Leave null; Apps tile gracefully displays "—" / "Tap to inspect".
    }
  }, []);

  useEffect(() => {
    if (permissionGranted !== true) return;
    let cancelled = false;
    let timer: number | null = null;
    const raf = window.requestAnimationFrame(() => {
      timer = window.setTimeout(() => {
        if (!cancelled) {
          void loadAppsSummary();
        }
      }, 80);
    });
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(raf);
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [loadAppsSummary, permissionGranted]);

  // Re-check Usage Access when returning from Android Settings if stats were previously unavailable.
  useEffect(() => {
    if (permissionGranted !== true) return;
    const onVis = () => {
      if (document.visibilityState === "visible" && !appsSummary?.hasUsageStats) {
        void loadAppsSummary();
      }
    };
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, [appsSummary?.hasUsageStats, loadAppsSummary, permissionGranted]);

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
      ),
    [effectiveAppsSummary, fileIndex, lastReport],
  );

  const notify = useCallback((kind: "success" | "error", text: string) => {
    setToast({ id: Date.now(), kind, text });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = window.setTimeout(() => setToast(null), 4800);
    return () => window.clearTimeout(t);
  }, [toast]);

  const checkPermission = useCallback(async () => {
    setCheckingPerm(true);
    try {
      const granted = await api.androidHasAllFilesAccess();
      setPermissionGranted(granted);
    } catch {
      setPermissionGranted(false);
    } finally {
      setCheckingPerm(false);
    }
  }, []);

  useEffect(() => {
    void checkPermission();
    const onVis = () => {
      if (document.visibilityState === "visible") {
        void checkPermission();
      }
    };
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, [checkPermission]);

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
        setSummary(s);
        if (manual) {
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
        setLoadingSummary(false);
      }
    },
    [loadAppsSummary, notify],
  );

  useEffect(() => {
    if (permissionGranted === true) {
      void refreshSummary(false);
    }
  }, [permissionGranted, refreshSummary]);

  const handleFileDeleted = useCallback((path: string) => {
    setDeletedPaths((prev) => {
      const next = new Set(prev);
      next.add(path);
      return next;
    });
    setRecentFiles((prev) => prev.filter((f) => f.path !== path));
  }, []);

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

  // Wire global Android hardware back button hook called from MainActivity.kt.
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
      if (tabBackHandlerRef.current && tabBackHandlerRef.current()) {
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

  const setTabBackHandler = useCallback((fn: (() => boolean) | null) => {
    tabBackHandlerRef.current = fn;
  }, []);

  const setSearchBackHandler = useCallback((fn: (() => boolean) | null) => {
    searchBackHandlerRef.current = fn;
  }, []);

  const setCategoryBackHandler = useCallback((fn: (() => boolean) | null) => {
    categoryBackHandlerRef.current = fn;
  }, []);

  if (permissionGranted !== true) {
    return (
      <AndroidPermissionGate
        checking={checkingPerm}
        onRequestPermission={requestAllFiles}
        onRecheck={() => void checkPermission()}
      />
    );
  }

  const appVersion = updateStatus?.current_version ?? "0.5.3";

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

      <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
        {activeTab === "overview" && (
          <AndroidOverviewView
            summary={summary}
            loading={loadingSummary}
            hasScan={lastReport !== null}
            scannedBytes={lastReport?.total_scanned_bytes ?? 0}
            recentFiles={visibleRecentFiles}
            categoryEntries={categoryEntries}
            onRefreshSummary={() => void refreshSummary(true)}
            onScanSharedStorage={handleStartScan}
            onSelectCategory={handleSelectCategory}
            onRevealInAnalyzer={handleRevealInAnalyzer}
            onFileDeleted={handleFileDeleted}
            onNotify={notify}
            onRegisterBackHandler={setTabBackHandler}
          />
        )}

        {activeTab === "analyzer" && (
          <AndroidAnalyzerView
            report={lastReport}
            onReportChange={setLastReport}
            summary={summary}
            seedHex={prefs.seedHex}
            autoScanSignal={autoScanSignal}
            requestedPath={analyzerRequestedPath}
            onClearRequestedPath={() => setAnalyzerRequestedPath(null)}
            onNotify={notify}
            onRegisterBackHandler={setTabBackHandler}
          />
        )}

        {activeTab === "cleanup" && (
          <AndroidCleanupView
            cache={cleanupCache}
            onUpdateCache={setCleanupCache}
            onCountChange={setCleanupCount}
            scrollToAppCachesSignal={scrollToAppCachesSignal}
            onNotify={notify}
            onRegisterBackHandler={setTabBackHandler}
          />
        )}

        {activeTab === "settings" && (
          <AndroidSettingsView
            prefs={prefs}
            onUpdatePrefs={onUpdatePrefs}
            updateStatus={updateStatus}
            checkingUpdates={checkingUpdates}
            onCheckForUpdates={onCheckForUpdates}
            onOpenReleasePage={onOpenReleasePage}
            onRequestAllFilesAccess={requestAllFiles}
            onRegisterBackHandler={setTabBackHandler}
          />
        )}
      </main>

      <AndroidNavDrawer
        open={drawerOpen}
        activeTab={activeTab}
        cleanupCount={cleanupCount}
        version={appVersion}
        loadingSummary={loadingSummary}
        onSelectTab={setActiveTab}
        onRefreshSummary={() => void refreshSummary(true)}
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

      {toast && (
        <div
          role="status"
          className="fixed left-4 right-4 z-[80] rounded-2xl px-3.5 py-2.5 shadow-xl flex items-center gap-2.5 text-xs"
          style={{
            bottom: "calc(1.25rem + env(safe-area-inset-bottom))",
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
        </div>
      )}
    </div>
  );
}
