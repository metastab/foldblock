import {
  Eraser,
  FolderX,
  Package,
  Shield,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, formatBytesIec } from "../api/tauri";
import type { InstalledApp } from "../api/types";
import { ConfirmModal, EmptyStateCard } from "../components/common/UiPrimitives";
import { DesktopAppIcon } from "../components/common/DesktopMediaIcon";
import { RightDrawer } from "../components/layout/RightDrawer";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { PillSegmentedControl } from "../components/m3/PillSegmentedControl";
import { SquircleButton } from "../components/m3/SquircleButton";

type AppScope = "gui" | "explicit" | "all" | "aur" | "local" | "system";

function sourceBadgeLabel(
  source: InstalledApp["source"],
  platform: "linux" | "windows",
): string {
  if (platform === "windows") {
    return source === "local_desktop" ? "User" : "System";
  }
  switch (source) {
    case "pacman_repo":
      return "Pacman";
    case "aur_foreign":
      return "AUR";
    case "flatpak":
      return "Flatpak";
    case "local_desktop":
      return "Local";
  }
}

interface PendingAppAction {
  action: "clean_cache" | "clean_storage" | "uninstall";
  app: InstalledApp;
  title: string;
  description: string;
  paths: string[];
  danger: boolean;
}

interface AppsViewProps {
  platform?: "linux" | "windows";
  refreshTick: number;
  searchQuery: string;
  drawerOpen: boolean;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  onNotify: (kind: "success" | "error", message: string) => void;
}

