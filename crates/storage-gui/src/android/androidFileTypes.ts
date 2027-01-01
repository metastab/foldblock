export type FileClassId =
  | "video"
  | "image"
  | "audio"
  | "document"
  | "code"
  | "archive"
  | "dotfile"
  | "other";

export interface FileClassMeta {
  id: FileClassId;
  label: string;
  color: string;
}

/** High-contrast dark-mode file-class palette shared across Advanced Map and icons. */
export const FILE_CLASS_PALETTE: Record<FileClassId, FileClassMeta> = {
  video: { id: "video", label: "Video", color: "#4F46E5" },
  image: { id: "image", label: "Images", color: "#10B981" },
  audio: { id: "audio", label: "Audio", color: "#9333EA" },
  document: { id: "document", label: "Docs / Text", color: "#F59E0B" },
  code: { id: "code", label: "Code / Config", color: "#0EA5E9" },
  archive: { id: "archive", label: "Archives / APKs", color: "#F97316" },
  dotfile: { id: "dotfile", label: "Dotfiles / Temp", color: "#64748B" },
  other: { id: "other", label: "Other", color: "#4B5563" },
};

export const RESTRICTED_QUAD_COLOR = "#2D313A";

const VIDEO_EXTS = new Set(["mp4", "mkv", "mov", "avi", "webm", "3gp"]);
const IMAGE_EXTS = new Set(["jpg", "jpeg", "png", "webp", "gif", "heic", "bmp", "svg"]);
const AUDIO_EXTS = new Set(["mp3", "m4a", "flac", "wav", "ogg", "aac", "opus"]);
const DOC_EXTS = new Set([
  "pdf",
  "docx",
  "doc",
  "odt",
  "rtf",
  "pptx",
  "ppt",
  "odp",
  "xlsx",
  "xls",
  "csv",
  "ods",
  "txt",
  "md",
]);
const CODE_EXTS = new Set([
  "js",
  "jsx",
  "ts",
  "tsx",
  "py",
  "cpp",
  "c",
  "h",
  "rs",
  "java",
  "kt",
  "go",
  "sh",
  "json",
  "xml",
  "yaml",
  "yml",
  "toml",
  "html",
  "css",
]);
const ARCHIVE_EXTS = new Set(["zip", "tar", "gz", "rar", "7z", "apk", "apks", "xapk"]);
const TEMP_EXTS = new Set(["tmp", "temp", "log", "bak"]);

export function getExtensionLower(name: string, extHint?: string | null): string {
  if (extHint && extHint.trim().length > 0) {
    return extHint.trim().replace(/^\./, "").toLowerCase();
  }
  const idx = name.lastIndexOf(".");
  if (idx <= 0 || idx === name.length - 1) return "";
  return name.slice(idx + 1).toLowerCase();
}

export function classifyFileClass(name: string, extHint?: string | null): FileClassId {
  if (name.startsWith(".")) return "dotfile";
  const ext = getExtensionLower(name, extHint);
  if (VIDEO_EXTS.has(ext)) return "video";
  if (IMAGE_EXTS.has(ext)) return "image";
  if (AUDIO_EXTS.has(ext)) return "audio";
  if (DOC_EXTS.has(ext)) return "document";
  if (CODE_EXTS.has(ext)) return "code";
  if (ARCHIVE_EXTS.has(ext)) return "archive";
  if (TEMP_EXTS.has(ext)) return "dotfile";
  return "other";
}

export function isMediaPreviewable(name: string, extHint?: string | null): {
  previewable: boolean;
  isVideo: boolean;
} {
  const ext = getExtensionLower(name, extHint);
  if (VIDEO_EXTS.has(ext) && ext !== "avi") {
    return { previewable: true, isVideo: true };
  }
  if (IMAGE_EXTS.has(ext)) {
    return { previewable: true, isVideo: false };
  }
  return { previewable: false, isVideo: false };
}

export type FileIconKind =
  | "presentation"
  | "word"
  | "spreadsheet"
  | "pdf"
  | "text"
  | "code"
  | "archive"
  | "apk"
  | "dotfile"
  | "video"
  | "image"
  | "audio"
  | "generic";

export function classifyFileIconKind(name: string, extHint?: string | null): {
  kind: FileIconKind;
  bg: string;
  fg: string;
} {
  if (name.startsWith(".")) {
    return { kind: "dotfile", bg: "rgba(100,116,139,0.22)", fg: "#94A3B8" };
  }
  const ext = getExtensionLower(name, extHint);
  if (ext === "pptx" || ext === "ppt" || ext === "odp") {
    return { kind: "presentation", bg: "rgba(249,115,22,0.20)", fg: "#FB923C" };
  }
  if (ext === "docx" || ext === "doc" || ext === "odt" || ext === "rtf") {
    return { kind: "word", bg: "rgba(59,130,246,0.20)", fg: "#60A5FA" };
  }
  if (ext === "xlsx" || ext === "xls" || ext === "csv" || ext === "ods") {
    return { kind: "spreadsheet", bg: "rgba(34,197,94,0.20)", fg: "#4ADE80" };
  }
  if (ext === "pdf") {
    return { kind: "pdf", bg: "rgba(239,68,68,0.20)", fg: "#F87171" };
  }
  if (ext === "txt" || ext === "md" || ext === "log") {
    return { kind: "text", bg: "rgba(168,162,158,0.20)", fg: "#D6D3D1" };
  }
  if (CODE_EXTS.has(ext)) {
    return { kind: "code", bg: "rgba(14,165,233,0.20)", fg: "#38BDF8" };
  }
  if (ext === "apk" || ext === "apks" || ext === "xapk") {
    return { kind: "apk", bg: "rgba(16,185,129,0.20)", fg: "#34D399" };
  }
  if (ARCHIVE_EXTS.has(ext)) {
    return { kind: "archive", bg: "rgba(245,158,11,0.20)", fg: "#FBBF24" };
  }
  if (VIDEO_EXTS.has(ext)) {
    return { kind: "video", bg: "rgba(79,70,229,0.24)", fg: "#818CF8" };
  }
  if (IMAGE_EXTS.has(ext)) {
    return { kind: "image", bg: "rgba(16,185,129,0.22)", fg: "#34D399" };
  }
  if (AUDIO_EXTS.has(ext)) {
    return { kind: "audio", bg: "rgba(147,51,234,0.22)", fg: "#C084FC" };
  }
  if (TEMP_EXTS.has(ext)) {
    return { kind: "dotfile", bg: "rgba(100,116,139,0.22)", fg: "#94A3B8" };
  }
  return { kind: "generic", bg: "rgba(148,163,184,0.16)", fg: "#CBD5E1" };
}

export function formatRelativeTime(epochMs: number): string {
  if (!epochMs || epochMs <= 0) return "";
  const diffMs = Date.now() - epochMs;
  if (diffMs < 0) return "Just now";
  const mins = Math.floor(diffMs / 60_000);
  if (mins < 1) return "Just now";
  if (mins < 60) return `${mins}m ago`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  if (days === 1) return "Yesterday";
  if (days < 7) return `${days}d ago`;
  return new Date(epochMs).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}
