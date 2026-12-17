import { AnimatePresence, motion } from "framer-motion";
import {
  AppWindow,
  Check,
  ExternalLink,
  FolderOpen,
  History,
  Search,
  Terminal,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { api } from "../../api/tauri";
import type { DesktopAppEntry, OpenWithResponse } from "../../api/types";
import {
  extensionKeyForPath,
  formatMiddleEllipsisPath,
  getLastOpenMethod,
  saveLastOpenMethod,
  type LastOpenMethod,
} from "../../utils/analyzerHelpers";
import { MorphingLoader } from "../m3/MorphingLoader";
import { SquircleButton } from "../m3/SquircleButton";

interface OpenWithModalProps {
  open: boolean;
  targetPath: string | null;
  targetName: string;
  isDir?: boolean;
  onLaunched?: () => void;
  onClose: () => void;
  onNotify: (kind: "success" | "error", message: string) => void;
}

export function OpenWithModal({
  open,
  targetPath,
  targetName,
  isDir,
  onLaunched,
  onClose,
  onNotify,
}: OpenWithModalProps) {
  const [data, setData] = useState<OpenWithResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [search, setSearch] = useState("");
  const [showAll, setShowAll] = useState(false);
  const [setDefault, setSetDefault] = useState(false);
  const [customCmd, setCustomCmd] = useState("");
  const [lastMethod, setLastMethod] = useState<LastOpenMethod | null>(null);

  useEffect(() => {
    if (!open || !targetPath) return;
    setLoading(true);
    setSearch("");
    setSetDefault(false);
    const cached = getLastOpenMethod(targetPath, isDir);
    setLastMethod(cached);
    setCustomCmd(
      cached?.kind === "command"
        ? [cached.program, ...cached.args].join(" ")
        : "",
    );
    let cancelled = false;
    api
      .listOpenWithApps(targetPath)
      .then((res) => {
        if (!cancelled) {
          setData(res);
          const resolved = getLastOpenMethod(targetPath, isDir, res.mime_type);
          setLastMethod(resolved);
          setShowAll(res.recommended.length === 0 && !resolved);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          onNotify("error", `Failed to query desktop apps: ${String(err)}`);
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [isDir, onNotify, open, targetPath]);

  const query = search.trim().toLowerCase();

  const filterApp = (app: DesktopAppEntry) =>
    !query ||
    app.name.toLowerCase().includes(query) ||
    app.desktop_id.toLowerCase().includes(query) ||
    app.categories.some((c) => c.toLowerCase().includes(query));

  const lastAppDesktopId =
    lastMethod?.kind === "app" ? lastMethod.desktopId : null;

  const recommended = useMemo(
    () =>
      (data?.recommended ?? [])
        .filter((a) => a.desktop_id !== lastAppDesktopId)
        .filter(filterApp),
    [data, lastAppDesktopId, query],
  );

  const recommendedIds = useMemo(
    () => new Set((data?.recommended ?? []).map((a) => a.desktop_id)),
    [data],
  );

  const otherApps = useMemo(() => {
    if (!data) return [];
    const others = data.all_apps.filter(
      (a) => !recommendedIds.has(a.desktop_id) && a.desktop_id !== lastAppDesktopId,
    );
    if (!showAll && !query) return [];
    return others.filter(filterApp);
  }, [data, lastAppDesktopId, query, recommendedIds, showAll]);

  const rememberAndNotify = (method: LastOpenMethod, message: string) => {
    if (targetPath) {
      saveLastOpenMethod(targetPath, method, isDir, data?.mime_type);
    }
    onLaunched?.();
    onNotify("success", message);
    onClose();
  };

  const handleLaunchApp = async (app: Pick<DesktopAppEntry, "desktop_id" | "name">) => {
    if (!targetPath) return;
    setLaunching(true);
    try {
      await api.openPathWithApp(targetPath, app.desktop_id, setDefault);
      rememberAndNotify(
        {
          kind: "app",
          desktopId: app.desktop_id,
          name: app.name,
          usedAt: Date.now(),
        },
        `Opened "${targetName}" with ${app.name}${
          setDefault ? ` (default for ${data?.mime_type})` : ""
        }`,
      );
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setLaunching(false);
    }
  };

  const handleRunCustom = async () => {
    if (!targetPath || !customCmd.trim()) return;
    const parts = customCmd.trim().split(/\s+/);
    const program = parts[0];
    const args = parts.slice(1);
    setLaunching(true);
    try {
      await api.openPathWithCommand(targetPath, program, args);
      const label = [program, ...args].join(" ");
      rememberAndNotify(
        {
          kind: "command",
          program,
          args,
          label,
          usedAt: Date.now(),
        },
        `Launched ${program} on "${targetName}"`,
      );
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setLaunching(false);
    }
  };

  const handleReveal = async () => {
    if (!targetPath) return;
    setLaunching(true);
    try {
      await api.revealInFileManager(targetPath);
      rememberAndNotify(
        { kind: "reveal", label: "Reveal in File Manager", usedAt: Date.now() },
        `Revealed "${targetName}" in File Manager`,
      );
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setLaunching(false);
    }
  };

  const handleTerminal = async () => {
    if (!targetPath) return;
    setLaunching(true);
    try {
      await api.openTerminalHere(targetPath);
      rememberAndNotify(
        { kind: "terminal", label: "Open Terminal Here", usedAt: Date.now() },
        `Opened terminal at "${targetName}"`,
      );
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setLaunching(false);
    }
  };

  const handleRunLastMethod = async () => {
    if (!lastMethod || !targetPath) return;
    if (lastMethod.kind === "app") {
      await handleLaunchApp({
        desktop_id: lastMethod.desktopId,
        name: lastMethod.name,
      });
    } else if (lastMethod.kind === "command") {
      setLaunching(true);
      try {
        await api.openPathWithCommand(targetPath, lastMethod.program, lastMethod.args);
        rememberAndNotify(
          { ...lastMethod, usedAt: Date.now() },
          `Launched ${lastMethod.label} on "${targetName}"`,
        );
      } catch (err) {
        onNotify("error", String(err));
      } finally {
        setLaunching(false);
      }
    } else if (lastMethod.kind === "reveal") {
      await handleReveal();
    } else {
      await handleTerminal();
    }
  };

  const extLabel = targetPath
    ? extensionKeyForPath(targetPath, isDir, data?.mime_type)
        .replace(/^ext:/, "")
        .replace(/^mime:/, "")
        .replace("__dir__", "folders")
        .replace("__none__", "this type")
    : "this type";

  return (
    <AnimatePresence>
      {open && targetPath && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
          onClick={launching ? undefined : onClose}
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96, y: 8 }}
            transition={{ duration: 0.18 }}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-xl max-h-[84vh] flex flex-col rounded-[28px] p-6 gap-4 shadow-2xl overflow-hidden"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            {/* Header */}
            <div className="flex items-start justify-between gap-3 shrink-0">
              <div className="min-w-0">
                <div className="flex items-center gap-2 flex-wrap">
                  <h2 className="text-lg font-semibold tracking-tight truncate">
                    Open “{targetName}” with…
                  </h2>
                  {data && (
                    <span
                      className="px-2.5 py-0.5 rounded-full text-[11px] font-mono"
                      style={{
                        backgroundColor: "var(--md-sys-color-secondary-container)",
                        color: "var(--md-sys-color-on-secondary-container)",
                      }}
                    >
                      {data.mime_type}
                    </span>
                  )}
                </div>
                <p
                  className="text-xs font-mono truncate mt-0.5"
                  title={targetPath}
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {formatMiddleEllipsisPath(targetPath, 58)}
                </p>
              </div>
              <button
                type="button"
                onClick={onClose}
                aria-label="Close Open with dialog"
                className="w-8 h-8 rounded-full flex items-center justify-center shrink-0 cursor-pointer hover:bg-[var(--md-sys-color-surface-container-highest)]"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                <X size={16} />
              </button>
            </div>

            {/* Search & Show All toggle */}
            <div className="flex items-center gap-2 shrink-0">
              <div
                className="flex-1 h-10 px-3.5 rounded-full flex items-center gap-2"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-highest)" }}
              >
                <Search
                  size={15}
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                />
                <input
                  type="text"
                  autoFocus
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  placeholder="Filter applications..."
                  className="w-full bg-transparent text-sm focus:outline-none"
                />
              </div>
              <button
                type="button"
                onClick={() => setShowAll((v) => !v)}
                className="h-10 px-3.5 rounded-full text-xs font-medium cursor-pointer transition-colors shrink-0"
                style={{
                  backgroundColor: showAll
                    ? "var(--md-sys-color-secondary-container)"
                    : "var(--md-sys-color-surface-container)",
                  color: showAll
                    ? "var(--md-sys-color-on-secondary-container)"
                    : "var(--md-sys-color-on-surface-variant)",
                }}
              >
                {showAll ? "Recommended Only" : `All Apps (${data?.all_apps.length ?? 0})`}
              </button>
            </div>

            {/* Quick Utilities */}
            <div className="flex flex-wrap items-center gap-2 shrink-0">
              <SquircleButton
                variant="tonal"
                size="sm"
                icon={<FolderOpen size={13} />}
                disabled={launching}
                onClick={() => void handleReveal()}
              >
                Reveal in File Manager
              </SquircleButton>
              <SquircleButton
                variant="tonal"
                size="sm"
                icon={<Terminal size={13} />}
                disabled={launching}
                onClick={() => void handleTerminal()}
              >
                Open Terminal Here
              </SquircleButton>
            </div>

            {/* Apps List */}
            <div className="flex-1 min-h-0 overflow-y-auto space-y-4 pr-1">
              {loading ? (
                <div className="py-12 flex flex-col items-center gap-3">
                  <MorphingLoader size={44} label="Loading applications" />
                  <span
                    className="text-xs"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    Discovering MIME associations and .desktop handlers...
                  </span>
                </div>
              ) : (
                <>
                  {/* Remembered Last Used Method Pinned on Top */}
                  {lastMethod && !query && (
                    <div className="space-y-1.5">
                      <div
                        className="text-[11px] font-semibold uppercase tracking-wider px-1"
                        style={{ color: "var(--md-sys-color-primary)" }}
                      >
                        Last Used for {extLabel}
                      </div>
                      <button
                        type="button"
                        disabled={launching}
                        onClick={() => void handleRunLastMethod()}
                        className="w-full rounded-[20px] px-4 py-3 flex items-center justify-between gap-3 text-left cursor-pointer transition-all hover:brightness-110"
                        style={{
                          backgroundColor: "var(--md-sys-color-primary-container)",
                          color: "var(--md-sys-color-on-primary-container)",
                        }}
                      >
                        <div className="flex items-center gap-3 min-w-0">
                          <div
                            className="w-9 h-9 rounded-xl flex items-center justify-center shrink-0"
                            style={{
                              backgroundColor: "var(--md-sys-color-primary)",
                              color: "var(--md-sys-color-on-primary)",
                            }}
                          >
                            <History size={16} />
                          </div>
                          <div className="min-w-0">
                            <div className="flex items-center gap-2">
                              <span className="text-sm font-semibold truncate">
                                {lastMethod.kind === "app"
                                  ? lastMethod.name
                                  : lastMethod.label}
                              </span>
                              <span
                                className="px-2 py-0.5 rounded-full text-[10px] font-semibold"
                                style={{
                                  backgroundColor: "var(--md-sys-color-surface-container-highest)",
                                  color: "var(--md-sys-color-on-surface)",
                                }}
                              >
                                Last Used
                              </span>
                            </div>
                            <div className="text-[11px] font-mono opacity-80 truncate">
                              {lastMethod.kind === "app"
                                ? lastMethod.desktopId
                                : lastMethod.kind === "command"
                                  ? `Custom command: ${lastMethod.label}`
                                  : lastMethod.label}
                            </div>
                          </div>
                        </div>
                        <ExternalLink size={15} className="shrink-0" />
                      </button>
                    </div>
                  )}

                  {recommended.length > 0 && (
                    <div className="space-y-1.5">
                      <div
                        className="text-[11px] font-semibold uppercase tracking-wider px-1"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        Recommended for {data?.mime_type}
                      </div>
                      {recommended.map((app) => (
                        <button
                          key={app.desktop_id}
                          type="button"
                          disabled={launching}
                          onClick={() => void handleLaunchApp(app)}
                          className="w-full rounded-[18px] px-3.5 py-2.5 flex items-center justify-between gap-3 text-left cursor-pointer transition-colors hover:brightness-110"
                          style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                        >
                          <div className="flex items-center gap-3 min-w-0">
                            <div
                              className="w-9 h-9 rounded-xl flex items-center justify-center shrink-0"
                              style={{
                                backgroundColor: app.is_default
                                  ? "var(--md-sys-color-primary-container)"
                                  : "var(--md-sys-color-surface-container-highest)",
                                color: app.is_default
                                  ? "var(--md-sys-color-on-primary-container)"
                                  : "var(--md-sys-color-on-surface-variant)",
                              }}
                            >
                              {app.terminal ? <Terminal size={16} /> : <AppWindow size={16} />}
                            </div>
                            <div className="min-w-0">
                              <div className="flex items-center gap-2">
                                <span className="text-sm font-semibold truncate">
                                  {app.name}
                                </span>
                                {app.is_default && (
                                  <span
                                    className="px-2 py-0.5 rounded-full text-[10px] font-semibold"
                                    style={{
                                      backgroundColor: "var(--md-sys-color-primary)",
                                      color: "var(--md-sys-color-on-primary)",
                                    }}
                                  >
                                    Default
                                  </span>
                                )}
                              </div>
                              <div
                                className="text-[11px] font-mono truncate"
                                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                              >
                                {app.desktop_id}
                              </div>
                            </div>
                          </div>
                          <ExternalLink
                            size={14}
                            className="shrink-0"
                            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                          />
                        </button>
                      ))}
                    </div>
                  )}

                  {otherApps.length > 0 && (
                    <div className="space-y-1.5">
                      <div
                        className="text-[11px] font-semibold uppercase tracking-wider px-1"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        Other Applications ({otherApps.length})
                      </div>
                      {otherApps.map((app) => (
                        <button
                          key={app.desktop_id}
                          type="button"
                          disabled={launching}
                          onClick={() => void handleLaunchApp(app)}
                          className="w-full rounded-[16px] px-3.5 py-2 flex items-center justify-between gap-3 text-left cursor-pointer transition-colors hover:brightness-110"
                          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
                        >
                          <div className="flex items-center gap-3 min-w-0">
                            <div
                              className="w-8 h-8 rounded-xl flex items-center justify-center shrink-0"
                              style={{
                                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                                color: "var(--md-sys-color-on-surface-variant)",
                              }}
                            >
                              {app.terminal ? <Terminal size={14} /> : <AppWindow size={14} />}
                            </div>
                            <div className="min-w-0">
                              <div className="text-xs font-semibold truncate">{app.name}</div>
                              <div
                                className="text-[11px] font-mono truncate"
                                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                              >
                                {app.desktop_id}
                              </div>
                            </div>
                          </div>
                          <ExternalLink
                            size={13}
                            className="shrink-0"
                            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                          />
                        </button>
                      ))}
                    </div>
                  )}

                  {!lastMethod && recommended.length === 0 && otherApps.length === 0 && (
                    <p
                      className="text-xs text-center py-6"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      No matching .desktop applications found. Toggle All Apps or enter a custom command below.
                    </p>
                  )}
                </>
              )}
            </div>

            {/* Footer: Default checkbox + Custom Command */}
            <div
              className="pt-3 space-y-3 shrink-0"
              style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              <button
                type="button"
                onClick={() => setSetDefault((v) => !v)}
                className="inline-flex items-center gap-2 text-xs cursor-pointer"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                <span
                  className="w-5 h-5 rounded-md flex items-center justify-center transition-colors"
                  style={{
                    backgroundColor: setDefault
                      ? "var(--md-sys-color-primary)"
                      : "var(--md-sys-color-surface-container-highest)",
                    color: setDefault ? "var(--md-sys-color-on-primary)" : "transparent",
                  }}
                >
                  <Check size={12} strokeWidth={3} />
                </span>
                <span>
                  Set selected app as default for{" "}
                  <span className="font-mono">{data?.mime_type ?? "this type"}</span>
                </span>
              </button>

              <div className="flex items-center gap-2">
                <input
                  type="text"
                  value={customCmd}
                  onChange={(e) => setCustomCmd(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void handleRunCustom();
                  }}
                  placeholder="Custom command… (e.g. nvim or vlc)"
                  className="flex-1 h-9 px-3.5 rounded-full text-xs font-mono focus:outline-none"
                  style={{
                    backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    color: "var(--md-sys-color-on-surface)",
                  }}
                />
                <SquircleButton
                  variant="filled"
                  size="sm"
                  disabled={launching || !customCmd.trim()}
                  onClick={() => void handleRunCustom()}
                >
                  Run
                </SquircleButton>
              </div>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
