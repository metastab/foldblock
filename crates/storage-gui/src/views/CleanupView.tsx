import {
  Check,
  CheckCircle2,
  FolderOpen,
  HelpCircle,
  Play,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, formatBytesIec } from "../api/tauri";
import type {
  ActionPlan,
  CleanupExecutionResult,
  CleanupItem,
  CleanupProgressEvent,
  CleanupTargetKind,
  QueuedCleanupArtifact,
} from "../api/types";
import {
  ConfirmModal,
  EmptyStateCard,
  RiskPill,
} from "../components/common/UiPrimitives";
import { RightDrawer } from "../components/layout/RightDrawer";
import { DesktopFileThumb } from "../components/common/DesktopMediaIcon";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { WavyProgressLinear } from "../components/m3/WavyProgressLinear";

type CategoryFilter = "all" | "review_only" | CleanupTargetKind;

const TARGET_LABELS: Record<CleanupTargetKind, string> = {
  pacman: "Pacman",
  aur: "AUR",
  journal: "Journal",
  shaders: "Shaders",
  temp: "Temp",
  recyclebin: "Recycle Bin",
  devcache: "Dev",
  browser: "Browsers",
  appcache: "Apps",
  updates: "Updates",
  review: "Review",
  thumbnails: "Thumbnails",
  emptydirs: "Empty Folders",
  trash: "Trash",
  downloads: "Downloads",
};

function itemKey(item: CleanupItem): string {
  return `${item.target}:${item.path}`;
}

function artifactKey(a: QueuedCleanupArtifact): string {
  return `artifact:${a.path}`;
}

function revealablePath(item: CleanupItem): string | null {
  if (item.action_mode === "empty_recycle_bin" || item.path === "Recycle Bin") {
    return null;
  }
  if (item.action_mode === "remove_matching_files" || item.path.includes("*")) {
    const idx = Math.max(item.path.lastIndexOf("\\"), item.path.lastIndexOf("/"));
    return idx > 0 ? item.path.slice(0, idx) : null;
  }
  return item.path;
}

interface CleanupViewProps {
  platform?: "linux" | "windows";
  refreshTick: number;
  searchQuery: string;
  drawerOpen: boolean;
  queuedArtifacts: QueuedCleanupArtifact[];
  onRemoveQueuedArtifact: (path: string) => void;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  onPlanCountChange: (count: number) => void;
  onNotify: (kind: "success" | "error", message: string) => void;
}

