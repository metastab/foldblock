import {
  Check,
  ChevronDown,
  ChevronRight,
  Info,
  RefreshCw,
  Sparkles,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "../api/tauri";
import { ConfirmModal } from "../components/common/UiPrimitives";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { AndroidAppCachesCard } from "./AndroidAppCachesCard";
import { AndroidDuplicatesSection } from "./AndroidDuplicatesSection";
import {
  ANDROID_PRIMARY_ROOT,
  type AndroidDuplicateReport,
  type AndroidJunkCategory,
  type AndroidJunkReport,
  formatBytesDecimalOrIec,
  formatCalmDeleteError,
} from "./androidHelpers";

const DEFAULT_DUP_MIN_BYTES = 50 * 1024;

interface AndroidCleanupViewProps {
  onCountChange: (count: number) => void;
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
  onCountChange,
  onNotify,
  onRegisterBackHandler,
}: AndroidCleanupViewProps) {
  const [junkReport, setJunkReport] = useState<AndroidJunkReport | null>(null);
  const [loadingJunk, setLoadingJunk] = useState(true);
  const [selectedJunkPaths, setSelectedJunkPaths] = useState<Set<string>>(new Set());
  const [expandedCats, setExpandedCats] = useState<Set<string>>(new Set());

  const [dupReport, setDupReport] = useState<AndroidDuplicateReport | null>(null);
  const [scanningDups, setScanningDups] = useState(false);
  const [dupMinSize, setDupMinSize] = useState<number>(DEFAULT_DUP_MIN_BYTES);
  const [selectedDupPaths, setSelectedDupPaths] = useState<Set<string>>(new Set());
  const [keepByHash, setKeepByHash] = useState<Record<string, string>>({});

  const [appCachesRefresh, setAppCachesRefresh] = useState(0);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [executing, setExecuting] = useState(false);

  const scanJunk = useCallback(async () => {
    setLoadingJunk(true);
    try {
      const next = await api.androidScanJunk();
      setJunkReport(next);
      // Pre-select strictly safe default categories; review-only items start unchecked.
      const defaults = new Set<string>();
      for (const cat of next.categories) {
        if (cat.defaultSelected) {
          for (const item of cat.items) {
            defaults.add(item.path);
          }
        }
      }
      setSelectedJunkPaths(defaults);
    } catch (err) {
      onNotify("error", `Cleanup scan failed: ${String(err)}`);
    } finally {
      setLoadingJunk(false);
    }
  }, [onNotify]);

  useEffect(() => {
    void scanJunk();
  }, [scanJunk]);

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
    void scanJunk();
    setAppCachesRefresh((n) => n + 1);
  }, [scanJunk]);

  const handleScanDuplicates = useCallback(async () => {
    setScanningDups(true);
    try {
      const next = await api.androidScanDuplicates(dupMinSize);
      setDupReport(next);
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
      setKeepByHash(nextKeep);
      setSelectedDupPaths(nextSelected);
    } catch (err) {
      onNotify("error", `Duplicate scan failed: ${String(err)}`);
    } finally {
      setScanningDups(false);
    }
  }, [dupMinSize, onNotify]);

  const handleCancelDuplicates = useCallback(() => {
    void api.androidCancelCleanupScan();
  }, []);

  const toggleCategoryExpand = (catId: string) => {
    setExpandedCats((prev) => {
      const next = new Set(prev);
      if (next.has(catId)) next.delete(catId);
      else next.add(catId);
      return next;
    });
  };

  const toggleCategorySelection = (cat: AndroidJunkCategory) => {
    setSelectedJunkPaths((prev) => {
      const next = new Set(prev);
      const allSelected = cat.items.every((i) => prev.has(i.path));
      for (const item of cat.items) {
        if (allSelected) next.delete(item.path);
        else next.add(item.path);
      }
      return next;
    });
  };

  const toggleJunkItem = (path: string) => {
    setSelectedJunkPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const handleSelectKeep = (hash: string, newKeepPath: string) => {
    const group = dupReport?.groups.find((g) => g.hash === hash);
    if (!group) return;
    const prevKeepPath = keepByHash[hash];
    setKeepByHash((prev) => ({ ...prev, [hash]: newKeepPath }));
    setSelectedDupPaths((prev) => {
      const next = new Set(prev);
      next.delete(newKeepPath);
      if (prevKeepPath && prevKeepPath !== newKeepPath) {
        next.add(prevKeepPath);
      }
      return next;
    });
  };

  const toggleDupPath = (path: string) => {
    setSelectedDupPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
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

      // Update cached duplicate report in-place so deleted copies vanish immediately.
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

        setDupReport({
          ...dupReport,
          groups: nextGroups,
          duplicateGroupCount: nextGroups.length,
          duplicateFileCount: nextGroups.reduce((s, g) => s + g.files.length, 0),
          totalReclaimableBytes: nextGroups.reduce((s, g) => s + g.reclaimableBytes, 0),
        });
        setSelectedDupPaths((prev) => {
          const next = new Set(prev);
          for (const p of deletedSet) next.delete(p);
          return next;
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

      void scanJunk();
    } catch (err) {
      onNotify("error", formatCalmDeleteError(err));
    } finally {
      setExecuting(false);
    }
  };

  const junkCategories = junkReport?.categories ?? [];

  return (
    <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
      <div className="shrink-0 px-4 pt-2 pb-2 flex items-center justify-between gap-2">
        <div
          className="rounded-2xl px-3 py-2 flex items-center gap-2 text-[11px] flex-1 min-w-0"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-low)",
            color: "var(--md-sys-color-on-surface-variant)",
          }}
        >
          <Info size={13} className="shrink-0" style={{ color: "var(--md-sys-color-primary)" }} />
          <span className="truncate">Public shared storage · Android/data skipped</span>
        </div>
        <button
          type="button"
          onClick={handleRefreshAll}
          disabled={loadingJunk || executing}
          className="h-9 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer shrink-0 disabled:opacity-60"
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
            <div
              className="rounded-[26px] py-10 flex flex-col items-center gap-3"
              style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
            >
              <MorphingLoader size={40} label="Scanning public junk" />
              <span
                className="text-xs"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                Checking thumbnails, trash, logs, old backups &amp; empty folders...
              </span>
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
                      className="px-3.5 pb-3 pt-2 space-y-1.5 max-h-64 overflow-y-auto"
                      style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
                    >
                      {cat.items.map((item) => {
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
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-1.5 min-w-0">
                                <span className="text-[11px] font-medium truncate">
                                  {item.name}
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
                                className="text-[10px] font-mono truncate"
                                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                              >
                                {shortPath(item.path)}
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
        <AndroidAppCachesCard
          refreshSignal={appCachesRefresh}
          onNotify={onNotify}
          onRegisterBackHandler={onRegisterBackHandler}
        />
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
    </div>
  );
}