export function AppsView({
  platform = "linux",
  refreshTick,
  searchQuery,
  drawerOpen,
  onOpenDrawer,
  onCloseDrawer,
  onNotify,
}: AppsViewProps) {
  const [scope, setScope] = useState<AppScope>("gui");
  const [apps, setApps] = useState<InstalledApp[]>([]);
  const [loading, setLoading] = useState(true);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [pendingAction, setPendingAction] = useState<PendingAppAction | null>(null);
  const [actionBusy, setActionBusy] = useState(false);

  const loadApps = useCallback(async () => {
    setLoading(true);
    try {
      const list = await api.listApps(scope);
      setApps(list);
      setSelectedId((prev) =>
        prev && list.some((a) => a.id === prev) ? prev : (list[0]?.id ?? null),
      );
    } catch (err) {
      onNotify("error", `Failed to list installed apps: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onNotify, scope]);

  useEffect(() => {
    void loadApps();
  }, [loadApps, refreshTick]);

  const filteredApps = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const matched = !q
      ? apps
      : apps.filter(
          (a) =>
            a.name.toLowerCase().includes(q) ||
            (a.package_name ?? "").toLowerCase().includes(q) ||
            a.description.toLowerCase().includes(q),
        );
    return [...matched].sort((a, b) => b.total_bytes - a.total_bytes);
  }, [apps, searchQuery]);

  const selectedApp = useMemo(
    () =>
      filteredApps.find((a) => a.id === selectedId) ?? filteredApps[0] ?? null,
    [filteredApps, selectedId],
  );

  const summary = useMemo(() => {
    let total = 0;
    let cleanable = 0;
    for (const a of filteredApps) {
      total += a.total_bytes;
      cleanable += a.cache_bytes + a.storage_bytes;
    }
    return { count: filteredApps.length, total, cleanable };
  }, [filteredApps]);

  const maxTotal = useMemo(
    () => Math.max(1, filteredApps[0]?.total_bytes ?? 1),
    [filteredApps],
  );

  const confirmAndRun = async () => {
    if (!pendingAction) return;
    setActionBusy(true);
    try {
      const targetPkg = pendingAction.app.id;
      const msg = await api.appAction(pendingAction.action, targetPkg);
      onNotify("success", msg);
      setPendingAction(null);
      await loadApps();
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setActionBusy(false);
    }
  };

  return (
    <div className="flex-1 min-h-0 flex gap-3">
      <div className="flex-1 min-w-0 flex flex-col gap-4 min-h-0">
        {/* Header & Scope Filter Pills */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-1 shrink-0">
          <PillSegmentedControl<AppScope>
            layoutId="apps-scope-pill"
            size="sm"
            value={scope}
            onChange={(next) => setScope(next)}
            options={
              platform === "windows"
                ? [
                    { value: "gui", label: "All Apps" },
                    { value: "system", label: "System" },
                    { value: "local", label: "User" },
                  ]
                : [
                    { value: "gui", label: "GUI Apps" },
                    { value: "explicit", label: "Explicit" },
                    { value: "all", label: "All" },
                    { value: "aur", label: "AUR" },
                    { value: "local", label: "Local" },
                  ]
            }
          />

          <div className="flex items-center gap-2 text-xs tabular-nums">
            <span
              className="px-3 py-1.5 rounded-full"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container)",
                color: "var(--md-sys-color-on-surface-variant)",
              }}
            >
              {summary.count} apps · {formatBytesIec(summary.total)} total
            </span>
            <span
              className="px-3 py-1.5 rounded-full font-medium"
              style={{
                backgroundColor: "var(--md-sys-color-secondary-container)",
                color: "var(--md-sys-color-on-secondary-container)",
              }}
            >
              {formatBytesIec(summary.cleanable)} cache + storage
            </span>
          </div>
        </div>

        {/* App Cards List */}
        {loading && apps.length === 0 ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-3">
            <MorphingLoader size={56} label="Scanning installed applications" />
            <p className="text-sm" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              {platform === "windows"
                ? "Reading Windows Uninstall registry keys and AppData storage..."
                : "Mapping packages, XDG storage, Flatpak data, and local entries..."}
            </p>
          </div>
        ) : filteredApps.length === 0 ? (
          <EmptyStateCard
            icon={<Package size={26} />}
            title="No Applications Found"
            message={
              searchQuery
                ? `No installed applications matched "${searchQuery}" in ${scope} scope.`
                : `No applications found in "${scope}" scope.`
            }
          />
        ) : (
          <div className="flex-1 min-h-0 overflow-y-auto pr-1 space-y-2 pb-4">
            {filteredApps.map((app) => {
              const selected = selectedApp?.id === app.id;
              const barPct = Math.max(2, (app.total_bytes / maxTotal) * 100);
              const sysPct =
                app.total_bytes > 0 ? (app.system_bytes / app.total_bytes) * 100 : 0;
              const stoPct =
                app.total_bytes > 0 ? (app.storage_bytes / app.total_bytes) * 100 : 0;
              const cacPct =
                app.total_bytes > 0 ? (app.cache_bytes / app.total_bytes) * 100 : 0;

              return (
                <div
                  key={app.id}
                  onClick={() => {
                    setSelectedId(app.id);
                    onOpenDrawer();
                  }}
                  className="rounded-[22px] px-4 py-3.5 cursor-pointer transition-colors space-y-2.5"
                  style={{
                    backgroundColor: selected
                      ? "var(--md-sys-color-surface-container-high)"
                      : "var(--md-sys-color-surface-container-low)",
                    boxShadow: selected
                      ? "inset 0 0 0 2px var(--md-sys-color-primary)"
                      : "none",
                  }}
                >
                  <div className="flex items-start justify-between gap-4">
                    <div className="flex items-start gap-3 min-w-0 flex-1">
                      <DesktopAppIcon
                        appId={app.id}
                        desktopFiles={app.desktop_files}
                        size={38}
                      />
                      <div className="min-w-0 space-y-0.5 flex-1">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-sm font-semibold truncate">{app.name}</span>
                        <span
                          className="px-2 py-0.5 rounded-full text-[11px] font-medium"
                          style={{
                            backgroundColor: "var(--md-sys-color-surface-container-highest)",
                            color: "var(--md-sys-color-on-surface-variant)",
                          }}
                        >
                          {sourceBadgeLabel(app.source, platform)}
                        </span>
                        {app.is_protected && (
                          <span
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px]"
                            style={{
                              backgroundColor: "var(--md-sys-color-tertiary-container)",
                              color: "var(--md-sys-color-on-tertiary-container)",
                            }}
                          >
                            <Shield size={10} /> Core
                          </span>
                        )}
                      </div>
                      <p
                        className="text-xs truncate"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        {app.package_name ?? app.id}
                        {app.description ? ` — ${app.description}` : ""}
                      </p>
                      </div>
                    </div>

                    <div className="text-right shrink-0 tabular-nums">
                      <div className="text-base font-semibold">
                        {formatBytesIec(app.total_bytes)}
                      </div>
                      <div
                        className="text-[11px]"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        sys {formatBytesIec(app.system_bytes)} · cache{" "}
                        {formatBytesIec(app.cache_bytes)} · data{" "}
                        {formatBytesIec(app.storage_bytes)}
                      </div>
                    </div>
                  </div>

                  {/* Proportional Stacked Storage Bar (System + Storage + Cache) */}
                  <div
                    className="h-2.5 rounded-full overflow-hidden flex"
                    style={{
                      width: `${barPct}%`,
                      minWidth: "24px",
                      backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    }}
                  >
                    {sysPct > 0 && (
                      <div
                        style={{
                          width: `${sysPct}%`,
                          backgroundColor: "var(--md-sys-color-primary)",
                        }}
                      />
                    )}
                    {stoPct > 0 && (
                      <div
                        style={{
                          width: `${stoPct}%`,
                          backgroundColor: "var(--md-sys-color-tertiary)",
                        }}
                      />
                    )}
                    {cacPct > 0 && (
                      <div
                        style={{
                          width: `${cacPct}%`,
                          backgroundColor: "var(--md-sys-color-warning)",
                        }}
                      />
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Right App Details & Reclaim Drawer */}
      <RightDrawer
        open={drawerOpen && selectedApp !== null}
        title={selectedApp?.name ?? "Application"}
        subtitle={
          selectedApp
            ? `${selectedApp.package_name ?? selectedApp.id} · v${selectedApp.version}`
            : undefined
        }
        onClose={onCloseDrawer}
      >
        {selectedApp && (
          <>
            {/* Legend & Breakdown */}
            <div
              className="rounded-[20px] p-4 space-y-2 text-xs tabular-nums"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <div className="flex justify-between">
                <span className="inline-flex items-center gap-2">
                  <span
                    className="w-2.5 h-2.5 rounded-full"
                    style={{ backgroundColor: "var(--md-sys-color-primary)" }}
                  />
                  System Package
                </span>
                <span className="font-semibold">
                  {formatBytesIec(selectedApp.system_bytes)}
                </span>
              </div>
              <div className="flex justify-between">
                <span className="inline-flex items-center gap-2">
                  <span
                    className="w-2.5 h-2.5 rounded-full"
                    style={{ backgroundColor: "var(--md-sys-color-tertiary)" }}
                  />
                  User Storage & Config
                </span>
                <span className="font-semibold">
                  {formatBytesIec(selectedApp.storage_bytes)}
                </span>
              </div>
              <div className="flex justify-between">
                <span className="inline-flex items-center gap-2">
                  <span
                    className="w-2.5 h-2.5 rounded-full"
                    style={{ backgroundColor: "var(--md-sys-color-warning)" }}
                  />
                  Cache
                </span>
                <span className="font-semibold">
                  {formatBytesIec(selectedApp.cache_bytes)}
                </span>
              </div>
            </div>

            {/* Action Buttons */}
            <div className="space-y-2">
              <SquircleButton
                variant="tonal"
                size="md"
                className="w-full"
                icon={<Eraser size={15} />}
                disabled={actionBusy || selectedApp.cache_paths.length === 0}
                onClick={() =>
                  setPendingAction({
                    action: "clean_cache",
                    app: selectedApp,
                    title: `Clear ${selectedApp.name} Cache?`,
                    description: `Reclaims ${formatBytesIec(selectedApp.cache_bytes)} from user cache paths. User settings and saves stay intact.`,
                    paths: selectedApp.cache_paths.map((p) => p.path),
                    danger: false,
                  })
                }
              >
                Clear Cache ({formatBytesIec(selectedApp.cache_bytes)})
              </SquircleButton>

              <SquircleButton
                variant="outlined"
                size="md"
                className="w-full"
                icon={<FolderX size={15} />}
                disabled={
                  actionBusy ||
                  (selectedApp.cache_paths.length === 0 &&
                    selectedApp.storage_paths.length === 0)
                }
                onClick={() =>
                  setPendingAction({
                    action: "clean_storage",
                    app: selectedApp,
                    title: `Clear Cache + App Storage for ${selectedApp.name}?`,
                    description: `Deletes ${formatBytesIec(selectedApp.cache_bytes + selectedApp.storage_bytes)} of user config, data, and cache directories.`,
                    paths: [
                      ...selectedApp.cache_paths.map((p) => p.path),
                      ...selectedApp.storage_paths.map((p) => p.path),
                    ],
                    danger: true,
                  })
                }
              >
                Clear Cache + Storage
              </SquircleButton>

              <SquircleButton
                variant="danger"
                size="md"
                className="w-full"
                icon={<Trash2 size={15} />}
                disabled={actionBusy || selectedApp.is_protected}
                onClick={() =>
                  setPendingAction({
                    action: "uninstall",
                    app: selectedApp,
                    title: `Uninstall ${selectedApp.name} Completely?`,
                    description:
                      platform === "windows"
                        ? "Runs the application's Windows uninstaller and cleans leftover AppData cache and user storage."
                        : selectedApp.source === "pacman_repo" ||
                            selectedApp.source === "aur_foreign"
                          ? "Removes the system package via Polkit (pacman -Rns) and cleans all user cache, config, data, and desktop files."
                          : "Removes the application and cleans associated user cache and data paths.",
                    paths: [
                      ...(selectedApp.package_name
                        ? [`Package: ${selectedApp.package_name}`]
                        : []),
                      ...selectedApp.cache_paths.map((p) => p.path),
                      ...selectedApp.storage_paths.map((p) => p.path),
                      ...selectedApp.local_artifact_paths.map((p) => p.path),
                      ...selectedApp.desktop_files,
                    ],
                    danger: true,
                  })
                }
              >
                {selectedApp.is_protected
                  ? "Core System App Protected"
                  : "Uninstall Completely"}
              </SquircleButton>
            </div>

            {/* Paths List */}
            {[
              { label: "Cache Paths", items: selectedApp.cache_paths },
              { label: "User Storage & Config", items: selectedApp.storage_paths },
              { label: "Local Artifacts", items: selectedApp.local_artifact_paths },
            ].map(
              (group) =>
                group.items.length > 0 && (
                  <div key={group.label} className="space-y-1.5">
                    <div
                      className="text-xs font-medium uppercase tracking-wider"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {group.label}
                    </div>
                    {group.items.map((item) => (
                      <div
                        key={item.path}
                        className="rounded-[14px] px-3 py-2 flex items-center justify-between gap-2 text-xs"
                        style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                      >
                        <span className="font-mono truncate selectable-text" title={item.path}>
                          {item.path}
                        </span>
                        <span className="font-semibold tabular-nums shrink-0">
                          {formatBytesIec(item.size_bytes)}
                        </span>
                      </div>
                    ))}
                  </div>
                ),
            )}
          </>
        )}
      </RightDrawer>

      <ConfirmModal
        open={pendingAction !== null}
        title={pendingAction?.title ?? ""}
        description={pendingAction?.description ?? ""}
        paths={pendingAction?.paths ?? []}
        confirmLabel={
          pendingAction?.action === "uninstall" ? "Uninstall" : "Confirm Delete"
        }
        danger={pendingAction?.danger ?? false}
        busy={actionBusy}
        onCancel={() => setPendingAction(null)}
        onConfirm={() => void confirmAndRun()}
      />
    </div>
  );
}