export function CleanupView({
  platform = "linux",
  refreshTick,
  searchQuery,
  drawerOpen,
  queuedArtifacts,
  onRemoveQueuedArtifact,
  onOpenDrawer,
  onCloseDrawer,
  onPlanCountChange,
  onNotify,
}: CleanupViewProps) {
  const [plan, setPlan] = useState<ActionPlan | null>(null);
  const [loading, setLoading] = useState(true);
  const [selectedKeys, setSelectedKeys] = useState<Set<string>>(new Set());
  const [categoryFilter, setCategoryFilter] = useState<CategoryFilter>("all");
  const [executing, setExecuting] = useState(false);
  const [progress, setProgress] = useState<CleanupProgressEvent | null>(null);
  const [lastResult, setLastResult] = useState<CleanupExecutionResult | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);

  const scanPlan = useCallback(async () => {
    setLoading(true);
    try {
      const next = await api.scanCleanup();
      setPlan(next);
      onPlanCountChange(next.items.length);
      setSelectedKeys((prev) => {
        // Auto-select only safe, low-risk items; never auto-select "let you decide" items.
        const defaults = new Set(
          next.items
            .filter((i) => i.risk_tier === "low" && !i.user_decides)
            .map(itemKey),
        );
        for (const q of queuedArtifacts) {
          defaults.add(artifactKey(q));
        }
        for (const k of prev) {
          if (k.startsWith("artifact:")) defaults.add(k);
        }
        return defaults;
      });
    } catch (err) {
      onNotify("error", `Cleanup scan failed: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onNotify, onPlanCountChange, queuedArtifacts]);

  useEffect(() => {
    void scanPlan();
  }, [scanPlan, refreshTick]);

  // Auto-select newly queued artifacts from Analyzer
  useEffect(() => {
    if (queuedArtifacts.length > 0) {
      setSelectedKeys((prev) => {
        const next = new Set(prev);
        for (const art of queuedArtifacts) {
          next.add(artifactKey(art));
        }
        return next;
      });
    }
  }, [queuedArtifacts]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    api
      .onCleanupProgress((ev) => {
        setProgress(ev);
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const allPlanItems = useMemo(() => plan?.items ?? [], [plan]);

  const safeSummary = useMemo(() => {
    const safe = allPlanItems.filter((i) => !i.user_decides);
    return {
      count: safe.length,
      bytes: safe.reduce((sum, i) => sum + i.reclaimable_bytes, 0),
    };
  }, [allPlanItems]);

  const reviewSummary = useMemo(() => {
    const review = allPlanItems.filter((i) => i.user_decides);
    return {
      count: review.length,
      bytes: review.reduce((sum, i) => sum + i.reclaimable_bytes, 0),
    };
  }, [allPlanItems]);

  const categoryStats = useMemo(() => {
    const map = new Map<CleanupTargetKind, { count: number; bytes: number }>();
    for (const item of allPlanItems) {
      const cur = map.get(item.target) ?? { count: 0, bytes: 0 };
      cur.count += 1;
      cur.bytes += item.reclaimable_bytes;
      map.set(item.target, cur);
    }
    return Array.from(map.entries()).sort((a, b) => b[1].bytes - a[1].bytes);
  }, [allPlanItems]);

  const filteredItems = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return allPlanItems
      .filter((i) => {
        if (categoryFilter === "review_only" && !i.user_decides) return false;
        if (
          categoryFilter !== "all" &&
          categoryFilter !== "review_only" &&
          i.target !== categoryFilter
        ) {
          return false;
        }
        if (!q) return true;
        return (
          i.description.toLowerCase().includes(q) ||
          i.path.toLowerCase().includes(q) ||
          i.target.toLowerCase().includes(q) ||
          (i.note?.toLowerCase().includes(q) ?? false)
        );
      })
      .sort((a, b) => b.reclaimable_bytes - a.reclaimable_bytes);
  }, [allPlanItems, categoryFilter, searchQuery]);

  const safeItems = useMemo(
    () => filteredItems.filter((i) => !i.user_decides),
    [filteredItems],
  );
  const reviewItems = useMemo(
    () => filteredItems.filter((i) => i.user_decides),
    [filteredItems],
  );

  const filteredArtifacts = useMemo(() => {
    if (categoryFilter !== "all") return [];
    const q = searchQuery.trim().toLowerCase();
    if (!q) return queuedArtifacts;
    return queuedArtifacts.filter(
      (a) =>
        a.name.toLowerCase().includes(q) ||
        a.path.toLowerCase().includes(q) ||
        a.badge.toLowerCase().includes(q),
    );
  }, [categoryFilter, queuedArtifacts, searchQuery]);

  const selectedPlanItems = useMemo(
    () => allPlanItems.filter((i) => selectedKeys.has(itemKey(i))),
    [allPlanItems, selectedKeys],
  );

  const selectedReviewCount = useMemo(
    () => selectedPlanItems.filter((i) => i.user_decides).length,
    [selectedPlanItems],
  );

  const selectedArtifacts = useMemo(
    () => queuedArtifacts.filter((a) => selectedKeys.has(artifactKey(a))),
    [queuedArtifacts, selectedKeys],
  );

  const selectedBytes = useMemo(
    () =>
      selectedPlanItems.reduce((sum, i) => sum + i.reclaimable_bytes, 0) +
      selectedArtifacts.reduce((sum, a) => sum + a.bytes, 0),
    [selectedArtifacts, selectedPlanItems],
  );

  const queuedBytes = useMemo(
    () => queuedArtifacts.reduce((sum, a) => sum + a.bytes, 0),
    [queuedArtifacts],
  );

  const toggleKey = (key: string) => {
    setSelectedKeys((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
    onOpenDrawer();
  };

  const handleReveal = async (item: CleanupItem, e: React.MouseEvent) => {
    e.stopPropagation();
    const target = revealablePath(item);
    if (!target) return;
    try {
      await api.revealInFileManager(target);
    } catch (err) {
      onNotify("error", `Could not open location: ${String(err)}`);
    }
  };

  const executeSelected = async () => {
    if (selectedPlanItems.length === 0 && selectedArtifacts.length === 0) return;
    setConfirmOpen(false);
    setExecuting(true);
    setProgress({
      percent: 5,
      message: "Preparing cleanup execution...",
      current_item: null,
    });
    try {
      let totalFreed = 0;
      let totalCount = 0;
      const allMessages: string[] = [];

      if (plan && selectedPlanItems.length > 0) {
        const res = await api.executeCleanup(
          plan.plan_digest,
          selectedPlanItems.map(itemKey),
        );
        totalFreed += res.reclaimed_bytes_estimated;
        totalCount += res.executed_items;
        allMessages.push(...res.messages);
      }

      for (let i = 0; i < selectedArtifacts.length; i += 1) {
        const art = selectedArtifacts[i];
        setProgress({
          percent: Math.min(95, 50 + Math.round(((i + 1) / selectedArtifacts.length) * 45)),
          message: `Removing build artifact ${art.name}...`,
          current_item: art.path,
        });
        const freed = await api.deleteAnalyzerPath(art.path);
        totalFreed += freed;
        totalCount += 1;
        allMessages.push(`${art.path}: deleted (${formatBytesIec(freed)})`);
        onRemoveQueuedArtifact(art.path);
      }

      setProgress({ percent: 100, message: "Cleanup complete", current_item: null });
      setLastResult({
        plan_digest: plan?.plan_digest ?? "queued",
        executed_items: totalCount,
        reclaimed_bytes_estimated: totalFreed,
        messages: allMessages,
      });
      onNotify(
        "success",
        `Reclaimed ${formatBytesIec(totalFreed)} across ${totalCount} item(s).`,
      );
      await scanPlan();
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setExecuting(false);
    }
  };

  const renderCleanupRow = (item: CleanupItem) => {
    const key = itemKey(item);
    const checked = selectedKeys.has(key);
    const canReveal = revealablePath(item) !== null;
    const isReview = Boolean(item.user_decides);
    return (
      <div
        key={key}
        onClick={() => toggleKey(key)}
        className="rounded-[24px] p-4 flex items-center justify-between gap-4 cursor-pointer transition-colors"
        style={{
          backgroundColor: checked
            ? "var(--md-sys-color-surface-container-high)"
            : "var(--md-sys-color-surface-container-low)",
          boxShadow: checked
            ? isReview
              ? "inset 0 0 0 2px var(--md-sys-color-warning)"
              : "inset 0 0 0 2px var(--md-sys-color-primary)"
            : "none",
        }}
      >
        <div className="flex items-start gap-3.5 min-w-0">
          <div
            className="w-6 h-6 rounded-lg flex items-center justify-center shrink-0 mt-0.5 transition-colors"
            style={{
              backgroundColor: checked
                ? isReview
                  ? "var(--md-sys-color-warning)"
                  : "var(--md-sys-color-primary)"
                : "var(--md-sys-color-surface-container-highest)",
              color: checked ? "var(--md-sys-color-on-primary)" : "transparent",
            }}
          >
            <Check size={14} strokeWidth={3} />
          </div>
          {/\.(exe|msi|appimage|deb|rpm|pkg\.tar\.zst)$/i.test(item.path) && (
            <DesktopFileThumb
              path={item.path}
              name={item.path.split(/[\\/]/).pop() ?? item.path}
              size={30}
              platform={platform}
            />
          )}
          <div className="min-w-0 space-y-1">
            <div className="flex items-center gap-2 flex-wrap">
              <span
                className="px-2 py-0.5 rounded-full text-[11px] font-semibold uppercase"
                style={{
                  backgroundColor: "var(--md-sys-color-secondary-container)",
                  color: "var(--md-sys-color-on-secondary-container)",
                }}
              >
                {TARGET_LABELS[item.target] ?? item.target}
              </span>
              <span className="text-sm font-semibold">{item.description}</span>
              {isReview ? (
                <span
                  className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[11px] font-semibold tracking-tight shrink-0"
                  style={{
                    backgroundColor: "var(--md-sys-color-warning-container)",
                    color: "var(--md-sys-color-warning)",
                  }}
                >
                  <HelpCircle size={11} /> Let you decide
                </span>
              ) : (
                <RiskPill risk={item.risk_tier} />
              )}
              {item.requires_root && (
                <span
                  className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px]"
                  style={{
                    backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    color: "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  <ShieldAlert size={11} /> Polkit root
                </span>
              )}
            </div>
            {item.note && (
              <div
                className="text-xs leading-snug"
                style={{
                  color: isReview
                    ? "var(--md-sys-color-warning)"
                    : "var(--md-sys-color-on-surface-variant)",
                  opacity: isReview ? 0.92 : 0.85,
                }}
              >
                {item.note}
              </div>
            )}
            <div
              className="text-xs font-mono truncate selectable-text"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              title={item.path}
            >
              {item.path}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-2.5 shrink-0">
          {canReveal && (
            <button
              type="button"
              title={platform === "windows" ? "Reveal in Explorer" : "Reveal in File Manager"}
              onClick={(e) => void handleReveal(item, e)}
              className="p-2 rounded-full cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-highest)]"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              <FolderOpen size={15} />
            </button>
          )}
          <div className="text-right min-w-[72px]">
            <div className="text-base font-semibold tabular-nums">
              {formatBytesIec(item.reclaimable_bytes)}
            </div>
            {item.keep_versions !== null && (
              <div
                className="text-[11px]"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                keep {item.keep_versions} versions
              </div>
            )}
          </div>
        </div>
      </div>
    );
  };

  if (loading && !plan && queuedArtifacts.length === 0) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center gap-3">
        <MorphingLoader size={56} label="Scanning reclaimable caches" />
        <p className="text-sm" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
          {platform === "windows"
            ? "Scanning temp, browsers, dev tools, game launchers, Squirrel updates, and caches..."
            : "Scanning pacman cache, AUR build directories, journal, and shader caches..."}
        </p>
      </div>
    );
  }

  return (
    <div className="flex-1 min-h-0 flex gap-3">
      <div className="flex-1 min-w-0 overflow-y-auto pr-1 space-y-5 pb-4">
        {/* Hero Card */}
        <section
          className="rounded-[28px] p-6 flex flex-wrap items-center justify-between gap-4"
          style={{ backgroundColor: "var(--md-sys-color-primary-container)" }}
        >
          <div style={{ color: "var(--md-sys-color-on-primary-container)" }}>
            <div className="text-xs font-medium uppercase tracking-wider opacity-80">
              {platform === "windows" ? "Safe Reclaimable Space" : "Safe Reclaimable Space"}
            </div>
            <div className="flex items-baseline gap-3 flex-wrap mt-1">
              <div className="text-3xl font-semibold tabular-nums tracking-tight">
                {formatBytesIec(safeSummary.bytes + queuedBytes)}
              </div>
              {reviewSummary.count > 0 && (
                <span
                  className="px-2.5 py-0.5 rounded-full text-xs font-semibold tabular-nums"
                  style={{
                    backgroundColor: "var(--md-sys-color-warning-container)",
                    color: "var(--md-sys-color-warning)",
                  }}
                >
                  + {formatBytesIec(reviewSummary.bytes)} to review ({reviewSummary.count})
                </span>
              )}
            </div>
            <div className="text-xs mt-1.5 opacity-85">
              Plan digest <span className="font-mono">{plan?.plan_digest.slice(0, 12) ?? "-"}</span>
              {platform === "windows"
                ? ` · ${safeSummary.count} safe item(s) · Logins, cookies & personal files untouched`
                : ` · Keep last ${plan?.keep_versions ?? 3} package versions`}
              {queuedArtifacts.length > 0 ? ` · ${queuedArtifacts.length} queued build dir(s)` : ""}
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <SquircleButton
              variant="tonal"
              size="sm"
              onClick={() => {
                const next = new Set<string>();
                allPlanItems
                  .filter((i) => i.risk_tier === "low" && !i.user_decides)
                  .forEach((i) => next.add(itemKey(i)));
                setSelectedKeys(next);
              }}
            >
              Safe Only
            </SquircleButton>
            <SquircleButton
              variant="tonal"
              size="sm"
              onClick={() => {
                const next = new Set<string>();
                allPlanItems.forEach((i) => next.add(itemKey(i)));
                queuedArtifacts.forEach((a) => next.add(artifactKey(a)));
                setSelectedKeys(next);
              }}
            >
              Select All
            </SquircleButton>
            <SquircleButton
              variant="outlined"
              size="sm"
              onClick={() => setSelectedKeys(new Set())}
            >
              None
            </SquircleButton>
            <SquircleButton
              variant="filled"
              size="sm"
              icon={<RefreshCw size={14} />}
              onClick={() => void scanPlan()}
              disabled={loading || executing}
            >
              Rescan
            </SquircleButton>
          </div>
        </section>

        {/* Category Filter Chips */}
        {allPlanItems.length > 0 && (
          <div className="flex flex-wrap items-center gap-2 px-0.5">
            <button
              type="button"
              onClick={() => setCategoryFilter("all")}
              className="px-3 py-1.5 rounded-full text-xs font-semibold cursor-pointer transition-colors"
              style={{
                backgroundColor:
                  categoryFilter === "all"
                    ? "var(--md-sys-color-primary)"
                    : "var(--md-sys-color-surface-container-high)",
                color:
                  categoryFilter === "all"
                    ? "var(--md-sys-color-on-primary)"
                    : "var(--md-sys-color-on-surface-variant)",
              }}
            >
              All ({allPlanItems.length})
            </button>
            {reviewSummary.count > 0 && (
              <button
                type="button"
                onClick={() => setCategoryFilter("review_only")}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs font-semibold cursor-pointer transition-colors"
                style={{
                  backgroundColor:
                    categoryFilter === "review_only"
                      ? "var(--md-sys-color-warning)"
                      : "var(--md-sys-color-warning-container)",
                  color:
                    categoryFilter === "review_only"
                      ? "var(--md-sys-color-on-primary)"
                      : "var(--md-sys-color-warning)",
                }}
              >
                <HelpCircle size={12} /> Let you decide ({reviewSummary.count})
              </button>
            )}
            {categoryStats.map(([target, stat]) => (
              <button
                key={target}
                type="button"
                onClick={() => setCategoryFilter(target)}
                className="px-3 py-1.5 rounded-full text-xs font-medium cursor-pointer transition-colors tabular-nums"
                style={{
                  backgroundColor:
                    categoryFilter === target
                      ? "var(--md-sys-color-secondary-container)"
                      : "var(--md-sys-color-surface-container)",
                  color:
                    categoryFilter === target
                      ? "var(--md-sys-color-on-secondary-container)"
                      : "var(--md-sys-color-on-surface-variant)",
                  boxShadow:
                    categoryFilter === target
                      ? "inset 0 0 0 1px var(--md-sys-color-primary)"
                      : "none",
                }}
              >
                {TARGET_LABELS[target] ?? target} · {formatBytesIec(stat.bytes)}
              </button>
            ))}
          </div>
        )}

        {lastResult && (
          <div
            className="rounded-[24px] p-4 flex items-start gap-3"
            style={{
              backgroundColor: "var(--md-sys-color-success-container)",
              color: "var(--md-sys-color-success)",
            }}
          >
            <CheckCircle2 size={20} className="shrink-0 mt-0.5" />
            <div className="space-y-1 text-xs min-w-0 flex-1">
              <div className="text-sm font-semibold">
                Cleanup Completed — {formatBytesIec(lastResult.reclaimed_bytes_estimated)}{" "}
                reclaimed across {lastResult.executed_items} item(s)
              </div>
              <div className="max-h-36 overflow-y-auto space-y-0.5 pr-1">
                {lastResult.messages.map((m, idx) => (
                  <div key={`${m}-${idx}`} className="font-mono opacity-90 truncate" title={m}>
                    {m}
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}

        {/* Queued Build Artifacts from Analyzer */}
        {filteredArtifacts.length > 0 && (
          <section className="space-y-2.5">
            <h3
              className="text-xs font-semibold uppercase tracking-wider px-1"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Queued Build Artifacts ({filteredArtifacts.length})
            </h3>
            {filteredArtifacts.map((art) => {
              const key = artifactKey(art);
              const checked = selectedKeys.has(key);
              return (
                <div
                  key={key}
                  onClick={() => toggleKey(key)}
                  className="rounded-[24px] p-4 flex items-center justify-between gap-4 cursor-pointer transition-colors"
                  style={{
                    backgroundColor: checked
                      ? "var(--md-sys-color-surface-container-high)"
                      : "var(--md-sys-color-surface-container-low)",
                    boxShadow: checked
                      ? "inset 0 0 0 2px var(--md-sys-color-primary)"
                      : "none",
                  }}
                >
                  <div className="flex items-start gap-3.5 min-w-0">
                    <div
                      className="w-6 h-6 rounded-lg flex items-center justify-center shrink-0 mt-0.5 transition-colors"
                      style={{
                        backgroundColor: checked
                          ? "var(--md-sys-color-primary)"
                          : "var(--md-sys-color-surface-container-highest)",
                        color: checked
                          ? "var(--md-sys-color-on-primary)"
                          : "transparent",
                      }}
                    >
                      <Check size={14} strokeWidth={3} />
                    </div>
                    <div className="min-w-0 space-y-1">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span
                          className="px-2 py-0.5 rounded-full text-[11px] font-semibold"
                          style={{
                            backgroundColor: "var(--md-sys-color-tertiary-container)",
                            color: "var(--md-sys-color-on-tertiary-container)",
                          }}
                        >
                          {art.badge}
                        </span>
                        <span className="text-sm font-semibold">{art.name}</span>
                      </div>
                      <div
                        className="text-xs font-mono truncate selectable-text"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        {art.path}
                      </div>
                    </div>
                  </div>

                  <div className="flex items-center gap-3 shrink-0">
                    <div className="text-base font-semibold tabular-nums">
                      {formatBytesIec(art.bytes)}
                    </div>
                    <button
                      type="button"
                      title="Remove from queue"
                      onClick={(e) => {
                        e.stopPropagation();
                        onRemoveQueuedArtifact(art.path);
                      }}
                      className="p-1.5 rounded-full cursor-pointer hover:bg-[var(--md-sys-color-surface-container-highest)]"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      <Trash2 size={14} />
                    </button>
                  </div>
                </div>
              );
            })}
          </section>
        )}

        {/* Empty State */}
        {safeItems.length === 0 && reviewItems.length === 0 && filteredArtifacts.length === 0 ? (
          <EmptyStateCard
            icon={<Sparkles size={26} />}
            title={
              categoryFilter === "all" && !searchQuery.trim()
                ? "System Already Tidy"
                : "No Matching Cleanup Targets"
            }
            message={
              categoryFilter !== "all" || searchQuery.trim()
                ? "Try clearing your search or switching back to the All filter."
                : platform === "windows"
                  ? "No reclaimable temp, browser caches, dev caches, app updates, shader caches, or review candidates were found."
                  : "No reclaimable pacman, AUR, journal, or GPU shader caches exceeded cleanup thresholds."
            }
          />
        ) : (
          <>
            {/* Recommended Safe Cleanup */}
            {safeItems.length > 0 && (
              <section className="space-y-2.5">
                <div className="flex items-center justify-between px-1">
                  <h3
                    className="inline-flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    <ShieldCheck size={14} style={{ color: "var(--md-sys-color-success)" }} />
                    Recommended Safe Cleanup ({safeItems.length})
                  </h3>
                  <span
                    className="text-xs font-medium tabular-nums"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {formatBytesIec(safeItems.reduce((s, i) => s + i.reclaimable_bytes, 0))}
                  </span>
                </div>
                {safeItems.map(renderCleanupRow)}
              </section>
            )}

            {/* Let You Decide Section */}
            {reviewItems.length > 0 && (
              <section className="space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2 px-1 pt-1">
                  <div className="space-y-0.5">
                    <h3
                      className="inline-flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider"
                      style={{ color: "var(--md-sys-color-warning)" }}
                    >
                      <HelpCircle size={14} />
                      Let You Decide ({reviewItems.length})
                    </h3>
                    <p
                      className="text-xs"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      Unchecked by default. These may be active apps, slow-to-rebuild caches,
                      Recycle Bin items, or auto-detected folders — inspect before cleaning.
                    </p>
                  </div>
                  <span
                    className="text-xs font-semibold tabular-nums"
                    style={{ color: "var(--md-sys-color-warning)" }}
                  >
                    {formatBytesIec(reviewItems.reduce((s, i) => s + i.reclaimable_bytes, 0))}
                  </span>
                </div>
                {reviewItems.map(renderCleanupRow)}
              </section>
            )}
          </>
        )}
      </div>

      {/* Right Queue Drawer */}
      <RightDrawer
        open={drawerOpen}
        title="Cleanup Queue"
        subtitle={`${selectedPlanItems.length + selectedArtifacts.length} item(s) · ${formatBytesIec(selectedBytes)}`}
        onClose={onCloseDrawer}
      >
        {executing && progress && (
          <div
            className="rounded-[20px] p-4 space-y-2.5"
            style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
          >
            <div className="flex items-center gap-2.5">
              <MorphingLoader size={26} label="Executing cleanup" />
              <div className="min-w-0">
                <div className="text-xs font-semibold truncate">{progress.message}</div>
                {progress.current_item && (
                  <div
                    className="text-[11px] font-mono truncate"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {progress.current_item}
                  </div>
                )}
              </div>
            </div>
            <WavyProgressLinear value={progress.percent} height={14} />
          </div>
        )}

        <div
          className="rounded-[20px] p-4 space-y-3"
          style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
        >
          <div className="flex justify-between text-xs">
            <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>Selected</span>
            <span className="font-semibold tabular-nums">
              {selectedPlanItems.length + selectedArtifacts.length} targets
            </span>
          </div>
          {selectedReviewCount > 0 && (
            <div
              className="rounded-[12px] px-2.5 py-1.5 text-[11px] font-medium flex items-center gap-1.5"
              style={{
                backgroundColor: "var(--md-sys-color-warning-container)",
                color: "var(--md-sys-color-warning)",
              }}
            >
              <HelpCircle size={12} className="shrink-0" />
              Includes {selectedReviewCount} review item(s)
            </div>
          )}
          <div className="flex justify-between text-sm">
            <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>Est. Freed</span>
            <span className="font-semibold tabular-nums">
              {formatBytesIec(selectedBytes)}
            </span>
          </div>

          <SquircleButton
            variant="filled"
            size="md"
            className="w-full"
            icon={<Play size={15} />}
            disabled={executing || (selectedPlanItems.length === 0 && selectedArtifacts.length === 0)}
            onClick={() => setConfirmOpen(true)}
          >
            {executing ? "Cleaning..." : "Run Selected Cleanup"}
          </SquircleButton>
        </div>

        <div className="space-y-1.5">
          {selectedArtifacts.map((art) => (
            <div
              key={artifactKey(art)}
              className="rounded-[16px] px-3 py-2 flex items-center justify-between gap-2 text-xs"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <span className="truncate font-mono">{art.path}</span>
              <span className="font-semibold tabular-nums shrink-0">
                {formatBytesIec(art.bytes)}
              </span>
            </div>
          ))}
          {selectedPlanItems
            .slice()
            .sort((a, b) => b.reclaimable_bytes - a.reclaimable_bytes)
            .map((item) => (
              <div
                key={itemKey(item)}
                className="rounded-[16px] px-3 py-2 flex items-center justify-between gap-2 text-xs"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <span className="truncate font-mono" title={item.path}>
                  {item.description}
                </span>
                <span className="font-semibold tabular-nums shrink-0">
                  {formatBytesIec(item.reclaimable_bytes)}
                </span>
              </div>
            ))}
        </div>
      </RightDrawer>

      <ConfirmModal
        open={confirmOpen}
        title="Execute Cleanup Plan?"
        description={
          platform === "windows"
            ? `This will reclaim approximately ${formatBytesIec(selectedBytes)} from the selected cache, temp, log, updater, and artifact targets.${selectedReviewCount > 0 ? ` Includes ${selectedReviewCount} "Let you decide" item(s).` : ""} In-use or admin-protected files will be skipped safely. Browser logins, cookies, history, and personal files are untouched.`
            : `This will reclaim approximately ${formatBytesIec(selectedBytes)} from the selected cache, log, and build artifact targets. Targets marked Polkit root will prompt for administrator authorization.`
        }
        paths={[
          ...selectedPlanItems.map((i) => i.path),
          ...selectedArtifacts.map((a) => a.path),
        ]}
        confirmLabel="Clean Selected"
        danger={
          selectedPlanItems.some((i) => i.risk_tier === "high") ||
          selectedArtifacts.length > 0
        }
        busy={executing}
        onCancel={() => setConfirmOpen(false)}
        onConfirm={() => void executeSelected()}
      />
    </div>
  );
}
