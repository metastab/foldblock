import type { FsNode } from "../api/types";

export const ANDROID_PRIMARY_ROOT = "/storage/emulated/0";

export const ANDROID_RESTRICTED_PATHS = [
  "/storage/emulated/0/Android/data",
  "/storage/emulated/0/Android/obb",
  "/sdcard/Android/data",
  "/sdcard/Android/obb",
  "/data",
  "/proc",
  "/sys",
  "/system",
  "/vendor",
] as const;

export interface AndroidExternalVolume {
  name: string;
  path: string | null;
  totalBytes: number | null;
  freeBytes: number | null;
  isRemovable: boolean;
}

export interface AndroidStorageSummary {
  totalBytes: number;
  usedBytes: number;
  freeBytes: number;
  externalVolumes: AndroidExternalVolume[];
}

export type AndroidTabId = "overview" | "analyzer" | "cleanup" | "settings";

export type AndroidJunkCategoryId =
  | "thumbnails"
  | "trash_pending"
  | "logs_temp"
  | "whatsapp_sent"
  | "whatsapp_old_db"
  | "obsolete_apks"
  | "empty_dirs";

export interface AndroidJunkItem {
  path: string;
  name: string;
  sizeBytes: number;
  isDir: boolean;
  mtimeEpoch: number;
  badge: string | null;
}

export interface AndroidJunkCategory {
  id: AndroidJunkCategoryId;
  title: string;
  description: string;
  defaultSelected: boolean;
  requiresReview: boolean;
  totalBytes: number;
  itemCount: number;
  items: AndroidJunkItem[];
}

export interface AndroidJunkReport {
  root: string;
  categories: AndroidJunkCategory[];
  totalReclaimableBytes: number;
  defaultSelectedBytes: number;
  skippedCount: number;
  truncated: boolean;
  elapsedMs: number;
}

export interface AndroidDuplicateFile {
  path: string;
  name: string;
  sizeBytes: number;
  mtimeEpoch: number;
  suggestedKeep: boolean;
  locationLabel: string;
}

export interface AndroidDuplicateGroup {
  hash: string;
  fileSize: number;
  reclaimableBytes: number;
  files: AndroidDuplicateFile[];
}

export interface AndroidDuplicateReport {
  root: string;
  groups: AndroidDuplicateGroup[];
  totalReclaimableBytes: number;
  duplicateGroupCount: number;
  duplicateFileCount: number;
  tier1Candidates: number;
  tier2Candidates: number;
  tier3Hashed: number;
  minSizeBytes: number;
  cancelled: boolean;
  elapsedMs: number;
}

export interface AndroidDeleteFailure {
  path: string;
  reason: string;
}

export interface AndroidDeleteResult {
  deletedCount: number;
  freedBytes: number;
  deletedMediaPaths: string[];
  failures: AndroidDeleteFailure[];
}

export interface AndroidAppCacheEntry {
  packageName: string;
  appName: string;
  cacheBytes: number;
  dataBytes: number;
  appBytes: number;
}

export interface AndroidAppCachesResponse {
  apps: AndroidAppCacheEntry[];
  hasUsageStats: boolean;
  statsSupported: boolean;
  totalApps: number;
}

export interface AndroidRecentFile {
  path: string;
  name: string;
  parentFolder: string;
  sizeBytes: number;
  modifiedEpochMs: number;
  extension: string | null;
}

export interface AndroidMediaStoreCategoryStat {
  bytes: number;
  count: number;
}

export interface AndroidMediaStoreOverview {
  recentFiles: AndroidRecentFile[];
  categories: {
    downloads: AndroidMediaStoreCategoryStat;
    images: AndroidMediaStoreCategoryStat;
    videos: AndroidMediaStoreCategoryStat;
    audio: AndroidMediaStoreCategoryStat;
    documents: AndroidMediaStoreCategoryStat;
  };
  queriedAtMs: number;
}

/**
 * Truncates long strings in the middle so both the leading context and trailing
 * suffix/extension remain legible (e.g. `IMG2027...4528.jpg`, `Foldblock...arm64.apk`).
 */
