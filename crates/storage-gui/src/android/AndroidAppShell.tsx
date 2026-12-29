import { AlertCircle, CheckCircle2, RefreshCw, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api/tauri";
import type { ScanReport, UpdateCheckResult } from "../api/types";
import { AppLogo } from "../components/common/AppLogo";
import { type ThemePreferences } from "../theme/m3Theme";
import { AndroidAnalyzerView } from "./AndroidAnalyzerView";
import { AndroidBottomNav } from "./AndroidBottomNav";
import { AndroidCleanupView } from "./AndroidCleanupView";
import { AndroidOverviewView } from "./AndroidOverviewView";
import { AndroidPermissionGate } from "./AndroidPermissionGate";
import { AndroidSettingsView } from "./AndroidSettingsView";
import type {
  AndroidAppCachesResponse,
  AndroidDuplicateReport,
  AndroidJunkReport,
  AndroidRecentFile,
  AndroidStorageSummary,
  AndroidTabId,
} from "./androidHelpers";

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
  const [summary, setSummary] = useState<AndroidStorageSummary | null>(null);
  const [loadingSummary, setLoadingSummary] = useState(false);
  const [lastReport, setLastReport] = useState<ScanReport | null>(null);
  const [recentFiles, setRecentFiles] = useState<AndroidRecentFile[]>([]);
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
  const backHandlerRef = useRef<(() => boolean) | null>(null);
  const refreshingRef = useRef(false);

  // Pull top 20 recent files from the cached Rust scan index whenever a scan completes.
  useEffect(() => {
    if (!lastReport) return;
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
    [notify],
  );

  useEffect(() => {
    if (permissionGranted === true) {
      void refreshSummary(false);
    }
  }, [permissionGranted, refreshSummary]);

  // Wire global Android hardware back button hook called from MainActivity.kt.
  useEffect(() => {
    window.__FOLDBLOCK_ON_BACK__ = () => {
      if (backHandlerRef.current && backHandlerRef.current()) {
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
  }, [activeTab]);

  const requestAllFiles = useCallback(() => {
    void api.androidRequestAllFilesAccess().catch((err) => {
      notify("error", `Could not open Android Settings: ${String(err)}`);
    });
  }, [notify]);

  if (permissionGranted !== true) {
    return (
      <AndroidPermissionGate
        checking={checkingPerm}
        onRequestPermission={requestAllFiles}
        onRecheck={() => void checkPermission()}
      />
    );
  }

  return (
    <div
      className="w-screen h-screen flex flex-col overflow-hidden"
      style={{
        backgroundColor: "var(--md-sys-color-surface)",
        color: "var(--md-sys-color-on-surface)",
      }}
    >
      {/* Mobile Top Bar */}
      <header
        className="shrink-0 px-4 pb-2 flex items-center justify-between gap-3 select-none"
        style={{ paddingTop: "max(0.75rem, env(safe-area-inset-top))" }}
      >
        <div className="flex items-center gap-2.5">
          <AppLogo size={28} />
          <span className="text-base font-semibold tracking-tight">Foldblock</span>
        </div>

        <button
          type="button"
          onClick={() => void refreshSummary(true)}
          disabled={loadingSummary}
          aria-label="Refresh storage summary"
          className="w-9 h-9 rounded-full flex items-center justify-center cursor-pointer active:scale-95 transition-transform disabled:opacity-70"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
        >
          <RefreshCw size={15} className={loadingSummary ? "animate-spin" : ""} />
        </button>
      </header>

      <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
        {activeTab === "overview" && (
          <AndroidOverviewView
            summary={summary}
            loading={loadingSummary}
            lastReport={lastReport}
            recentFiles={recentFiles}
            onScanSharedStorage={() => {
              setAutoScanSignal((n) => n + 1);
              setActiveTab("analyzer");
            }}
            onRevealInAnalyzer={(path) => {
              setAnalyzerRequestedPath(path);
              setActiveTab("analyzer");
            }}
            onRecentDeleted={(path) => {
              setRecentFiles((prev) => prev.filter((f) => f.path !== path));
            }}
            onNotify={notify}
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
            onRegisterBackHandler={(fn) => {
              backHandlerRef.current = fn;
            }}
          />
        )}

        {activeTab === "cleanup" && (
          <AndroidCleanupView
            cache={cleanupCache}
            onUpdateCache={setCleanupCache}
            onCountChange={setCleanupCount}
            onNotify={notify}
            onRegisterBackHandler={(fn) => {
              backHandlerRef.current = fn;
            }}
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
            onRegisterBackHandler={(fn) => {
              backHandlerRef.current = fn;
            }}
          />
        )}
      </main>

      <AndroidBottomNav
        activeTab={activeTab}
        cleanupCount={cleanupCount}
        onSelectTab={setActiveTab}
      />

      {toast && (
        <div
          role="status"
          className="fixed left-4 right-4 z-50 rounded-2xl px-3.5 py-2.5 shadow-xl flex items-center gap-2.5 text-xs"
          style={{
            bottom: "calc(5.2rem + env(safe-area-inset-bottom))",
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
