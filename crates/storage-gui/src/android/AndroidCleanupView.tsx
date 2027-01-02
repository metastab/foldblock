import {
  Check,
  ChevronDown,
  ChevronRight,
  RefreshCw,
  Sparkles,
  Trash2,
} from "lucide-react";
import { type Dispatch, type SetStateAction, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../api/tauri";
import { ConfirmModal } from "../components/common/UiPrimitives";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { AndroidAppCachesCard } from "./AndroidAppCachesCard";
import type { AndroidCleanupCache } from "./AndroidAppShell";
import { AndroidDuplicatesSection } from "./AndroidDuplicatesSection";
import { AndroidApkIcon } from "./AndroidMediaIcon";
import {
  ANDROID_PRIMARY_ROOT,
  type AndroidAppCachesResponse,
  type AndroidJunkCategory,
  formatBytesDecimalOrIec,
  formatCalmDeleteError,
  middleTruncate,
} from "./androidHelpers";

const DEFAULT_DUP_MIN_BYTES = 50 * 1024;
const CATEGORY_PAGE_SIZE = 50;

interface AndroidCleanupViewProps {
  active?: boolean;
  cache: AndroidCleanupCache;
  onUpdateCache: Dispatch<SetStateAction<AndroidCleanupCache>>;
  onCountChange: (count: number) => void;
  scrollToAppCachesSignal?: number;
  onNotify: (kind: "success" | "error", text: string) => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

function shortPath(fullPath: string): string {
  if (fullPath.startsWith(`${ANDROID_PRIMARY_ROOT}/`)) {
    return fullPath.slice(ANDROID_PRIMARY_ROOT.length + 1);
  }
  return fullPath;
}

export function AndroidCleanupView({
  active = true,
  cache,
  onUpdateCache,
  onCountChange,
  scrollToAppCachesSignal = 0,
  onNotify,
  onRegisterBackHandler,
}: AndroidCleanupViewProps) {
  const { junkReport, dupReport, appCaches, selectedJunkPaths, selectedDupPaths, keepByHash } =
    cache;

  const [loadingJunk, setLoadingJunk] = useState(active && junkReport === null);
  const [expandedCats, setExpandedCats] = useState<Set<string>>(new Set());
  const [visibleLimits, setVisibleLimits] = useState<Record<string, number>>({});
  const appCachesAnchorRef = useRef<HTMLDivElement | null>(null);
  const lastScrollSignalRef = useRef(0);

  useEffect(() => {
    if (scrollToAppCachesSignal <= 0 || scrollToAppCachesSignal === lastScrollSignalRef.current) {
      return;
    }
    lastScrollSignalRef.current = scrollToAppCachesSignal;
    const timer = window.setTimeout(() => {
      appCachesAnchorRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
    }, 120);
    return () => window.clearTimeout(timer);
  }, [scrollToAppCachesSignal]);

  const [scanningDups, setScanningDups] = useState(false);
  const [dupMinSize, setDupMinSize] = useState<number>(DEFAULT_DUP_MIN_BYTES);

  const [appCachesRefresh, setAppCachesRefresh] = useState(0);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [executing, setExecuting] = useState(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const scanJunk = useCallback(
    async (withMinFeedback = false) => {
      setLoadingJunk(true);
      try {
        const minWait = withMinFeedback
          ? new Promise<void>((resolve) => window.setTimeout(resolve, 450))
          : Promise.resolve();
        const [next] = await Promise.all([api.androidScanJunk(), minWait]);
        if (!mountedRef.current) return;
        const defaults = new Set<string>();
        for (const cat of next.categories) {
          if (cat.defaultSelected) {
            for (const item of cat.items) {
              defaults.add(item.path);
            }
          }
        }
        onUpdateCache((prev) => ({
          ...prev,
          junkReport: next,
          selectedJunkPaths: defaults,
        }));
      } catch (err) {
        if (mountedRef.current) {
          onNotify("error", `Cleanup scan failed: ${String(err)}`);
        }
      } finally {
        if (mountedRef.current) {
          setLoadingJunk(false);
        }
      }
    },
    [onNotify, onUpdateCache],
  );

  // Render Cleanup tab shell immediately (0ms), deferring initial scan past first paint.
  // Skip re-scanning when switching back to Cleanup with cached results already present.
  useEffect(() => {
    if (!active) return;
    if (junkReport !== null) {
      setLoadingJunk(false);
      return;
    }
    let cancelled = false;
    let timer: number | null = null;
    const raf = window.requestAnimationFrame(() => {
      timer = window.setTimeout(() => {
        if (!cancelled) {
          void scanJunk(false);
        }
      }, 0);
    });
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(raf);
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [active, junkReport, scanJunk]);

  // Update Cleanup bottom-nav badge with total actionable junk + duplicate copies.
  useEffect(() => {
    const junkItems = (junkReport?.categories ?? []).reduce((s, c) => s + c.itemCount, 0);
    const dupCopies = (dupReport?.groups ?? []).reduce(
      (s, g) => s + Math.max(0, g.files.length - 1),
      0,
    );
    onCountChange(junkItems + dupCopies);
  }, [junkReport, dupReport, onCountChange]);

  // Cancel any running duplicate scan cleanly if the user backgrounds or leaves the tab.
  useEffect(() => {
    const cancelIfHidden = () => {
      if (document.visibilityState === "hidden") {
        void api.androidCancelCleanupScan();
      }
    };
    document.addEventListener("visibilitychange", cancelIfHidden);
    return () => {
      document.removeEventListener("visibilitychange", cancelIfHidden);
      void api.androidCancelCleanupScan();
    };
  }, []);

  const handleRefreshAll = useCallback(() => {
    if (loadingJunk || executing) return;
    void scanJunk(true);
    setAppCachesRefresh((n) => n + 1);
  }, [executing, loadingJunk, scanJunk]);

  const handleAppCachesChange = useCallback(
    (next: AndroidAppCachesResponse) => {
      onUpdateCache((prev) => ({ ...prev, appCaches: next }));
    },
    [onUpdateCache],
  );

  const handleScanDuplicates = useCallback(async () => {
    setScanningDups(true);
    try {
      const next = await api.androidScanDuplicates(dupMinSize);
      if (!mountedRef.current) return;
      const nextKeep: Record<string, string> = {};
      const nextSelected = new Set<string>();
      for (const group of next.groups) {
        const keep =
          group.files.find((f) => f.suggestedKeep)?.path ?? group.files[0]?.path;
        if (keep) {
          nextKeep[group.hash] = keep;
          for (const f of group.files) {
            if (f.path !== keep) {
              nextSelected.add(f.path);
            }
          }
        }
      }
      onUpdateCache((prev) => ({
        ...prev,
        dupReport: next,
        keepByHash: nextKeep,
        selectedDupPaths: nextSelected,
      }));
    } catch (err) {
      if (mountedRef.current) {
        onNotify("error", `Duplicate scan failed: ${String(err)}`);
      }
    } finally {
      if (mountedRef.current) {
        setScanningDups(false);
      }
    }
  }, [dupMinSize, onNotify, onUpdateCache]);

  const handleCancelDuplicates = useCallback(() => {
    void api.androidCancelCleanupScan();
  }, []);

  const toggleCategoryExpand = (catId: string) => {
    setExpandedCats((prev) => {
      const next = new Set(prev);
      if (next.has(catId)) {
        next.delete(catId);
      } else {
        next.add(catId);
        setVisibleLimits((lims) =>
          lims[catId] ? lims : { ...lims, [catId]: CATEGORY_PAGE_SIZE },
        );
      }
      return next;
    });
  };

  const toggleCategorySelection = (cat: AndroidJunkCategory) => {
    onUpdateCache((prev) => {
      const next = new Set(prev.selectedJunkPaths);
      const allSelected = cat.items.every((i) => prev.selectedJunkPaths.has(i.path));
      for (const item of cat.items) {
        if (allSelected) next.delete(item.path);
        else next.add(item.path);
      }
      return { ...prev, selectedJunkPaths: next };
    });
  };

  const toggleJunkItem = (path: string) => {
    onUpdateCache((prev) => {
      const next = new Set(prev.selectedJunkPaths);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return { ...prev, selectedJunkPaths: next };
    });
  };

  const handleSelectKeep = (hash: string, newKeepPath: string) => {
    onUpdateCache((prev) => {
      const group = prev.dupReport?.groups.find((g) => g.hash === hash);
      if (!group) return prev;
      const prevKeepPath = prev.keepByHash[hash];
      const nextSelected = new Set(prev.selectedDupPaths);
      nextSelected.delete(newKeepPath);
      if (prevKeepPath && prevKeepPath !== newKeepPath) {
        nextSelected.add(prevKeepPath);
      }
      return {
        ...prev,
        keepByHash: { ...prev.keepByHash, [hash]: newKeepPath },
        selectedDupPaths: nextSelected,
      };
    });
  };

  const toggleDupPath = (path: string) => {
    onUpdateCache((prev) => {
      const next = new Set(prev.selectedDupPaths);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return { ...prev, selectedDupPaths: next };
    });
  };

  const selectedSummary = useMemo(() => {
    const sizeByPath = new Map<string, number>();
    for (const cat of junkReport?.categories ?? []) {
      for (const item of cat.items) {
        sizeByPath.set(item.path, item.sizeBytes);
      }
    }
    for (const group of dupReport?.groups ?? []) {
      for (const file of group.files) {
        if (!sizeByPath.has(file.path)) {
          sizeByPath.set(file.path, file.sizeBytes);
        }
      }
    }
    const merged = new Set<string>([...selectedJunkPaths, ...selectedDupPaths]);
    const paths = Array.from(merged);
    const bytes = paths.reduce((sum, p) => sum + (sizeByPath.get(p) ?? 0), 0);
    return { paths, bytes };
  }, [junkReport, dupReport, selectedJunkPaths, selectedDupPaths]);

  const handleExecuteDelete = async () => {
    if (selectedSummary.paths.length === 0) return;
    setExecuting(true);
    setConfirmOpen(false);
    try {
      const res = await api.androidDeletePaths(selectedSummary.paths);
      const deletedSet = new Set(
        selectedSummary.paths.filter((p) => !res.failures.some((f) => f.path === p)),
      );

      if (dupReport && res.deletedCount > 0) {
        const nextGroups = dupReport.groups
          .map((g) => {
            const remaining = g.files.filter((f) => !deletedSet.has(f.path));
            if (remaining.length < 2) return null;
            return {
              ...g,
              files: remaining,
              reclaimableBytes: g.fileSize * (remaining.length - 1),
            };
          })
          .filter((g): g is NonNullable<typeof g> => g !== null);

        onUpdateCache((prev) => {
          const nextDupSel = new Set(prev.selectedDupPaths);
          for (const p of deletedSet) nextDupSel.delete(p);
          return {
            ...prev,
            dupReport: prev.dupReport
              ? {
                  ...prev.dupReport,
                  groups: nextGroups,
                  duplicateGroupCount: nextGroups.length,
                  duplicateFileCount: nextGroups.reduce((s, g) => s + g.files.length, 0),
                  totalReclaimableBytes: nextGroups.reduce((s, g) => s + g.reclaimableBytes, 0),
                }
              : null,
            selectedDupPaths: nextDupSel,
          };
        });
      }

      const skippedSuffix =
        res.failures.length > 0 ? ` (${res.failures.length} skipped)` : "";
      if (res.deletedCount > 0) {
        onNotify(
          "success",
          `Removed ${res.deletedCount} item(s), freed ${formatBytesDecimalOrIec(res.freedBytes)}${skippedSuffix}`,
        );
      } else if (res.failures.length > 0) {
        onNotify("error", res.failures[0].reason || "No items could be removed.");
      }

      void scanJunk(false);
    } catch (err) {
      onNotify("error", formatCalmDeleteError(err));
    } finally {
      if (mountedRef.current) {
        setExecuting(false);
      }
    }
  };

  const junkCategories = junkReport?.categories ?? [];

  return (
    <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
      <div className="shrink-0 px-4 pt-2 pb-2 flex items-center justify-between gap-2">
        <span
          className="text-xs font-medium"
          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
        >
          {loadingJunk
            ? "Scanning storage..."
            : junkCategories.length > 0
              ? `${junkCategories.length} cleanup categories`
              : "Storage looks clean"}
        </span>
        <button
          type="button"
          onClick={handleRefreshAll}
          disabled={loadingJunk || executing}
          className="h-9 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer shrink-0 active:scale-95 transition-transform disabled:opacity-70"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
        >
          <RefreshCw size={13} className={loadingJunk ? "animate-spin" : ""} />
          <span>Scan</span>
        </button>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto px-4 pb-6 space-y-3">
        {/* Pass 1: Public Storage Junk */}
        <section className="space-y-2.5">
          {loadingJunk ? (
            <div className="space-y-2.5" aria-busy="true" aria-label="Scanning public junk">
              <div
                className="rounded-[24px] p-4 flex items-center gap-3"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
              >
                <MorphingLoader size={34} label="Scanning public junk" />
                <div className="min-w-0">
                  <div className="text-xs font-semibold">Scanning public storage...</div>
                  <div
                    className="text-[11px]"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    Checking thumbnails, trash, logs, old backups &amp; empty folders
                  </div>
                </div>
              </div>
              {[0, 1, 2].map((idx) => (
                <div
                  key={idx}
                  className="h-16 rounded-[22px] animate-pulse"
                  style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
                />
              ))}
            </div>
          ) : junkCategories.length === 0 ? (
            <div
              className="rounded-[26px] p-5 text-center space-y-1.5"
              style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
            >
              <Sparkles
                size={24}
                className="mx-auto"
                style={{ color: "var(--md-sys-color-success)" }}
              />
              <div className="text-sm font-semibold">Shared storage looks clean</div>
              <p
                className="text-xs"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                No reclaimable thumbnails, trash, logs, or empty folders found.
              </p>
            </div>
          ) : (
            junkCategories.map((cat) => {
              const selectedCount = cat.items.filter((i) =>
                selectedJunkPaths.has(i.path),
              ).length;
              const allSelected = selectedCount === cat.items.length && cat.items.length > 0;
              const someSelected = selectedCount > 0 && !allSelected;
              const expanded = expandedCats.has(cat.id);
              const visibleLimit = visibleLimits[cat.id] ?? CATEGORY_PAGE_SIZE;
              const visibleItems = expanded ? cat.items.slice(0, visibleLimit) : [];
              const remaining = Math.max(0, cat.items.length - visibleItems.length);

              return (
                <div
                  key={cat.id}
                  className="rounded-[22px] overflow-hidden"
                  style={{
                    backgroundColor:
                      selectedCount > 0
                        ? "var(--md-sys-color-surface-container-high)"
                        : "var(--md-sys-color-surface-container-low)",
                    border:
                      selectedCount > 0
                        ? "1px solid var(--md-sys-color-primary)"
                        : "1px solid transparent",
                  }}
                >
                  <div className="p-3.5 flex items-start gap-3">
                    <button
                      type="button"
                      onClick={() => toggleCategorySelection(cat)}
                      aria-label={`Toggle ${cat.title}`}
                      className="mt-0.5 w-5 h-5 rounded-md shrink-0 flex items-center justify-center cursor-pointer"
                      style={{
                        backgroundColor:
                          allSelected || someSelected
                            ? "var(--md-sys-color-primary)"
                            : "var(--md-sys-color-surface-container-highest)",
                        color: "var(--md-sys-color-on-primary)",
                      }}
                    >
                      {allSelected ? (
                        <Check size={13} strokeWidth={3} />
                      ) : someSelected ? (
                        <span className="w-2.5 h-0.5 rounded-full bg-current" />
                      ) : null}
                    </button>

                    <button
                      type="button"
                      onClick={() => toggleCategoryExpand(cat.id)}
                      className="min-w-0 flex-1 text-left cursor-pointer space-y-1"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <span className="text-sm font-medium truncate">{cat.title}</span>
                          {cat.requiresReview && (
                            <span
                              className="text-[10px] font-semibold px-1.5 py-0.5 rounded-full shrink-0"
                              style={{
                                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                                color: "var(--md-sys-color-warning)",
                              }}
                            >
                              Review
                            </span>
                          )}
                        </div>
                        <div className="flex items-center gap-1 shrink-0">
                          <span className="text-xs font-semibold tabular-nums">
                            {cat.totalBytes > 0
                              ? formatBytesDecimalOrIec(cat.totalBytes)
                              : `${cat.itemCount}`}
                          </span>
                          {expanded ? (
                            <ChevronDown size={15} style={{ color: "var(--md-sys-color-on-surface-variant)" }} />
                          ) : (
                            <ChevronRight size={15} style={{ color: "var(--md-sys-color-on-surface-variant)" }} />
                          )}
                        </div>
                      </div>
                      <p
                        className="text-[11px] leading-snug"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        {cat.description} ({selectedCount}/{cat.itemCount} selected)
                      </p>
                    </button>
                  </div>

                  {expanded && (
                    <div
                      className="px-3.5 pb-3 pt-2 space-y-1.5 max-h-72 overflow-y-auto"
                      style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
                    >
                      {visibleItems.map((item) => {
                        const checked = selectedJunkPaths.has(item.path);
                        return (
                          <button
                            key={item.path}
                            type="button"
                            onClick={() => toggleJunkItem(item.path)}
                            className="w-full rounded-xl px-2.5 py-2 flex items-center gap-2.5 text-left cursor-pointer"
                            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
                          >
                            <span
                              className="w-4 h-4 rounded shrink-0 flex items-center justify-center"
                              style={{
                                backgroundColor: checked
                                  ? "var(--md-sys-color-primary)"
                                  : "var(--md-sys-color-surface-container-highest)",
                                color: "var(--md-sys-color-on-primary)",
                              }}
                            >
                              {checked && <Check size={11} strokeWidth={3} />}
                            </span>
                            {cat.id === "obsolete_apks" && (
                              <AndroidApkIcon path={item.path} name={item.name} size={30} />
                            )}
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-1.5 min-w-0">
                                <span className="text-[11px] font-medium whitespace-nowrap overflow-hidden">
                                  {middleTruncate(item.name, 26)}
                                </span>
                                {item.badge && (
                                  <span
                                    className="text-[9px] font-semibold px-1.5 py-0.5 rounded-full shrink-0"
                                    style={{
                                      backgroundColor:
                                        item.badge === "Already installed" ||
                                        item.badge === "Older version"
                                          ? "var(--md-sys-color-primary-container)"
                                          : "var(--md-sys-color-surface-container-highest)",
                                      color:
                                        item.badge === "Already installed" ||
                                        item.badge === "Older version"
                                          ? "var(--md-sys-color-on-primary-container)"
                                          : "var(--md-sys-color-on-surface-variant)",
                                    }}
                                  >
                                    {item.badge}
                                  </span>
                                )}
                              </div>
                              <div
                                className="text-[10px] font-mono whitespace-nowrap overflow-hidden"
                                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                              >
                                {middleTruncate(shortPath(item.path), 36)}
                              </div>
                            </div>
                            <span className="text-[11px] font-medium tabular-nums shrink-0">
                              {item.sizeBytes > 0
                                ? formatBytesDecimalOrIec(item.sizeBytes)
                                : item.isDir
                                  ? "Empty"
                                  : "0 B"}
                            </span>
                          </button>
                        );
                      })}

                      {remaining > 0 && (
                        <button
                          type="button"
                          onClick={() =>
                            setVisibleLimits((prev) => ({
                              ...prev,
                              [cat.id]: (prev[cat.id] ?? CATEGORY_PAGE_SIZE) + CATEGORY_PAGE_SIZE,
                            }))
                          }
                          className="w-full h-8 rounded-full text-[11px] font-medium cursor-pointer"
                          style={{
                            backgroundColor: "var(--md-sys-color-surface-container-low)",
                            color: "var(--md-sys-color-primary)",
                          }}
                        >
                          Show {Math.min(CATEGORY_PAGE_SIZE, remaining)} more ({remaining} remaining)
                        </button>
                      )}
                    </div>
                  )}
                </div>
              );
            })
          )}
        </section>

        {/* Pass 2: 3-Tier Exact Duplicate Finder */}
        <AndroidDuplicatesSection
          report={dupReport}
          scanning={scanningDups}
          minSizeBytes={dupMinSize}
          selectedPaths={selectedDupPaths}
          keepByHash={keepByHash}
          onChangeMinSize={setDupMinSize}
          onScan={() => void handleScanDuplicates()}
          onCancel={handleCancelDuplicates}
          onSelectKeep={handleSelectKeep}
          onTogglePath={toggleDupPath}
        />

        {/* Read-Only App Caches Card (directly inside Cleanup — no new bottom-nav tab) */}
        <div ref={appCachesAnchorRef} className="scroll-mt-2">
          <AndroidAppCachesCard
            active={active}
            cachedData={appCaches}
            onDataChange={handleAppCachesChange}
            refreshSignal={appCachesRefresh}
            onNotify={onNotify}
            onRegisterBackHandler={onRegisterBackHandler}
          />
        </div>
      </div>

      {selectedSummary.paths.length > 0 && (
        <div
          className="shrink-0 px-4 py-3"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-low)",
            borderTop: "1px solid var(--md-sys-color-outline-variant)",
          }}
        >
          <SquircleButton
            variant="filled"
            size="lg"
            disabled={executing}
            onClick={() => setConfirmOpen(true)}
            icon={<Trash2 size={16} />}
            className="w-full justify-center"
          >
            {executing
              ? "Cleaning..."
              : `Clean ${selectedSummary.paths.length} item(s)${selectedSummary.bytes > 0 ? ` · ${formatBytesDecimalOrIec(selectedSummary.bytes)}` : ""}`}
          </SquircleButton>
        </div>
      )}

      {typeof document !== "undefined" &&
        createPortal(
          <div
            data-swipe-block={confirmOpen ? "true" : undefined}
            data-android-overlay={confirmOpen ? "true" : undefined}
            style={{ position: "relative", zIndex: 75 }}
          >
            <ConfirmModal
              open={confirmOpen}
              title="Delete Selected Items?"
              description={`This will permanently remove ${selectedSummary.paths.length} selected item(s) (${formatBytesDecimalOrIec(selectedSummary.bytes)}) from public storage and refresh Gallery entries. Active WhatsApp databases, .nomedia, Android/data, and system files are never touched.`}
              paths={selectedSummary.paths.slice(0, 50)}
              confirmLabel="Clean Selected"
              danger
              busy={executing}
              onCancel={() => setConfirmOpen(false)}
              onConfirm={() => void handleExecuteDelete()}
            />
          </div>,
          document.body,
        )}
    </div>
  );
}
