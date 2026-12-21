import {
  Check,
  CheckCircle2,
  Play,
  RefreshCw,
  ShieldAlert,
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
  QueuedCleanupArtifact,
} from "../api/types";
import {
  ConfirmModal,
  EmptyStateCard,
  RiskPill,
} from "../components/common/UiPrimitives";
import { RightDrawer } from "../components/layout/RightDrawer";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { WavyProgressLinear } from "../components/m3/WavyProgressLinear";

function itemKey(item: CleanupItem): string {
  return `${item.target}:${item.path}`;
}

function artifactKey(a: QueuedCleanupArtifact): string {
  return `artifact:${a.path}`;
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
        const defaults = new Set(
          next.items.filter((i) => i.risk_tier === "low").map(itemKey),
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

  const filteredItems = useMemo(() => {
    if (!plan) return [];
    const q = searchQuery.trim().toLowerCase();
    if (!q) return plan.items;
    return plan.items.filter(
      (i) =>
        i.description.toLowerCase().includes(q) ||
        i.path.toLowerCase().includes(q) ||
        i.target.toLowerCase().includes(q),
    );
  }, [plan, searchQuery]);

  const filteredArtifacts = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return queuedArtifacts;
    return queuedArtifacts.filter(
      (a) =>
        a.name.toLowerCase().includes(q) ||
        a.path.toLowerCase().includes(q) ||
        a.badge.toLowerCase().includes(q),
    );
  }, [queuedArtifacts, searchQuery]);

  const selectedPlanItems = useMemo(() => {
    if (!plan) return [];
    return plan.items.filter((i) => selectedKeys.has(itemKey(i)));
  }, [plan, selectedKeys]);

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

  const totalReclaimable =
    (plan?.total_reclaimable_bytes ?? 0) +
    queuedArtifacts.reduce((sum, a) => sum + a.bytes, 0);

  const toggleKey = (key: string) => {
    setSelectedKeys((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
    onOpenDrawer();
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

  if (loading && !plan && queuedArtifacts.length === 0) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center gap-3">
        <MorphingLoader size={56} label="Scanning reclaimable caches" />
        <p className="text-sm" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
          Scanning pacman cache, AUR build directories, journal, and shader caches...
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
              Safe Reclaimable Space
            </div>
            <div className="text-3xl font-semibold tabular-nums tracking-tight mt-1">
              {formatBytesIec(totalReclaimable)}
            </div>
            <div className="text-xs mt-1 opacity-85">
              Plan digest <span className="font-mono">{plan?.plan_digest.slice(0, 12) ?? "-"}</span> ·{" "}
              Keep last {plan?.keep_versions ?? 3} package versions
              {queuedArtifacts.length > 0 ? ` · ${queuedArtifacts.length} queued build dir(s)` : ""}
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <SquircleButton
              variant="tonal"
              size="sm"
              onClick={() => {
                const next = new Set<string>();
                plan?.items.forEach((i) => next.add(itemKey(i)));
                queuedArtifacts.forEach((a) => next.add(artifactKey(a)));
                setSelectedKeys(next);
              }}
            >
              Select All
            </SquircleButton>
            <SquircleButton
              variant="tonal"
              size="sm"
              onClick={() => {
                const next = new Set<string>();
                plan?.items
                  .filter((i) => i.risk_tier === "low")
                  .forEach((i) => next.add(itemKey(i)));
                setSelectedKeys(next);
              }}
            >
              Low Risk Only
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

        {lastResult && (
          <div
            className="rounded-[24px] p-4 flex items-start gap-3"
            style={{
              backgroundColor: "var(--md-sys-color-success-container)",
              color: "var(--md-sys-color-success)",
            }}
          >
            <CheckCircle2 size={20} className="shrink-0 mt-0.5" />
            <div className="space-y-1 text-xs">
              <div className="text-sm font-semibold">
                Cleanup Completed — {formatBytesIec(lastResult.reclaimed_bytes_estimated)}{" "}
                reclaimed
              </div>
              {lastResult.messages.map((m) => (
                <div key={m} className="font-mono opacity-90">
                  {m}
                </div>
              ))}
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

        {/* Standard System Cleanup Items */}
        {filteredItems.length === 0 && filteredArtifacts.length === 0 ? (
          <EmptyStateCard
            icon={<Sparkles size={26} />}
            title="System Already Tidy"
            message={
              platform === "windows"
                ? "No reclaimable Windows Temp, Recycle Bin, dev caches, or shader caches exceeded cleanup thresholds."
                : "No reclaimable pacman, AUR, journal, or GPU shader caches exceeded cleanup thresholds."
            }
          />
        ) : (
          filteredItems.length > 0 && (
            <section className="space-y-2.5">
              {filteredItems.map((item) => {
                const key = itemKey(item);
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
                            className="px-2 py-0.5 rounded-full text-[11px] font-semibold uppercase"
                            style={{
                              backgroundColor: "var(--md-sys-color-secondary-container)",
                              color: "var(--md-sys-color-on-secondary-container)",
                            }}
                          >
                            {item.target}
                          </span>
                          <span className="text-sm font-semibold">{item.description}</span>
                          <RiskPill risk={item.risk_tier} />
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
                        <div
                          className="text-xs font-mono truncate selectable-text"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          {item.path}
                        </div>
                      </div>
                    </div>

                    <div className="text-right shrink-0">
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
                );
              })}
            </section>
          )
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
          {selectedPlanItems.map((item) => (
            <div
              key={itemKey(item)}
              className="rounded-[16px] px-3 py-2 flex items-center justify-between gap-2 text-xs"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <span className="truncate font-mono">{item.path}</span>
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
        description={`This will reclaim approximately ${formatBytesIec(selectedBytes)} from the selected cache, log, and build artifact targets. Targets marked Polkit root will prompt for administrator authorization.`}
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