export function middleTruncate(text: string, maxChars: number): string {
  if (!text) return "";
  if (maxChars <= 5 || text.length <= maxChars) return text;
  const ellipsis = "...";
  const budget = maxChars - ellipsis.length;

  // Preserve file extension cleanly when present (dot after index 0, ext <= 8 chars).
  const lastSlash = text.lastIndexOf("/");
  const lastDot = text.lastIndexOf(".");
  if (lastDot > lastSlash + 1 && lastDot > 0) {
    const ext = text.slice(lastDot);
    if (ext.length <= 9 && ext.length + 3 < budget) {
      const idealTail = Math.min(ext.length + 4, budget - 4);
      const tailLen = Math.max(ext.length, idealTail);
      const headLen = budget - tailLen;
      if (headLen >= 2) {
        return `${text.slice(0, headLen)}${ellipsis}${text.slice(text.length - tailLen)}`;
      }
    }
  }

  const headLen = Math.ceil(budget * 0.56);
  const tailLen = Math.max(1, budget - headLen);
  return `${text.slice(0, headLen)}${ellipsis}${text.slice(text.length - tailLen)}`;
}

export function normalizePosixPath(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed === "/") return "/";
  return trimmed.replace(/\/+$/, "");
}

export function isRestrictedAndroidPath(path: string, skippedPaths?: Set<string>): boolean {
  const norm = normalizePosixPath(path);
  if (skippedPaths?.has(norm) || skippedPaths?.has(path)) {
    return true;
  }
  return ANDROID_RESTRICTED_PATHS.some(
    (restricted) => norm === restricted || norm.startsWith(`${restricted}/`),
  );
}

export function isProtectedAndroidPath(path: string): boolean {
  const norm = normalizePosixPath(path);
  if (
    norm === "/" ||
    norm === "/storage" ||
    norm === "/storage/emulated" ||
    norm === "/storage/emulated/0" ||
    norm === "/storage/emulated/0/Android" ||
    norm === "/sdcard" ||
    norm === "/sdcard/Android"
  ) {
    return true;
  }
  return isRestrictedAndroidPath(norm);
}

export function nodeIsRestricted(node: FsNode, skippedPaths?: Set<string>): boolean {
  return Boolean(node.is_system) || isRestrictedAndroidPath(node.path, skippedPaths);
}

export function formatBytesDecimalOrIec(bytes: number): string {
  const GB = 1_000_000_000;
  const MB = 1_000_000;
  const KB = 1_000;
  if (bytes >= 1_000 * GB) return `${(bytes / (1_000 * GB)).toFixed(2)} TB`;
  if (bytes >= GB) return `${(bytes / GB).toFixed(1)} GB`;
  if (bytes >= MB) return `${Math.round(bytes / MB)} MB`;
  if (bytes >= KB) return `${Math.round(bytes / KB)} KB`;
  return `${bytes} B`;
}

export function formatCalmDeleteError(err: unknown): string {
  const raw = String(err);
  const lower = raw.toLowerCase();
  if (lower.includes("enoent") || lower.includes("no such file") || lower.includes("not found")) {
    return "Item no longer exists (it may have already been removed).";
  }
  if (
    lower.includes("eperm") ||
    lower.includes("eacces") ||
    lower.includes("permission denied") ||
    lower.includes("operation not permitted")
  ) {
    return "Couldn't remove this item due to Android storage permissions.";
  }
  return `Couldn't remove this item: ${raw}`;
}

export function buildAndroidBreadcrumbs(rootPath: string, currentPath: string): { label: string; path: string }[] {
  const normRoot = normalizePosixPath(rootPath);
  const normCur = normalizePosixPath(currentPath);
  const crumbs: { label: string; path: string }[] = [
    {
      label: normRoot === ANDROID_PRIMARY_ROOT ? "Shared Storage" : normRoot.split("/").pop() || normRoot,
      path: normRoot,
    },
  ];
  if (normCur === normRoot || !normCur.startsWith(`${normRoot}/`)) {
    return crumbs;
  }
  const rest = normCur.slice(normRoot.length + 1);
  const parts = rest.split("/").filter(Boolean);
  let acc = normRoot;
  for (const part of parts) {
    acc = `${acc}/${part}`;
    crumbs.push({ label: part, path: acc });
  }
  return crumbs;
}
