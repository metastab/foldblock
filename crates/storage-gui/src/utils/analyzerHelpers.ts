import { api } from "../api/tauri";
import type { ExtensionStat, FsNode } from "../api/types";

export type AnalyzerSortMode = "size_desc" | "size_asc" | "name" | "items" | "mtime";
export type AnalyzerViewMode = "standard" | "advanced";
export type ExtensionScope = "folder" | "mount";

const SYSTEM_MOUNT_ROOT_NAMES = new Set([
  "lost+found",
  "proc",
  "sys",
  "dev",
  "run",
  "boot",
  "srv",
  "snap",
]);

const WINDOWS_SYSTEM_ROOT_NAMES = new Set([
  "$recycle.bin",
  "system volume information",
  "pagefile.sys",
  "hiberfil.sys",
  "swapfile.sys",
  "recovery",
  "config.msi",
  "msocache",
  "perflogs",
]);

const COMPOUND_TAR_EXTS = [
  "tar.zst",
  "tar.gz",
  "tar.xz",
  "tar.bz2",
  "tar.lz4",
  "tar.lz",
  "tar.z",
];

const CODE_EXTS = new Set([
  "rs",
  "ts",
  "tsx",
  "js",
  "jsx",
  "py",
  "go",
  "c",
  "cc",
  "cpp",
  "h",
  "hpp",
  "java",
  "kt",
  "sh",
  "bash",
  "zsh",
  "fish",
  "lua",
  "json",
  "toml",
  "yaml",
  "yml",
  "xml",
  "html",
  "css",
  "scss",
  "sql",
  "md",
  "txt",
  "conf",
  "ini",
  "lock",
]);

const IMAGE_EXTS = new Set([
  "png",
  "jpg",
  "jpeg",
  "webp",
  "gif",
  "svg",
  "bmp",
  "ico",
  "avif",
  "jxl",
  "heic",
]);

const MEDIA_EXTS = new Set([
  "mp4",
  "mkv",
  "webm",
  "mov",
  "avi",
  "mp3",
  "flac",
  "ogg",
  "opus",
  "wav",
  "m4a",
]);

const ARCHIVE_EXTS = new Set([
  "zip",
  "tar",
  "gz",
  "zst",
  "xz",
  "bz2",
  "7z",
  "rar",
  "iso",
  "img",
  "deb",
  "rpm",
  "pkg",
  ...COMPOUND_TAR_EXTS,
]);

const BINARY_EXTS = new Set([
  "bin",
  "exe",
  "dll",
  "so",
  "a",
  "rlib",
  "rmeta",
  "o",
  "bc",
  "wasm",
  "appimage",
]);

export type HiddenReason = "dotfile" | "system";

export interface HiddenClassification {
  hidden: boolean;
  reason?: HiddenReason;
}

export function classifyHiddenOrSystem(
  entry: FsNode,
  currentDirPath: string,
  mountPointSet: Set<string>,
  dotHiddenNames: Set<string>,
): HiddenClassification {
  if (entry.is_system) {
    return { hidden: true, reason: "system" };
  }
  if (entry.is_hidden) {
    return { hidden: true, reason: "dotfile" };
  }
  if (entry.name.startsWith(".") && entry.name !== "." && entry.name !== "..") {
    return { hidden: true, reason: "dotfile" };
  }
  if (dotHiddenNames.has(entry.name)) {
    return { hidden: true, reason: "dotfile" };
  }
  if (
    currentDirPath === "/" ||
    mountPointSet.has(currentDirPath) ||
    /^[A-Za-z]:\\?$/.test(currentDirPath)
  ) {
    if (
      SYSTEM_MOUNT_ROOT_NAMES.has(entry.name) ||
      WINDOWS_SYSTEM_ROOT_NAMES.has(entry.name.toLowerCase())
    ) {
      return { hidden: true, reason: "system" };
    }
  }
  return { hidden: false };
}

