import { FolderLock, RefreshCw, ShieldCheck } from "lucide-react";
import { AppLogo } from "../components/common/AppLogo";
import { SquircleButton } from "../components/m3/SquircleButton";

interface AndroidPermissionGateProps {
  checking: boolean;
  onRequestPermission: () => void;
  onRecheck: () => void;
}

export function AndroidPermissionGate({
  checking,
  onRequestPermission,
  onRecheck,
}: AndroidPermissionGateProps) {
  return (
    <div
      className="w-screen h-screen flex flex-col items-center justify-center px-6 py-8 overflow-y-auto"
      style={{
        backgroundColor: "var(--md-sys-color-surface-container-lowest)",
        color: "var(--md-sys-color-on-surface)",
        paddingTop: "max(2rem, env(safe-area-inset-top))",
        paddingBottom: "max(2rem, env(safe-area-inset-bottom))",
      }}
    >
      <div
        className="w-full max-w-md rounded-[30px] p-6 space-y-5 shadow-xl"
        style={{ backgroundColor: "var(--md-sys-color-surface)" }}
      >
        <div className="flex items-center gap-3">
          <AppLogo size={38} />
          <div>
            <h1 className="text-xl font-semibold tracking-tight">Foldblock</h1>
            <p
              className="text-xs"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Android Storage Analyzer · Public Storage v1
            </p>
          </div>
        </div>

        <div
          className="rounded-[22px] p-4 flex items-start gap-3"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
        >
          <div
            className="w-10 h-10 rounded-2xl shrink-0 flex items-center justify-center"
            style={{
              backgroundColor: "var(--md-sys-color-primary-container)",
              color: "var(--md-sys-color-on-primary-container)",
            }}
          >
            <FolderLock size={20} />
          </div>
          <div className="space-y-1">
            <h2 className="text-sm font-semibold">All files access needed</h2>
            <p
              className="text-xs leading-relaxed"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Foldblock analyzes your public shared storage (<code className="font-mono">/storage/emulated/0</code>) to show large folders, treemaps, and safe cache cleanups.
            </p>
          </div>
        </div>

        <div
          className="rounded-[22px] p-4 space-y-2 text-xs leading-relaxed"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-low)",
            color: "var(--md-sys-color-on-surface-variant)",
          }}
        >
          <div className="flex items-center gap-2 font-medium" style={{ color: "var(--md-sys-color-on-surface)" }}>
            <ShieldCheck size={15} style={{ color: "var(--md-sys-color-success)" }} />
            <span>Stays completely offline & local</span>
          </div>
          <p>
            No files leave your device. Without root, Android keeps other apps&apos; private data (<code className="font-mono">Android/data</code>, <code className="font-mono">Android/obb</code>) and system partitions hidden — Foldblock labels those calmly as <strong>Restricted</strong> and shows the partition gap honestly.
          </p>
        </div>

        <div className="flex flex-col gap-2.5 pt-1">
          <SquircleButton
            variant="filled"
            size="lg"
            onClick={onRequestPermission}
            className="w-full justify-center"
          >
            Grant All Files Access
          </SquircleButton>
          <button
            type="button"
            onClick={onRecheck}
            disabled={checking}
            className="h-11 w-full rounded-full flex items-center justify-center gap-2 text-xs font-medium cursor-pointer transition-opacity disabled:opacity-60"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-high)",
              color: "var(--md-sys-color-on-surface)",
            }}
          >
            <RefreshCw size={14} className={checking ? "animate-spin" : ""} />
            <span>{checking ? "Checking permission..." : "I've granted it — Check again"}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
