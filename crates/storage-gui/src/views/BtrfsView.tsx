import {
  Camera,
  FolderGit2,
  Layers,
  Play,
  Plus,
  Square,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api, formatBytesIec } from "../api/tauri";
import type { BtrfsStatus, SnapperSnapshot } from "../api/types";
import { ConfirmModal, EmptyStateCard } from "../components/common/UiPrimitives";
import { RightDrawer } from "../components/layout/RightDrawer";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { PillSegmentedControl } from "../components/m3/PillSegmentedControl";
import { SquircleButton } from "../components/m3/SquircleButton";
import { WavyProgressLinear } from "../components/m3/WavyProgressLinear";

interface BtrfsViewProps {
  refreshTick: number;
  searchQuery: string;
  drawerOpen: boolean;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  onNotify: (kind: "success" | "error", message: string) => void;
}

export function BtrfsView({
  refreshTick,
  searchQuery,
  drawerOpen,
  onOpenDrawer,
  onCloseDrawer,
  onNotify,
}: BtrfsViewProps) {
  const [status, setStatus] = useState<BtrfsStatus | null>(null);
  const [selectedMount, setSelectedMount] = useState<string | undefined>(undefined);
  const [loading, setLoading] = useState(true);
  const [actionBusy, setActionBusy] = useState(false);
  const [snapDescription, setSnapDescription] = useState("");
  const [showCreateSnap, setShowCreateSnap] = useState(false);
  const [deleteSnapTarget, setDeleteSnapTarget] = useState<SnapperSnapshot | null>(null);

  const loadBtrfs = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.getBtrfsStatus(selectedMount);
      setStatus(res);
    } catch (err) {
      onNotify("error", `Failed to query Btrfs status: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onNotify, selectedMount]);

  useEffect(() => {
    void loadBtrfs();
  }, [loadBtrfs, refreshTick]);

  const runBtrfsAction = async (
    action: string,
    opts?: { dusage?: number; description?: string; snapId?: number },
  ) => {
    const mount = status?.selected_mount ?? "/";
    setActionBusy(true);
    try {
      const msg = await api.btrfsAction(action, mount, opts);
      onNotify("success", msg || `Completed ${action}`);
      await loadBtrfs();
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setActionBusy(false);
    }
  };

  if (loading && !status) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center gap-3">
        <MorphingLoader size={56} label="Inspecting Btrfs subvolumes" />
        <p className="text-sm" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
          Checking Btrfs mounts, subvolumes, and Snapper snapshots...
        </p>
      </div>
    );
  }

  if (!status || !status.supported || status.btrfs_mounts.length === 0) {
    return (
      <EmptyStateCard
        icon={<Layers size={28} />}
        title="No Btrfs Filesystems Mounted"
        message={
          status?.note ??
          "Your mounted filesystems do not use Btrfs (for example ext4 or xfs). Subvolume layout, zstd compression ratios, scrub, balance, and Snapper controls activate automatically whenever a Btrfs volume is mounted."
        }
        action={
          <SquircleButton variant="tonal" size="sm" onClick={() => void loadBtrfs()}>
            Recheck Mounts
          </SquircleButton>
        }
      />
    );
  }

  const mountOptions = status.btrfs_mounts.map((m) => ({
    value: m.mount_point,
    label: m.mount_point,
  }));

  const usage = status.summary?.usage;
  const compsize = status.summary?.compsize;
  const subvolumes = (status.summary?.subvolumes ?? []).filter((s) => {
    const q = searchQuery.trim().toLowerCase();
    return (
      !q ||
      s.path.toLowerCase().includes(q) ||
      (s.cachyos_role ?? "").toLowerCase().includes(q)
    );
  });
  const snapshots = status.snapshots.filter((sn) => {
    const q = searchQuery.trim().toLowerCase();
    return (
      !q ||
      sn.description.toLowerCase().includes(q) ||
      String(sn.number).includes(q) ||
      sn.user.toLowerCase().includes(q)
    );
  });

  const allocPct =
    usage && usage.device_size_bytes > 0
      ? (usage.device_allocated_bytes / usage.device_size_bytes) * 100
      : 0;

  return (
    <div className="flex-1 min-h-0 flex gap-3">
      <div className="flex-1 min-w-0 overflow-y-auto pr-1 space-y-5 pb-4">
        {/* Header + Mount selector */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-1">
          <div>
            <h2 className="text-base font-semibold tracking-tight">
              Btrfs Layout, Compression & Snapshots
            </h2>
            <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              Subvolumes, zstd compression telemetry, scrub/balance jobs, and Snapper timeline
            </p>
          </div>
          {mountOptions.length > 0 && status.selected_mount && (
            <PillSegmentedControl
              layoutId="btrfs-mount-pill"
              size="sm"
              value={status.selected_mount}
              onChange={(m) => setSelectedMount(m)}
              options={mountOptions}
            />
          )}
        </div>

        {status.note && (
          <div
            className="rounded-[20px] px-4 py-3 text-xs leading-relaxed"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container)",
              color: "var(--md-sys-color-on-surface-variant)",
            }}
          >
            {status.note}
          </div>
        )}

        {/* Allocation + Compsize */}
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
          {usage && (
            <div
              className="rounded-[28px] p-5 space-y-3"
              style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
            >
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold">Chunk Allocation</h3>
                <span className="text-sm font-semibold tabular-nums">
                  {allocPct.toFixed(1)}% allocated
                </span>
              </div>
              <WavyProgressLinear value={allocPct} animated={false} height={14} />
              <div className="grid grid-cols-3 gap-2 pt-1 text-xs tabular-nums">
                <div>
                  <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                    Allocated
                  </div>
                  <div className="font-semibold">
                    {formatBytesIec(usage.device_allocated_bytes)}
                  </div>
                </div>
                <div>
                  <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                    Unallocated
                  </div>
                  <div className="font-semibold">
                    {formatBytesIec(usage.device_unallocated_bytes)}
                  </div>
                </div>
                <div>
                  <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                    Est. Free
                  </div>
                  <div className="font-semibold">
                    {formatBytesIec(usage.free_estimated_bytes)}
                  </div>
                </div>
              </div>
            </div>
          )}

          {compsize && (
            <div
              className="rounded-[28px] p-5 space-y-3"
              style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
            >
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold">Compression Efficiency</h3>
                <span
                  className="px-2.5 py-0.5 rounded-full text-xs font-semibold tabular-nums"
                  style={{
                    backgroundColor: "var(--md-sys-color-primary-container)",
                    color: "var(--md-sys-color-on-primary-container)",
                  }}
                >
                  {compsize.total_ratio_pct.toFixed(0)}% ratio
                </span>
              </div>
              <div className="space-y-2">
                {compsize.algorithms.slice(0, 4).map((algo) => (
                  <div key={algo.algorithm} className="space-y-1 text-xs">
                    <div className="flex justify-between tabular-nums">
                      <span className="font-mono font-medium">{algo.algorithm}</span>
                      <span>
                        {formatBytesIec(algo.disk_usage_bytes)} /{" "}
                        {formatBytesIec(algo.uncompressed_bytes)} ({algo.ratio_pct.toFixed(0)}%)
                      </span>
                    </div>
                    <WavyProgressLinear
                      value={Math.min(100, algo.ratio_pct)}
                      animated={false}
                      height={10}
                    />
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>

        {/* Subvolumes */}
        <section
          className="rounded-[28px] p-5 space-y-3"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
        >
          <div className="flex items-center justify-between">
            <h3 className="text-sm font-semibold flex items-center gap-2">
              <FolderGit2 size={16} /> Subvolumes ({subvolumes.length})
            </h3>
            <SquircleButton variant="tonal" size="sm" onClick={onOpenDrawer}>
              Maintenance Drawer
            </SquircleButton>
          </div>
          {subvolumes.length === 0 ? (
            <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              No subvolumes found or root privilege required for subvolume listing.
            </p>
          ) : (
            <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-2.5">
              {subvolumes.map((sv) => (
                <div
                  key={`${sv.id}-${sv.path}`}
                  className="rounded-[18px] px-3.5 py-2.5 flex items-center justify-between gap-2"
                  style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                >
                  <div className="min-w-0">
                    <div className="text-xs font-mono font-semibold truncate">
                      {sv.path}
                    </div>
                    <div
                      className="text-[11px] tabular-nums"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      id {sv.id} · gen {sv.gen}
                    </div>
                  </div>
                  {sv.cachyos_role && (
                    <span
                      className="px-2 py-0.5 rounded-full text-[10px] font-medium shrink-0"
                      style={{
                        backgroundColor: "var(--md-sys-color-tertiary-container)",
                        color: "var(--md-sys-color-on-tertiary-container)",
                      }}
                    >
                      {sv.cachyos_role}
                    </span>
                  )}
                </div>
              ))}
            </div>
          )}
        </section>

        {/* Snapper Snapshots */}
        <section
          className="rounded-[28px] p-5 space-y-3"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
        >
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-sm font-semibold flex items-center gap-2">
              <Camera size={16} /> Snapper Snapshots ({snapshots.length})
            </h3>
            <SquircleButton
              variant="filled"
              size="sm"
              icon={<Plus size={14} />}
              onClick={() => {
                setSnapDescription("");
                setShowCreateSnap(true);
              }}
            >
              New Snapshot
            </SquircleButton>
          </div>
          {snapshots.length === 0 ? (
            <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              No Snapper snapshots returned for this configuration.
            </p>
          ) : (
            <div className="space-y-1.5">
              {snapshots.map((sn) => (
                <div
                  key={`${sn.config}-${sn.number}`}
                  className="rounded-[18px] px-4 py-2.5 flex items-center justify-between gap-3"
                  style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-mono font-semibold tabular-nums">
                        #{sn.number}
                      </span>
                      <span
                        className="px-2 py-0.5 rounded-full text-[10px] font-medium"
                        style={{
                          backgroundColor: sn.is_pacman_hook
                            ? "var(--md-sys-color-secondary-container)"
                            : "var(--md-sys-color-surface-container-highest)",
                          color: sn.is_pacman_hook
                            ? "var(--md-sys-color-on-secondary-container)"
                            : "var(--md-sys-color-on-surface-variant)",
                        }}
                      >
                        {sn.is_pacman_hook ? "pacman" : sn.snap_type}
                      </span>
                      <span className="text-xs font-medium truncate">
                        {sn.description || "(no description)"}
                      </span>
                    </div>
                    <div
                      className="text-[11px] mt-0.5"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {sn.date} · user: {sn.user} · cleanup: {sn.cleanup || "none"}
                    </div>
                  </div>
                  <SquircleButton
                    variant="danger"
                    size="sm"
                    icon={<Trash2 size={13} />}
                    disabled={actionBusy}
                    onClick={() => setDeleteSnapTarget(sn)}
                  >
                    Delete
                  </SquircleButton>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>

      {/* Right Maintenance Drawer */}
      <RightDrawer
        open={drawerOpen}
        title="Btrfs Maintenance"
        subtitle={status.selected_mount ?? "/"}
        onClose={onCloseDrawer}
      >
        <div
          className="rounded-[20px] p-4 space-y-3"
          style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
        >
          <div className="text-xs font-semibold">Scrub Verification</div>
          <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
            Verifies checksums across all data and metadata extents online via Polkit.
          </p>
          <div className="flex gap-2">
            <SquircleButton
              variant="filled"
              size="sm"
              icon={<Play size={13} />}
              disabled={actionBusy}
              onClick={() => void runBtrfsAction("scrub_start")}
            >
              Start Scrub
            </SquircleButton>
            <SquircleButton
              variant="outlined"
              size="sm"
              icon={<Square size={12} />}
              disabled={actionBusy}
              onClick={() => void runBtrfsAction("scrub_cancel")}
            >
              Cancel
            </SquircleButton>
          </div>
        </div>

        <div
          className="rounded-[20px] p-4 space-y-3"
          style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
        >
          <div className="text-xs font-semibold">Bounded Balance (-dusage=50)</div>
          <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
            Consolidates sparsely allocated chunks safely without full rewrite.
          </p>
          <div className="flex gap-2">
            <SquircleButton
              variant="tonal"
              size="sm"
              icon={<Play size={13} />}
              disabled={actionBusy}
              onClick={() => void runBtrfsAction("balance_start", { dusage: 50 })}
            >
              Balance 50%
            </SquircleButton>
            <SquircleButton
              variant="outlined"
              size="sm"
              icon={<Square size={12} />}
              disabled={actionBusy}
              onClick={() => void runBtrfsAction("balance_cancel")}
            >
              Cancel
            </SquircleButton>
          </div>
        </div>

        <div
          className="rounded-[20px] p-4 space-y-2"
          style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
        >
          <div className="text-xs font-semibold">Active Jobs</div>
          {status.active_jobs.length === 0 ? (
            <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              Idle — no active scrub or balance jobs.
            </p>
          ) : (
            <div className="space-y-2">
              <WavyProgressLinear value={50} indeterminate height={12} />
              {status.active_jobs.map((job) => (
                <div key={job} className="text-xs font-mono">
                  {job}
                </div>
              ))}
            </div>
          )}
        </div>
      </RightDrawer>

      {/* Create Snapshot Dialog */}
      {showCreateSnap && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
          onClick={() => !actionBusy && setShowCreateSnap(false)}
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-[28px] p-6 space-y-4 shadow-2xl"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <h3 className="text-lg font-semibold">Create Snapper Snapshot</h3>
            <input
              type="text"
              autoFocus
              value={snapDescription}
              onChange={(e) => setSnapDescription(e.target.value)}
              placeholder="Snapshot description (e.g. Before kernel tweak)"
              className="w-full h-10 px-4 rounded-full text-sm focus:outline-none"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                color: "var(--md-sys-color-on-surface)",
              }}
            />
            <div className="flex justify-end gap-2">
              <SquircleButton
                variant="text"
                size="sm"
                onClick={() => setShowCreateSnap(false)}
                disabled={actionBusy}
              >
                Cancel
              </SquircleButton>
              <SquircleButton
                variant="filled"
                size="sm"
                disabled={actionBusy}
                onClick={async () => {
                  setShowCreateSnap(false);
                  await runBtrfsAction("snap_create", {
                    description: snapDescription.trim() || "Manual GUI snapshot",
                  });
                }}
              >
                Create
              </SquircleButton>
            </div>
          </div>
        </div>
      )}

      <ConfirmModal
        open={deleteSnapTarget !== null}
        title={`Delete Snapshot #${deleteSnapTarget?.number ?? ""}?`}
        description="This permanently deletes the selected Snapper snapshot via Polkit authorization."
        confirmLabel="Delete Snapshot"
        danger
        busy={actionBusy}
        onCancel={() => setDeleteSnapTarget(null)}
        onConfirm={() => {
          if (deleteSnapTarget) {
            const id = deleteSnapTarget.number;
            setDeleteSnapTarget(null);
            void runBtrfsAction("snap_delete", { snapId: id });
          }
        }}
      />
    </div>
  );
}
