import { Check, Info, RefreshCw, Sparkles, Trash2 } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "../api/tauri";
import type { ActionPlan, CleanupItem } from "../api/types";
import { ConfirmModal } from "../components/common/UiPrimitives";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { formatBytesDecimalOrIec, formatCalmDeleteError } from "./androidHelpers";

interface AndroidCleanupViewProps {
  onCountChange: (count: number) => void;
  onNotify: (kind: "success" | "error", text: string) => void;
}

function itemKey(item: CleanupItem): string {
  return `${item.target}:${item.path}`;
}

export function AndroidCleanupView({ onCountChange, onNotify }: AndroidCleanupViewProps) {
  const [plan, setPlan] = useState<ActionPlan | null>(null);
  const [loading, setLoading] = useState(true);
  const [selectedKeys, setSelectedKeys] = useState<Set<string>>(new Set());
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [executing, setExecuting] = useState(false);

  const scan = useCallback(async () => {
    setLoading(true);
    try {
      const next = await api.scanCleanup();
      setPlan(next);
      onCountChange(next.items.length);
      // Only auto-select safe, low-risk items; never auto-select Downloads or Trash.
      setSelectedKeys(
        new Set(
          next.items
            .filter((i) => i.risk_tier === "low" && !i.user_decides)
            .map(itemKey),
        ),
      );
    } catch (err) {
      onNotify("error", `Cleanup scan failed: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onCountChange, onNotify]);

  useEffect(() => {
    void scan();
  }, [scan]);

  const items = useMemo(() => plan?.items ?? [], [plan]);
  const selectedItems = useMemo(
    () => items.filter((i) => selectedKeys.has(itemKey(i))),
    [items, selectedKeys],
  );
  const selectedBytes = useMemo(
    () => selectedItems.reduce((sum, i) => sum + i.reclaimable_bytes, 0),
    [selectedItems],
  );

  const toggleKey = (key: string) => {
    setSelectedKeys((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const handleExecute = async () => {
    if (!plan || selectedItems.length === 0) return;
    setExecuting(true);
    setConfirmOpen(false);
    try {
      const res = await api.executeCleanup(
        plan.plan_digest,
        selectedItems.map(itemKey),
      );
      onNotify(
        "success",
        `Cleaned ${res.executed_items} item(s), freed ${formatBytesDecimalOrIec(res.reclaimed_bytes_estimated)}`,
      );
      void scan();
    } catch (err) {
      onNotify("error", formatCalmDeleteError(err));
    } finally {
      setExecuting(false);
    }
  };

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
          <span className="truncate">Safe public caches, trash &amp; empty folders only</span>
        </div>
        <button
          type="button"
          onClick={() => void scan()}
          disabled={loading || executing}
          className="h-9 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer shrink-0 disabled:opacity-60"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
        >
          <RefreshCw size={13} className={loading ? "animate-spin" : ""} />
          <span>Scan</span>
        </button>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto px-4 pb-6 space-y-2.5">
        {loading ? (
          <div className="py-12 flex flex-col items-center gap-3">
            <MorphingLoader size={42} label="Scanning public caches" />
            <span className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              Checking thumbnails, empty folders &amp; public trash...
            </span>
          </div>
        ) : items.length === 0 ? (
          <div
            className="rounded-[26px] p-6 text-center space-y-2"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <Sparkles size={26} className="mx-auto" style={{ color: "var(--md-sys-color-success)" }} />
            <div className="text-sm font-semibold">Shared storage looks clean</div>
            <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              No public thumbnail caches, empty folders, or trash items found.
            </p>
          </div>
        ) : (
          items.map((item) => {
            const key = itemKey(item);
            const checked = selectedKeys.has(key);
            return (
              <button
                key={key}
                type="button"
                onClick={() => toggleKey(key)}
                className="w-full text-left rounded-[22px] p-3.5 flex items-start gap-3 cursor-pointer"
                style={{
                  backgroundColor: checked
                    ? "var(--md-sys-color-surface-container-high)"
                    : "var(--md-sys-color-surface-container-low)",
                  border: checked
                    ? "1px solid var(--md-sys-color-primary)"
                    : "1px solid transparent",
                }}
              >
                <span
                  className="mt-0.5 w-5 h-5 rounded-md shrink-0 flex items-center justify-center"
                  style={{
                    backgroundColor: checked
                      ? "var(--md-sys-color-primary)"
                      : "var(--md-sys-color-surface-container-highest)",
                    color: "var(--md-sys-color-on-primary)",
                  }}
                >
                  {checked && <Check size={13} strokeWidth={3} />}
                </span>
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-sm font-medium truncate">{item.description}</span>
                    <span className="text-xs font-semibold tabular-nums shrink-0">
                      {item.reclaimable_bytes > 0
                        ? formatBytesDecimalOrIec(item.reclaimable_bytes)
                        : "Empty"}
                    </span>
                  </div>
                  <div
                    className="text-[11px] font-mono truncate"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {item.path}
                  </div>
                  {item.note && (
                    <div
                      className="text-[11px] leading-snug"
                      style={{
                        color: item.user_decides
                          ? "var(--md-sys-color-warning)"
                          : "var(--md-sys-color-on-surface-variant)",
                      }}
                    >
                      {item.user_decides ? "Review first · " : ""}
                      {item.note}
                    </div>
                  )}
                </div>
              </button>
            );
          })
        )}
      </div>

      {selectedItems.length > 0 && (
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
              : `Clean ${selectedItems.length} item(s)${selectedBytes > 0 ? ` · ${formatBytesDecimalOrIec(selectedBytes)}` : ""}`}
          </SquircleButton>
        </div>
      )}

      <ConfirmModal
        open={confirmOpen}
        title="Run Public Cleanup?"
        description={`This will clean ${selectedItems.length} selected item(s) (${formatBytesDecimalOrIec(selectedBytes)}). Items under Android/data, Android/obb, and system partitions are never touched.`}
        paths={selectedItems.map((i) => i.path)}
        confirmLabel="Clean Selected"
        danger
        busy={executing}
        onCancel={() => setConfirmOpen(false)}
        onConfirm={() => void handleExecute()}
      />
    </div>
  );
}