export function detectBuildArtifactBadge(
  node: FsNode,
  siblingNames: Set<string>,
): string | null {
  if (!node.is_dir) return null;
  if (node.name === "target" && siblingNames.has("Cargo.toml")) {
    return "Rust Build";
  }
  if (node.name === "node_modules" && siblingNames.has("package.json")) {
    return "Node Deps";
  }
  if (node.name === ".venv" || node.name === "venv" || node.name === "__pycache__") {
    return "Python Env";
  }
  if (
    (node.name === "build" || node.name === "dist") &&
    (siblingNames.has("CMakeLists.txt") || siblingNames.has("package.json"))
  ) {
    return "Build Output";
  }
  return null;
}

export type EntryCategory =
  | "dir"
  | "hidden_dir"
  | "code"
  | "image"
  | "media"
  | "archive"
  | "binary"
  | "file";

export function categorizeEntry(node: FsNode, dotHiddenNames: Set<string>): EntryCategory {
  if (node.is_dir) {
    return node.name.startsWith(".") || dotHiddenNames.has(node.name)
      ? "hidden_dir"
      : "dir";
  }
  const ext = (node.extension ?? "").toLowerCase();
  if (CODE_EXTS.has(ext)) return "code";
  if (IMAGE_EXTS.has(ext)) return "image";
  if (MEDIA_EXTS.has(ext)) return "media";
  if (ARCHIVE_EXTS.has(ext)) return "archive";
  if (BINARY_EXTS.has(ext)) return "binary";
  return "file";
}

export function computeSubtreeExtensions(
  rootNode: FsNode,
  apparentSize: boolean,
): ExtensionStat[] {
  const agg = new Map<string, { alloc: number; apparent: number; files: number }>();
  let totalMetric = 0;

  const stack: FsNode[] = [rootNode];
  while (stack.length > 0) {
    const cur = stack.pop()!;
    if (!cur.is_dir) {
      const extKey = cur.extension ? `.${cur.extension}` : "<no-ext>";
      const prev = agg.get(extKey) ?? { alloc: 0, apparent: 0, files: 0 };
      prev.alloc += cur.allocated_bytes;
      prev.apparent += cur.apparent_bytes;
      prev.files += 1;
      agg.set(extKey, prev);
      totalMetric += apparentSize ? cur.apparent_bytes : cur.allocated_bytes;
    } else {
      for (const ch of cur.children) {
        stack.push(ch);
      }
    }
  }

  const stats: ExtensionStat[] = [];
  for (const [extension, v] of agg.entries()) {
    const val = apparentSize ? v.apparent : v.alloc;
    stats.push({
      extension,
      total_bytes: v.alloc,
      apparent_bytes: v.apparent,
      file_count: v.files,
      percentage: totalMetric > 0 ? (val / totalMetric) * 100 : 0,
    });
  }

  stats.sort((a, b) =>
    apparentSize ? b.apparent_bytes - a.apparent_bytes : b.total_bytes - a.total_bytes,
  );
  return stats;
}

export function formatMiddleEllipsisPath(fullPath: string, maxLen = 42): string {
  const winHomeMatch = /^([A-Za-z]:\\Users\\[^\\]+)(\\.*)?$/i.exec(fullPath);
  const unixHomeMatch = /^(\/home\/[^/]+)(\/.*)?$/.exec(fullPath);
  const compact = winHomeMatch
    ? `~${winHomeMatch[2] ?? ""}`
    : unixHomeMatch
      ? `~${unixHomeMatch[2] ?? ""}`
      : fullPath;
  if (compact.length <= maxLen) return compact;

  const sep = fullPath.includes("\\") ? "\\" : "/";
  const parts = compact.split(/[\\/]/);
  if (parts.length <= 3) {
    const head = compact.slice(0, Math.floor(maxLen / 2) - 1);
    const tail = compact.slice(-(Math.floor(maxLen / 2) - 1));
    return `${head}…${tail}`;
  }
  const first = parts[0] || sep;
  const second = parts[1] ?? "";
  const last = parts[parts.length - 1] ?? "";
  const prefix = `${first === sep ? "" : first}${sep}${second}`;
  const candidate = `${prefix}${sep}…${sep}${last}`;
  if (candidate.length <= maxLen) return candidate;
  const availTail = Math.max(10, maxLen - prefix.length - 4);
  return `${prefix}${sep}…${sep}${last.slice(-availTail)}`;
}

