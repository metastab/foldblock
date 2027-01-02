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
    return { kind: "dotfile", bg: "#3B4252", fg: "#E2E8F0" };
  }
  const ext = getExtensionLower(name, extHint);
  if (ext === "pptx" || ext === "ppt" || ext === "odp") {
    return { kind: "presentation", bg: "#B84A14", fg: "#FFFFFF" };
  }
  if (ext === "docx" || ext === "doc" || ext === "odt" || ext === "rtf") {
    return { kind: "word", bg: "#1E4E9E", fg: "#FFFFFF" };
  }
  if (ext === "xlsx" || ext === "xls" || ext === "csv" || ext === "ods") {
    return { kind: "spreadsheet", bg: "#166D48", fg: "#FFFFFF" };
  }
  if (ext === "pdf") {
    return { kind: "pdf", bg: "#A3272A", fg: "#FFFFFF" };
  }
  if (ext === "txt" || ext === "md" || ext === "log") {
    return { kind: "text", bg: "#4B525C", fg: "#F1F5F9" };
  }
  if (CODE_EXTS.has(ext)) {
    return { kind: "code", bg: "#0E6485", fg: "#FFFFFF" };
  }
  if (ext === "apk" || ext === "apks" || ext === "xapk") {
    return { kind: "apk", bg: "#0E7454", fg: "#FFFFFF" };
  }
  if (ARCHIVE_EXTS.has(ext)) {
    return { kind: "archive", bg: "#9A6712", fg: "#FFFFFF" };
  }
  if (VIDEO_EXTS.has(ext)) {
    return { kind: "video", bg: "#3B3E9E", fg: "#FFFFFF" };
  }
  if (IMAGE_EXTS.has(ext)) {
    return { kind: "image", bg: "#0F7659", fg: "#FFFFFF" };
  }
  if (AUDIO_EXTS.has(ext)) {
    return { kind: "audio", bg: "#6D2FA3", fg: "#FFFFFF" };
  }
  if (TEMP_EXTS.has(ext)) {
    return { kind: "dotfile", bg: "#3B4252", fg: "#E2E8F0" };
  }
  return { kind: "generic", bg: "#3F4652", fg: "#F1F5F9" };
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
