import {
  ChevronRight,
  ExternalLink,
  Folder,
  FolderLock,
  Info,
  MoreVertical,
  RefreshCw,
  Share2,
  Square,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../api/tauri";
import type { AnalyzeProgressEvent, FsNode, ScanReport } from "../api/types";
import { ConfirmModal } from "../components/common/UiPrimitives";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { Treemap } from "../views/Treemap";
import { AndroidAdvancedTreemap } from "./AndroidAdvancedTreemap";
import {
  ANDROID_PRIMARY_ROOT,
  buildAndroidBreadcrumbs,
  formatBytesDecimalOrIec,
  formatCalmDeleteError,
  isProtectedAndroidPath,
  middleTruncate,
  nodeIsRestricted,
  type AndroidStorageSummary,
} from "./androidHelpers";
import { AndroidFileThumb } from "./AndroidMediaIcon";

interface AndroidAnalyzerViewProps {
  report: ScanReport | null;
  onReportChange: (report: ScanReport | null) => void;
  summary: AndroidStorageSummary | null;
  seedHex: string;
  autoScanSignal: number;
  bgSyncing?: boolean;
  requestedPath?: string | null;
  onClearRequestedPath?: () => void;
  onNotify: (kind: "success" | "error", text: string) => void;
  onRegisterBackHandler: (handler: (() => boolean) | null) => void;
}

function findNode(root: FsNode, path: string): FsNode | null {
  if (root.path === path) return root;
  for (const child of root.children) {
    if (path === child.path || path.startsWith(`${child.path}/`)) {
      const hit = findNode(child, path);
      if (hit) return hit;
    }
  }
  return null;
}

export function AndroidAnalyzerView({
  report,
  onReportChange,
  summary,
  seedHex,
  autoScanSignal,
  bgSyncing = false,
  requestedPath,
  onClearRequestedPath,
  onNotify,
  onRegisterBackHandler,
}: AndroidAnalyzerViewProps) {
  const [currentPath, setCurrentPath] = useState<string>(ANDROID_PRIMARY_ROOT);
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<AnalyzeProgressEvent | null>(null);
  const [advancedMapOpen, setAdvancedMapOpen] = useState(false);
  const [sheetNode, setSheetNode] = useState<FsNode | null>(null);
  const [showDetails, setShowDetails] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<FsNode | null>(null);
  const [deleting, setDeleting] = useState(false);
  const longPressTimerRef = useRef<number | null>(null);
  const touchMovedRef = useRef(false);
  const lastAutoScanRef = useRef(0);
  const advancedBackRef = useRef<(() => boolean) | null>(null);

  const skippedSet = useMemo(
    () => new Set(report?.skipped_paths ?? []),
    [report?.skipped_paths],
  );

  const runScan = useCallback(
    async (forceRefresh = true) => {
      if (scanning) return;
      setScanning(true);
      setProgress(null);
      try {
        const res = await api.startAnalyze(ANDROID_PRIMARY_ROOT, {
          one_file_system: true,
          apparent_size: false,
          excludes: [],
          force_refresh: forceRefresh,
          scan_mode: "walker",
        });
        onReportChange(res);
        setCurrentPath((cur) => (findNode(res.tree, cur) ? cur : res.root));
        if (res.fallback_reason) {
          onNotify("error", res.fallback_reason);
        }
      } catch (err) {
        onNotify("error", `Scan failed: ${String(err)}`);
      } finally {
        setScanning(false);
      }
    },
    [onNotify, onReportChange, scanning],
  );

  const cancelScan = useCallback(() => {
    void api.cancelAnalyze();
  }, []);

  useEffect(() => {
    if (autoScanSignal > 0 && autoScanSignal !== lastAutoScanRef.current) {
      lastAutoScanRef.current = autoScanSignal;
      if (!report && !scanning) {
        void runScan(true);
      }
    }
  }, [autoScanSignal, report, runScan, scanning]);

  // Cancel active scan cleanly when app goes to background.
  useEffect(() => {
    const onVis = () => {
      if (document.visibilityState === "hidden" && scanning) {
        void api.cancelAnalyze();
      }
    };
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, [scanning]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void api.onAnalyzeProgress((ev) => setProgress(ev)).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  const currentNode = useMemo(() => {
    if (!report) return null;
    return findNode(report.tree, currentPath) ?? report.tree;
  }, [currentPath, report]);

  const breadcrumbs = useMemo(() => {
    if (!report || !currentNode) return [];
    return buildAndroidBreadcrumbs(report.root, currentNode.path);
  }, [currentNode, report]);

  // Jump to parent folder when revealed from Overview Recent Files.
  useEffect(() => {
    if (!requestedPath || !report) return;
    const hit = findNode(report.tree, requestedPath);
    if (hit) {
      if (hit.is_dir && !nodeIsRestricted(hit, skippedSet)) {
        setCurrentPath(hit.path);
      } else {
        const lastSlash = hit.path.lastIndexOf("/");
        if (lastSlash > 0) {
          const parentPath = hit.path.slice(0, lastSlash);
          if (findNode(report.tree, parentPath)) {
            setCurrentPath(parentPath);
          }
        }
        setShowDetails(false);
        setSheetNode(hit);
      }
    }
    onClearRequestedPath?.();
  }, [onClearRequestedPath, report, requestedPath, skippedSet]);

  // Android hardware/gesture back button steps out of overlays & breadcrumbs before exiting.
  useEffect(() => {
    onRegisterBackHandler(() => {
      if (advancedMapOpen && advancedBackRef.current) {
        return advancedBackRef.current();
      }
      if (confirmDelete) {
        setConfirmDelete(null);
        return true;
      }
      if (sheetNode) {
        setSheetNode(null);
        setShowDetails(false);
        return true;
      }
      if (breadcrumbs.length > 1) {
        const parent = breadcrumbs[breadcrumbs.length - 2];
        setCurrentPath(parent.path);
        return true;
      }
      return false;
    });
    return () => onRegisterBackHandler(null);
  }, [advancedMapOpen, breadcrumbs, confirmDelete, onRegisterBackHandler, sheetNode]);

  const sortedChildren = useMemo(() => {
    if (!currentNode) return [];
    return [...currentNode.children].sort((a, b) => {
      const aRest = nodeIsRestricted(a, skippedSet);
      const bRest = nodeIsRestricted(b, skippedSet);
      if (aRest !== bRest) return aRest ? 1 : -1;
      if (b.allocated_bytes !== a.allocated_bytes) {
        return b.allocated_bytes - a.allocated_bytes;
      }
      return a.name.localeCompare(b.name);
    });
  }, [currentNode, skippedSet]);

  const treemapNodes = useMemo(
    () => sortedChildren.filter((n) => !nodeIsRestricted(n, skippedSet) && n.allocated_bytes > 0),
    [skippedSet, sortedChildren],
  );

  const parentTotalBytes = currentNode?.allocated_bytes ?? 0;
  const partitionUsed = summary?.usedBytes ?? report?.fs_used_bytes ?? 0;
  const scannedTotal = report?.total_scanned_bytes ?? 0;
  const partitionGap = Math.max(0, partitionUsed - scannedTotal);

  const startLongPress = (node: FsNode) => {
    touchMovedRef.current = false;
    if (longPressTimerRef.current !== null) {
      window.clearTimeout(longPressTimerRef.current);
    }
    longPressTimerRef.current = window.setTimeout(() => {
      if (!touchMovedRef.current) {
        setShowDetails(false);
        setSheetNode(node);
      }
    }, 450);
  };

  const clearLongPress = () => {
    if (longPressTimerRef.current !== null) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
  };

  const handleOpenFile = async (node: FsNode) => {
    try {
      await api.androidOpenFile(node.path);
      setSheetNode(null);
    } catch (err) {
      onNotify("error", `Could not open file: ${String(err)}`);
    }
  };

  const handleShareFile = async (node: FsNode) => {
    try {
      await api.androidShareFile(node.path);
      setSheetNode(null);
    } catch (err) {
      onNotify("error", `Could not share file: ${String(err)}`);
    }
  };

  const handleConfirmDelete = async () => {
    if (!confirmDelete) return;
    const target = confirmDelete;
    setDeleting(true);
    try {
      await api.deleteAnalyzerPath(target.path);
      setConfirmDelete(null);
      setSheetNode(null);
      onNotify("success", `Deleted "${target.name}"`);
      void runScan(true);
    } catch (err) {
      setConfirmDelete(null);
      onNotify("error", formatCalmDeleteError(err));
    } finally {
      setDeleting(false);
    }
  };

  return (
    <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
      {/* Compact Header Controls (no redundant root banner) */}
      <div className="shrink-0 px-4 pt-2 pb-2.5 space-y-2.5">
        <div className="flex items-center justify-between gap-2">
          {/* Standard / Advanced Map toggle chip */}
          <div
            className="inline-flex p-0.5 rounded-full shrink-0"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-low)",
              border: "1px solid var(--md-sys-color-outline-variant)",
            }}
          >
            <button
              type="button"
              onClick={() => setAdvancedMapOpen(false)}
              className="h-8 px-3 rounded-full text-[11.5px] font-medium cursor-pointer transition-colors"
              style={{
                backgroundColor: !advancedMapOpen ? "var(--md-sys-color-primary)" : "transparent",
                color: !advancedMapOpen
                  ? "var(--md-sys-color-on-primary)"
                  : "var(--md-sys-color-on-surface-variant)",
              }}
            >
              Standard
            </button>
            <button
              type="button"
              disabled={!report}
              onClick={() => setAdvancedMapOpen(true)}
              className="h-8 px-3 rounded-full text-[11.5px] font-medium cursor-pointer transition-colors disabled:opacity-45"
              style={{
                backgroundColor: advancedMapOpen
                  ? "var(--md-sys-color-primary-container)"
                  : "transparent",
                color: advancedMapOpen
                  ? "var(--md-sys-color-on-primary-container)"
                  : "var(--md-sys-color-on-surface-variant)",
              }}
            >
              Advanced Map
            </button>
          </div>

          {scanning ? (
            <button
              type="button"
              onClick={cancelScan}
              className="h-9 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer"
              style={{
                backgroundColor: "var(--md-sys-color-error-container)",
                color: "var(--md-sys-color-on-error-container)",
              }}
            >
              <Square size={12} fill="currentColor" />
              <span>Stop</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={() => void runScan(true)}
              className="h-9 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer active:scale-95 transition-transform"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-high)",
                color: "var(--md-sys-color-on-surface)",
              }}
            >
              {bgSyncing ? (
                <MorphingLoader size={16} label="Syncing storage" />
              ) : (
                <RefreshCw size={13} />
              )}
              <span>{bgSyncing ? "Syncing" : report ? "Rescan" : "Scan"}</span>
            </button>
          )}
        </div>

        {/* Breadcrumb chips */}
        {breadcrumbs.length > 0 && (
          <div
            data-horizontal-scroll="true"
            className="flex items-center gap-1 overflow-x-auto pb-0.5"
          >
            {breadcrumbs.map((crumb, idx) => {
              const isLast = idx === breadcrumbs.length - 1;
              return (
                <div key={crumb.path} className="flex items-center gap-1 shrink-0">
                  {idx > 0 && (
                    <ChevronRight
                      size={13}
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    />
                  )}
                  <button
                    type="button"
                    onClick={() => setCurrentPath(crumb.path)}
                    className="h-7 px-2.5 rounded-full text-xs font-medium cursor-pointer"
                    style={{
                      backgroundColor: isLast
                        ? "var(--md-sys-color-secondary-container)"
                        : "var(--md-sys-color-surface-container-low)",
                      color: isLast
                        ? "var(--md-sys-color-on-secondary-container)"
                        : "var(--md-sys-color-on-surface-variant)",
                    }}
                  >
                    {crumb.label}
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Main Content */}
      <div className="flex-1 min-h-0 overflow-y-auto px-4 pb-6 space-y-4">
        {scanning && (
          <div
            className="rounded-[24px] p-5 flex items-center gap-3.5"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <MorphingLoader size={36} label="Scanning shared storage" />
            <div className="min-w-0 flex-1 space-y-0.5">
              <div className="text-sm font-semibold">Scanning public storage...</div>
              <div
                className="text-xs tabular-nums truncate"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {progress
                  ? `${progress.files_seen.toLocaleString()} files · ${formatBytesDecimalOrIec(progress.bytes_seen)}`
                  : "Walking /storage/emulated/0 (hard-skipping restricted paths)..."}
              </div>
            </div>
          </div>
        )}

        {!report && !scanning && (
          <div
            className="rounded-[26px] p-6 text-center space-y-3"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <Folder size={30} className="mx-auto" style={{ color: "var(--md-sys-color-primary)" }} />
            <div className="text-sm font-semibold">Ready to analyze shared storage</div>
            <p
              className="text-xs leading-relaxed"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Scans <code className="font-mono">/storage/emulated/0</code> cleanly while hard-skipping <code className="font-mono">Android/data</code> and <code className="font-mono">Android/obb</code>.
            </p>
            <SquircleButton variant="filled" size="md" onClick={() => void runScan(true)}>
              Start Scan
            </SquircleButton>
          </div>
        )}

        {report && currentNode && (
          <>
            {/* Strictly contained pure-quad Treemap */}
            {treemapNodes.length > 0 && (
              <div className="relative h-56 w-full rounded-[16px] overflow-hidden shrink-0">
                <Treemap
                  nodes={treemapNodes}
                  apparentSize={false}
                  totalParentBytes={parentTotalBytes}
                  selectedPath={sheetNode?.path ?? null}
                  seedHex={seedHex}
                  compact
                  quadMode
                  onSelect={(node) => {
                    if (node.is_dir && !nodeIsRestricted(node, skippedSet)) {
                      setCurrentPath(node.path);
                    } else {
                      setShowDetails(false);
                      setSheetNode(node);
                    }
                  }}
                  onOpenDir={(node) => {
                    if (!nodeIsRestricted(node, skippedSet)) {
                      setCurrentPath(node.path);
                    }
                  }}
                  onInspectRemainder={() => {
                    document
                      .getElementById("android-analyzer-list")
                      ?.scrollIntoView({ behavior: "smooth", block: "start" });
                  }}
                />
              </div>
            )}

            {/* Stacked single-column touch cards */}
            <div id="android-analyzer-list" className="space-y-2">
              {sortedChildren.map((node) => {
                const restricted = nodeIsRestricted(node, skippedSet);
                const pct =
                  !restricted && parentTotalBytes > 0
                    ? Math.min(100, (node.allocated_bytes / parentTotalBytes) * 100)
                    : 0;
                return (
                  <div
                    key={node.path}
                    onClick={() => {
                      if (restricted) {
                        setShowDetails(true);
                        setSheetNode(node);
                        return;
                      }
                      if (node.is_dir) {
                        setCurrentPath(node.path);
                      } else {
                        setShowDetails(false);
                        setSheetNode(node);
                      }
                    }}
                    onTouchStart={() => startLongPress(node)}
                    onTouchMove={() => {
                      touchMovedRef.current = true;
                      clearLongPress();
                    }}
                    onTouchEnd={clearLongPress}
                    onTouchCancel={clearLongPress}
                    className="rounded-[20px] px-3.5 py-3 space-y-2 active:scale-[0.99] transition-transform cursor-pointer"
                    style={{
                      backgroundColor: restricted
                        ? "var(--md-sys-color-surface-container)"
                        : "var(--md-sys-color-surface-container-low)",
                      border: "1px solid transparent",
                    }}
                  >
                    <div className="flex items-center justify-between gap-2.5">
                      <div className="flex items-center gap-2.5 min-w-0">
                        {!restricted && !node.is_dir ? (
                          <AndroidFileThumb
                            path={node.path}
                            name={node.name}
                            extension={node.extension}
                            size={36}
                          />
                        ) : (
                          <span
                            className="w-9 h-9 shrink-0 flex items-center justify-center"
                            style={{
                              borderRadius: "0px",
                              backgroundColor: restricted
                                ? "var(--md-sys-color-surface-container-highest)"
                                : "var(--md-sys-color-primary-container)",
                              color: restricted
                                ? "var(--md-sys-color-on-surface-variant)"
                                : "var(--md-sys-color-on-primary-container)",
                            }}
                          >
                            {restricted ? <FolderLock size={16} /> : <Folder size={16} />}
                          </span>
                        )}
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5 min-w-0">
                            <span className="text-[13.5px] font-medium whitespace-nowrap overflow-hidden">
                              {middleTruncate(node.name, 26)}
                            </span>
                            {restricted && (
                              <span
                                className="px-2 py-0.5 rounded-full text-[10px] font-medium shrink-0"
                                style={{
                                  backgroundColor: "var(--md-sys-color-surface-container-highest)",
                                  color: "var(--md-sys-color-on-surface-variant)",
                                }}
                              >
                                Restricted
                              </span>
                            )}
                          </div>
                          <div
                            className="text-[11px] tabular-nums"
                            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                          >
                            {restricted
                              ? "Requires root to inspect"
                              : node.is_dir
                                ? `${node.file_count.toLocaleString()} files`
                                : node.extension
                                  ? `.${node.extension}`
                                  : "File"}
                          </div>
                        </div>
                      </div>

                      <div className="flex items-center gap-1.5 shrink-0">
                        <span className="text-xs font-semibold tabular-nums">
                          {restricted ? "—" : formatBytesDecimalOrIec(node.allocated_bytes)}
                        </span>
                        <button
                          type="button"
                          aria-label={`More actions for ${node.name}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            setShowDetails(false);
                            setSheetNode(node);
                          }}
                          className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          <MoreVertical size={15} />
                        </button>
                      </div>
                    </div>

                    {!restricted && (
                      <div
                        className="h-1.5 w-full overflow-hidden"
                        style={{
                          borderRadius: "0px",
                          backgroundColor: "var(--md-sys-color-surface-container-highest)",
                        }}
                      >
                        <div
                          className="h-full"
                          style={{
                            borderRadius: "0px",
                            width: `${Math.max(pct > 0 ? 1.5 : 0, pct)}%`,
                            backgroundColor: "var(--md-sys-color-primary)",
                          }}
                        />
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </>
        )}
      </div>

      {/* Tap / Long-Press Action Bottom Sheet (portaled outside swipe track) */}
      {sheetNode &&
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
              backgroundColor: "rgba(0,0,0,0.56)",
            }}
            onClick={() => {
              setSheetNode(null);
              setShowDetails(false);
            }}
            role="dialog"
            aria-modal="true"
            aria-label="Item actions"
          >
            <div
              className="rounded-t-[28px] p-5 space-y-4 shadow-2xl overflow-hidden"
              style={{
                position: "fixed",
                left: 0,
                right: 0,
                bottom: 0,
                width: "100%",
                maxWidth: "100vw",
                boxSizing: "border-box",
                maxHeight: "85dvh",
                overflowY: "auto",
                backgroundColor: "var(--md-sys-color-surface-container-low)",
                paddingBottom: "max(1.5rem, env(safe-area-inset-bottom))",
              }}
              onClick={(e) => e.stopPropagation()}
            >
              <div className="flex items-start justify-between gap-3 min-w-0">
                <div className="min-w-0">
                  <div className="text-base font-semibold whitespace-nowrap overflow-hidden">
                    {middleTruncate(sheetNode.name, 28)}
                  </div>
                  <div
                    className="text-[11px] font-mono break-all mt-0.5"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {sheetNode.path}
                  </div>
                </div>
                <button
                  type="button"
                  aria-label="Close actions"
                  onClick={() => {
                    setSheetNode(null);
                    setShowDetails(false);
                  }}
                  className="w-8 h-8 rounded-full shrink-0 flex items-center justify-center cursor-pointer"
                  style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
                >
                  <X size={15} />
                </button>
              </div>

              {showDetails ? (
                <div
                  className="rounded-2xl p-4 space-y-2 text-xs"
                  style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                >
                  <div className="flex justify-between gap-3">
                    <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>Type</span>
                    <span className="font-medium">
                      {nodeIsRestricted(sheetNode, skippedSet)
                        ? "Restricted folder (non-root)"
                        : sheetNode.is_dir
                          ? "Folder"
                          : "File"}
                    </span>
                  </div>
                  <div className="flex justify-between gap-3">
                    <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>Size</span>
                    <span className="font-medium tabular-nums">
                      {nodeIsRestricted(sheetNode, skippedSet)
                        ? "—"
                        : formatBytesDecimalOrIec(sheetNode.allocated_bytes)}
                    </span>
                  </div>
                  {!nodeIsRestricted(sheetNode, skippedSet) && (
                    <>
                      <div className="flex justify-between gap-3">
                        <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                          Apparent Size
                        </span>
                        <span className="font-medium tabular-nums">
                          {formatBytesDecimalOrIec(sheetNode.apparent_bytes)}
                        </span>
                      </div>
                      {sheetNode.is_dir && (
                        <div className="flex justify-between gap-3">
                          <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                            Contents
                          </span>
                          <span className="font-medium tabular-nums">
                            {sheetNode.file_count.toLocaleString()} files,{" "}
                            {sheetNode.dir_count.toLocaleString()} folders
                          </span>
                        </div>
                      )}
                      {sheetNode.mtime_epoch > 0 && (
                        <div className="flex justify-between gap-3">
                          <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                            Modified
                          </span>
                          <span className="font-medium">
                            {new Date(sheetNode.mtime_epoch * 1000).toLocaleString()}
                          </span>
                        </div>
                      )}
                    </>
                  )}
                </div>
              ) : (
                <div className="grid grid-cols-1 gap-2">
                  {!sheetNode.is_dir && !nodeIsRestricted(sheetNode, skippedSet) && (
                    <>
                      <button
                        type="button"
                        onClick={() => void handleOpenFile(sheetNode)}
                        className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                        style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                      >
                        <ExternalLink size={17} />
                        <span>Open</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleShareFile(sheetNode)}
                        className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                        style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                      >
                        <Share2 size={17} />
                        <span>Share</span>
                      </button>
                    </>
                  )}
                  <button
                    type="button"
                    onClick={() => setShowDetails(true)}
                    className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                    style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                  >
                    <Info size={17} />
                    <span>Details</span>
                  </button>
                  {!isProtectedAndroidPath(sheetNode.path) &&
                    !nodeIsRestricted(sheetNode, skippedSet) && (
                      <button
                        type="button"
                        onClick={() => setConfirmDelete(sheetNode)}
                        className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                        style={{
                          backgroundColor: "var(--md-sys-color-error-container)",
                          color: "var(--md-sys-color-on-error-container)",
                        }}
                      >
                        <Trash2 size={17} />
                        <span>Delete</span>
                      </button>
                    )}
                </div>
              )}
            </div>
          </div>,
          document.body,
        )}

      {typeof document !== "undefined" &&
        createPortal(
          <div
            data-swipe-block={confirmDelete !== null ? "true" : undefined}
            data-android-overlay={confirmDelete !== null ? "true" : undefined}
            style={{ position: "relative", zIndex: 75 }}
          >
            <ConfirmModal
              open={confirmDelete !== null}
              title="Delete Item?"
              description={
                confirmDelete
                  ? `Permanently delete "${confirmDelete.name}" from shared storage? This cannot be undone.`
                  : ""
              }
              paths={confirmDelete ? [confirmDelete.path] : []}
              confirmLabel="Delete"
              danger
              busy={deleting}
              onCancel={() => setConfirmDelete(null)}
              onConfirm={() => void handleConfirmDelete()}
            />
          </div>,
          document.body,
        )}

      {advancedMapOpen && report && currentNode && (
        <AndroidAdvancedTreemap
          rootPath={report.root}
          currentNode={currentNode}
          skippedSet={skippedSet}
          partitionGapBytes={partitionGap}
          isAtRoot={currentNode.path === report.root}
          onNavigateDir={setCurrentPath}
          onOpenFile={(node) => void handleOpenFile(node)}
          onExit={() => setAdvancedMapOpen(false)}
          onRegisterBackHandler={(fn) => {
            advancedBackRef.current = fn;
          }}
        />
      )}
    </div>
  );
}