export async function copyPathToClipboard(text: string): Promise<void> {
  try {
    await api.copyText(text);
    return;
  } catch {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return;
    }
    throw new Error("Clipboard unavailable");
  }
}

export interface PersistentUiPrefs {
  sortMode: AnalyzerSortMode;
  viewMode: AnalyzerViewMode;
  extScope: ExtensionScope;
}

const UI_PREFS_KEY = "storagemgr.gui.ui.v1";

export function loadUiPrefs(): PersistentUiPrefs {
  const defaults: PersistentUiPrefs = {
    sortMode: "size_desc",
    viewMode: "standard",
    extScope: "folder",
  };
  try {
    const raw = localStorage.getItem(UI_PREFS_KEY);
    if (!raw) return defaults;
    const p = JSON.parse(raw) as Partial<{
      sortMode: AnalyzerSortMode;
      viewMode: string;
      extScope: ExtensionScope;
    }>;
    const viewMode: AnalyzerViewMode =
      p.viewMode === "advanced" ? "advanced" : "standard";
    return {
      sortMode: p.sortMode ?? defaults.sortMode,
      viewMode,
      extScope: p.extScope ?? defaults.extScope,
    };
  } catch {
    return defaults;
  }
}

export function saveUiPrefs(prefs: PersistentUiPrefs): void {
  try {
    localStorage.setItem(UI_PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore storage errors
  }
}

export type LastOpenMethod =
  | { kind: "app"; desktopId: string; name: string; usedAt: number }
  | { kind: "command"; program: string; args: string[]; label: string; usedAt: number }
  | { kind: "reveal"; label: string; usedAt: number }
  | { kind: "terminal"; label: string; usedAt: number };

const OPEN_WITH_HISTORY_KEY = "storagemgr.gui.openwith.v1";

export function extensionKeyForPath(
  fullPath: string,
  isDir?: boolean,
  mimeType?: string,
): string {
  if (isDir) return "ext:__dir__";
  const slashIdx = Math.max(fullPath.lastIndexOf("/"), fullPath.lastIndexOf("\\"));
  const base = slashIdx >= 0 ? fullPath.slice(slashIdx + 1) : fullPath;
  const lower = base.toLowerCase();
  for (const compound of COMPOUND_TAR_EXTS) {
    if (lower.endsWith(`.${compound}`) && lower.length > compound.length + 1) {
      return `ext:.${compound}`;
    }
  }
  const dotIdx = lower.lastIndexOf(".");
  if (dotIdx > 0 && dotIdx < lower.length - 1) {
    return `ext:${lower.slice(dotIdx)}`;
  }
  if (mimeType) {
    return `mime:${mimeType.toLowerCase()}`;
  }
  return "ext:__none__";
}

function loadOpenWithHistoryMap(): Record<string, LastOpenMethod> {
  try {
    const raw = localStorage.getItem(OPEN_WITH_HISTORY_KEY);
    if (!raw) return {};
    return JSON.parse(raw) as Record<string, LastOpenMethod>;
  } catch {
    return {};
  }
}

export function getLastOpenMethod(
  fullPath: string,
  isDir?: boolean,
  mimeType?: string,
): LastOpenMethod | null {
  const map = loadOpenWithHistoryMap();
  const key = extensionKeyForPath(fullPath, isDir, mimeType);
  if (map[key]) return map[key];
  if (mimeType) {
    const fallbackMime = `mime:${mimeType.toLowerCase()}`;
    if (map[fallbackMime]) return map[fallbackMime];
  }
  return null;
}

export function saveLastOpenMethod(
  fullPath: string,
  method: LastOpenMethod,
  isDir?: boolean,
  mimeType?: string,
): void {
  try {
    const map = loadOpenWithHistoryMap();
    const key = extensionKeyForPath(fullPath, isDir, mimeType);
    map[key] = method;
    if (mimeType && !isDir) {
      map[`mime:${mimeType.toLowerCase()}`] = method;
    }
    localStorage.setItem(OPEN_WITH_HISTORY_KEY, JSON.stringify(map));
  } catch {
    // Ignore storage quota issues
  }
}
