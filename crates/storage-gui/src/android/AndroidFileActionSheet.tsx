import { ExternalLink, FolderSearch, Share2, Trash2, X } from "lucide-react";
import { useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../api/tauri";
import { ConfirmModal } from "../components/common/UiPrimitives";
import {
  formatBytesDecimalOrIec,
  formatCalmDeleteError,
  isProtectedAndroidPath,
  middleTruncate,
} from "./androidHelpers";
import { AndroidFileThumb } from "./AndroidMediaIcon";

export interface AndroidActionableFile {
  path: string;
  name: string;
  parentFolder: string;
  sizeBytes: number;
  extension: string | null;
}

interface AndroidFileActionSheetProps {
  file: AndroidActionableFile | null;
  onClose: () => void;
  onRevealInAnalyzer: (path: string) => void;
  onDeleted: (path: string) => void;
  onNotify: (kind: "success" | "error", text: string) => void;
}

export function AndroidFileActionSheet({
  file,
  onClose,
  onRevealInAnalyzer,
  onDeleted,
  onNotify,
}: AndroidFileActionSheetProps) {
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);

  if (!file || typeof document === "undefined") return null;

  const handleOpen = async () => {
    try {
      await api.androidOpenFile(file.path);
      onClose();
    } catch (err) {
      onNotify("error", `Could not open file: ${String(err)}`);
    }
  };

  const handleShare = async () => {
    try {
      await api.androidShareFile(file.path);
      onClose();
    } catch (err) {
      onNotify("error", `Could not share file: ${String(err)}`);
    }
  };

  const handleConfirmDelete = async () => {
    setDeleting(true);
    try {
      const res = await api.androidDeletePaths([file.path]);
      if (res.deletedCount > 0) {
        onDeleted(file.path);
        onNotify("success", `Deleted "${file.name}"`);
      } else {
        onNotify("error", res.failures[0]?.reason ?? "Could not delete file.");
      }
      setConfirmDelete(false);
      onClose();
    } catch (err) {
      setConfirmDelete(false);
      onNotify("error", formatCalmDeleteError(err));
    } finally {
      setDeleting(false);
    }
  };

  return createPortal(
    <>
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
        onClick={onClose}
        role="dialog"
        aria-modal="true"
        aria-label="File actions"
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
            <div className="flex items-center gap-3 min-w-0">
              <AndroidFileThumb
                path={file.path}
                name={file.name}
                extension={file.extension}
                size={42}
              />
              <div className="min-w-0">
                <div className="text-sm font-semibold whitespace-nowrap overflow-hidden">
                  {middleTruncate(file.name, 30)}
                </div>
                <div
                  className="text-[11px] whitespace-nowrap overflow-hidden"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {middleTruncate(file.parentFolder, 26)} · {formatBytesDecimalOrIec(file.sizeBytes)}
                </div>
              </div>
            </div>
            <button
              type="button"
              aria-label="Close actions"
              onClick={onClose}
              className="w-8 h-8 rounded-full shrink-0 flex items-center justify-center cursor-pointer"
              style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
            >
              <X size={15} />
            </button>
          </div>

          <div className="grid grid-cols-1 gap-2">
            <button
              type="button"
              onClick={() => void handleOpen()}
              className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer active:scale-[0.99] transition-transform"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <ExternalLink size={17} />
              <span>Open</span>
            </button>
            <button
              type="button"
              onClick={() => void handleShare()}
              className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer active:scale-[0.99] transition-transform"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <Share2 size={17} />
              <span>Share</span>
            </button>
            <button
              type="button"
              onClick={() => {
                const target = file.path;
                onClose();
                onRevealInAnalyzer(target);
              }}
              className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer active:scale-[0.99] transition-transform"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <FolderSearch size={17} />
              <span>Reveal in Analyzer</span>
            </button>
            {!isProtectedAndroidPath(file.path) && (
              <button
                type="button"
                onClick={() => setConfirmDelete(true)}
                className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer active:scale-[0.99] transition-transform"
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
        </div>
      </div>

      <div
        data-swipe-block={confirmDelete ? "true" : undefined}
        data-android-overlay={confirmDelete ? "true" : undefined}
        style={{ position: "relative", zIndex: 75 }}
      >
        <ConfirmModal
          open={confirmDelete}
          title="Delete File?"
          description={`Permanently delete "${file.name}" from shared storage?`}
          paths={[file.path]}
          confirmLabel="Delete"
          danger
          busy={deleting}
          onCancel={() => setConfirmDelete(false)}
          onConfirm={() => void handleConfirmDelete()}
        />
      </div>
    </>,
    document.body,
  );
}
