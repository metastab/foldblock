import {
  ArrowLeft,
  Binary,
  Check,
  ChevronDown,
  ChevronRight,
  Code2,
  Copy,
  ExternalLink,
  EyeOff,
  FileArchive,
  FileImage,
  FileText,
  FileVideo,
  Folder,
  FolderCog,
  FolderOpen,
  FolderSearch,
  HardDrive,
  Link2,
  RefreshCw,
  ShieldAlert,
  Sparkles,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, formatBytesIec } from "../api/tauri";
import type {
  AnalyzeProgressEvent,
  EntryMetadataDto,
  FsNode,
  MountStatus,
  QueuedCleanupArtifact,
  ScanReport,
} from "../api/types";
import { ConfirmModal, EmptyStateCard } from "../components/common/UiPrimitives";
import { RightDrawer } from "../components/layout/RightDrawer";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { PillSegmentedControl } from "../components/m3/PillSegmentedControl";
import { SquircleButton } from "../components/m3/SquircleButton";
import { WavyProgressLinear } from "../components/m3/WavyProgressLinear";
import { OpenWithModal } from "../components/modals/OpenWithModal";
import { DesktopAdvancedTreemap } from "../components/common/DesktopAdvancedTreemap";
import { DesktopFileThumb } from "../components/common/DesktopMediaIcon";
import {
  categorizeEntry,
  classifyHiddenOrSystem,
  computeSubtreeExtensions,
  copyPathToClipboard,
  detectBuildArtifactBadge,
  formatMiddleEllipsisPath,
  getLastOpenMethod,
  loadUiPrefs,
  saveUiPrefs,
  type AnalyzerSortMode,
  type AnalyzerViewMode,
  type ExtensionScope,
  type HiddenReason,
} from "../utils/analyzerHelpers";
import { Treemap } from "./Treemap";

type TypeFilter = "all" | "dirs" | "files";

const PROTECTED_ROOTS = new Set([
  "/",
  "/boot",
  "/boot/efi",
  "/efi",
  "/bin",
  "/sbin",
  "/lib",
  "/lib64",
  "/usr",
  "/etc",
  "/var",
  "/proc",
  "/sys",
  "/dev",
  "/run",
  "/snap",
]);

function isProtectedNodePath(path: string, mounts: MountStatus[]): boolean {
  const lower = path.replace(/[\\/]+$/, "").toLowerCase();
  if (
    PROTECTED_ROOTS.has(path) ||
    path.startsWith("/usr/") ||
    path.startsWith("/etc/") ||
    /^\/home\/[^/]+\/?$/.test(path) ||
    /^\/home\/[^/]+\/\.local(\/share)?\/?$/.test(path) ||
    /^[a-z]:$/.test(lower) ||
    /^[a-z]:\\(windows|program files( \(x86\))?|programdata|users\\[^\\]+)$/.test(lower) ||
    /^[a-z]:\\users\\[^\\]+\\appdata(\\(local|roaming))?$/.test(lower)
  ) {
    return true;
  }
  return mounts.some((m) => m.mount_point === path);
}

function findNodeByPath(root: FsNode, targetPath: string): FsNode | null {
  if (root.path === targetPath) return root;
  for (const child of root.children) {
    const childPrefix =
      child.path.endsWith("/") || child.path.endsWith("\\")
        ? child.path
        : `${child.path}${child.path.includes("\\") ? "\\" : "/"}`;
    if (targetPath === child.path || targetPath.startsWith(childPrefix)) {
      const hit = findNodeByPath(child, targetPath);
      if (hit) return hit;
    }
  }
  return null;
}

function collectFlatFiles(node: FsNode, out: FsNode[] = []): FsNode[] {
  for (const child of node.children) {
    if (!child.is_dir) {
      out.push(child);
    } else {
      collectFlatFiles(child, out);
    }
  }
  return out;
}

function EntryCategoryIcon({
  node,
  dotHiddenNames,
  isSymlink,
}: {
  node: FsNode;
  dotHiddenNames: Set<string>;
  isSymlink?: boolean;
}) {
  if (isSymlink) return <Link2 size={15} />;
  const cat = categorizeEntry(node, dotHiddenNames);
  switch (cat) {
    case "hidden_dir":
      return <FolderCog size={15} />;
    case "dir":
      return <Folder size={15} />;
    case "code":
      return <Code2 size={15} />;
    case "image":
      return <FileImage size={15} />;
    case "media":
      return <FileVideo size={15} />;
    case "archive":
      return <FileArchive size={15} />;
    case "binary":
      return <Binary size={15} />;
    case "file":
    default:
      return <FileText size={15} />;
  }
}

export interface NotifyOptions {
  undoAction?: { label: string; onClick: () => void };
}

interface AnalyzerViewProps {
  platform?: "linux" | "windows";
  mounts: MountStatus[];
  requestedPath: string | null;
  onClearRequestedPath: () => void;
  searchQuery: string;
  drawerOpen: boolean;
  seedHex: string;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  onSendToCleanup: (items: QueuedCleanupArtifact[]) => void;
  onNotify: (kind: "success" | "error", message: string, opts?: NotifyOptions) => void;
}

export function AnalyzerView({
  platform = "linux",
  mounts,
  requestedPath,
  onClearRequestedPath,
  searchQuery,
  drawerOpen,
  seedHex,
  onOpenDrawer,
  onCloseDrawer,
  onSendToCleanup,
  onNotify,
}: AnalyzerViewProps) {
  const initialUi = useMemo(() => loadUiPrefs(), []);

  const [report, setReport] = useState<ScanReport | null>(null);
  const [currentDirPath, setCurrentDirPath] = useState<string | null>(null);
  const [forwardStack, setForwardStack] = useState<string[]>([]);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [multiSelected, setMultiSelected] = useState<Set<string>>(new Set());
  const [lastAnchorPath, setLastAnchorPath] = useState<string | null>(null);
  const [customPath, setCustomPath] = useState("/home");
  const [oneFileSystem, setOneFileSystem] = useState(true);
  const [apparentSize, setApparentSize] = useState(false);
  const [flatFiles, setFlatFiles] = useState(false);
  const [sortMode, setSortMode] = useState<AnalyzerSortMode>(initialUi.sortMode);
  const [typeFilter, setTypeFilter] = useState<TypeFilter>("all");
  const [viewMode, setViewMode] = useState<AnalyzerViewMode>(initialUi.viewMode);
  const [extScope, setExtScope] = useState<ExtensionScope>(initialUi.extScope);
  const [extFilter, setExtFilter] = useState<string | null>(null);

  const [dotHiddenNames, setDotHiddenNames] = useState<Set<string>>(new Set());
  const [hiddenExpanded, setHiddenExpanded] = useState(false);
  const [ungroupHidden, setUngroupHidden] = useState(false);
  const [treemapHiddenView, setTreemapHiddenView] = useState(false);
  const [hoveredPath, setHoveredPath] = useState<string | null>(null);
  const tableScrollRef = useRef<HTMLDivElement>(null);

  const [entryMeta, setEntryMeta] = useState<EntryMetadataDto | null>(null);
  const [openWithNode, setOpenWithNode] = useState<FsNode | null>(null);
  const [openWithVersion, setOpenWithVersion] = useState(0);

  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<AnalyzeProgressEvent | null>(null);
  const [pendingUacPath, setPendingUacPath] = useState<{
    path: string;
    forceRefresh: boolean;
    preserveDirPath: string | null;
  } | null>(null);
  const [dontAskUacAgain, setDontAskUacAgain] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<{
    mode: "trash" | "permanent";
    nodes: FsNode[];
  } | null>(null);
  const [deleting, setDeleting] = useState(false);

  useEffect(() => {
    saveUiPrefs({ sortMode, viewMode, extScope });
  }, [extScope, sortMode, viewMode]);

  useEffect(() => {
    if (platform === "windows" && customPath === "/home") {
      setCustomPath(mounts[0]?.mount_point ?? "C:\\");
    }
  }, [customPath, mounts, platform]);

  const mountPointSet = useMemo(
    () => new Set(mounts.map((m) => m.mount_point)),
    [mounts],
  );

  const openDirectory = useCallback((nextPath: string, clearForward = true) => {
    setFlatFiles(false);
    setTreemapHiddenView(false);
    setMultiSelected(new Set());
    setCurrentDirPath(nextPath);
    if (clearForward) {
      setForwardStack([]);
    }
  }, []);

  const executeScan = useCallback(
    async (
      targetPath: string,
      forceRefresh = false,
      preserveDirPath: string | null = null,
      scanMode: "auto" | "walker" | "mft" = "auto",
    ) => {
      const cleaned = targetPath.trim();
      if (!cleaned) return;
      setScanning(true);
      setExtFilter(null);
      setTreemapHiddenView(false);
      setMultiSelected(new Set());
      setForwardStack([]);
      setProgress({
        path: cleaned,
        files_seen: 0,
        entries_seen: 0,
        files_total: null,
        bytes_seen: 0,
        bytes_total: null,
        percent: null,
        scan_backend: scanMode === "mft" ? "mft" : "walker",
        elapsed_ms: 0,
      });
      try {
        const res = await api.startAnalyze(cleaned, {
          one_file_system: oneFileSystem,
          apparent_size: apparentSize,
          excludes: [],
          force_refresh: forceRefresh,
          scan_mode: scanMode,
        });
        setReport(res);
        const restoredDir =
          preserveDirPath && findNodeByPath(res.tree, preserveDirPath)
            ? preserveDirPath
            : res.tree.path;
        setCurrentDirPath(restoredDir);
        const restoredNode = findNodeByPath(res.tree, restoredDir) ?? res.tree;
        setSelectedPath(restoredNode.children[0]?.path ?? restoredNode.path);
        setCustomPath(res.root);
      } catch (err) {
        const msg = String(err);
        if (!msg.toLowerCase().includes("cancelled")) {
          onNotify("error", `Disk scan failed: ${msg}`);
        }
      } finally {
        setScanning(false);
      }
    },
    [apparentSize, onNotify, oneFileSystem],
  );

  const runScan = useCallback(
    async (
      targetPath: string,
      forceRefresh = false,
      preserveDirPath: string | null = null,
      skipUacPrompt = false,
    ) => {
      const cleaned = targetPath.trim();
      if (!cleaned) return;
      if (platform === "windows" && !skipUacPrompt) {
        try {
          const st = await api.getAnalyzeElevationStatus(cleaned);
          if (!st.is_elevated && st.is_ntfs_volume_root && !st.prompt_dismissed) {
            setDontAskUacAgain(false);
            setPendingUacPath({ path: cleaned, forceRefresh, preserveDirPath });
            return;
          }
        } catch {
          // Proceed immediately with standard scan if elevation probe fails
        }
      }
      await executeScan(cleaned, forceRefresh, preserveDirPath, "auto");
    },
    [executeScan, platform],
  );

  const handleUacContinueStandard = useCallback(async () => {
    const req = pendingUacPath;
    setPendingUacPath(null);
    if (!req) return;
    if (dontAskUacAgain) {
      await api.setUacPromptDismissed(true).catch(() => {});
    }
    await executeScan(req.path, req.forceRefresh, req.preserveDirPath, "walker");
  }, [dontAskUacAgain, executeScan, pendingUacPath]);

  const handleUacRunElevated = useCallback(async () => {
    const req = pendingUacPath;
    setPendingUacPath(null);
    if (!req) return;
    if (dontAskUacAgain) {
      await api.setUacPromptDismissed(true).catch(() => {});
    }
    try {
      const launched = await api.relaunchElevatedForScan(req.path);
      if (!launched) {
        // User declined or cancelled UAC — run standard walker immediately with zero error banner
        await executeScan(req.path, req.forceRefresh, req.preserveDirPath, "walker");
      }
    } catch {
      await executeScan(req.path, req.forceRefresh, req.preserveDirPath, "walker");
    }
  }, [dontAskUacAgain, executeScan, pendingUacPath]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    api
      .onAnalyzeProgress((ev) => setProgress(ev))
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    if (requestedPath) {
      const target = requestedPath;
      onClearRequestedPath();
      void runScan(target, false);
    }
  }, [onClearRequestedPath, requestedPath, runScan]);

  const currentDirNode = useMemo(() => {
    if (!report) return null;
    if (!currentDirPath) return report.tree;
    return findNodeByPath(report.tree, currentDirPath) ?? report.tree;
  }, [report, currentDirPath]);

  // Read .hidden file (Linux only; Windows hidden/system flags now come directly from the scanner)
  useEffect(() => {
    if (!currentDirNode || platform === "windows") {
      setDotHiddenNames(new Set());
      return;
    }
    const hasDotHiddenFile = currentDirNode.children.some((c) => c.name === ".hidden");
    if (!hasDotHiddenFile) {
      setDotHiddenNames(new Set());
      return;
    }
    let cancelled = false;
    api
      .readDotHidden(currentDirNode.path)
      .then((names) => {
        if (!cancelled) setDotHiddenNames(new Set(names));
      })
      .catch(() => {
        if (!cancelled) setDotHiddenNames(new Set());
      });
    return () => {
      cancelled = true;
    };
  }, [currentDirNode, platform]);

  const siblingNames = useMemo(
    () => new Set((currentDirNode?.children ?? []).map((c) => c.name)),
    [currentDirNode],
  );

  const breadcrumbs = useMemo(() => {
    if (!report || !currentDirNode) return [];
    const rootPath = report.tree.path;
    const curPath = currentDirNode.path;
    if (curPath === rootPath) return [{ label: rootPath, path: rootPath }];
    const sep = rootPath.includes("\\") || curPath.includes("\\") ? "\\" : "/";
    const rel = curPath.startsWith(rootPath)
      ? curPath.slice(rootPath.length).replace(/^[\\/]+/, "")
      : curPath;
    const segments = rel.split(/[\\/]+/).filter(Boolean);
    const items = [{ label: rootPath, path: rootPath }];
    let acc =
      rootPath === "/"
        ? ""
        : rootPath.endsWith(sep)
          ? rootPath.slice(0, -1)
          : rootPath;
    for (const seg of segments) {
      acc = `${acc}${sep}${seg}`;
      items.push({ label: seg, path: acc });
    }
    return items;
  }, [currentDirNode, report]);

  const sortNodes = useCallback(
    (list: FsNode[]) => {
      const bytesOf = (n: FsNode) => (apparentSize ? n.apparent_bytes : n.allocated_bytes);
      return [...list].sort((a, b) => {
        switch (sortMode) {
          case "size_asc":
            return bytesOf(a) - bytesOf(b);
          case "name":
            return a.name.localeCompare(b.name);
          case "items":
            return b.file_count + b.dir_count - (a.file_count + a.dir_count);
          case "mtime":
            return b.mtime_epoch - a.mtime_epoch;
          case "size_desc":
          default:
            return bytesOf(b) - bytesOf(a);
        }
      });
    },
    [apparentSize, sortMode],
  );

  const searchActive = searchQuery.trim().length > 0;

  // Partition children into visible vs Hidden & System entries cleanly
  const { regularEntries, hiddenEntries, hiddenReasons } = useMemo(() => {
    if (!currentDirNode) {
      return {
        regularEntries: [] as FsNode[],
        hiddenEntries: [] as FsNode[],
        hiddenReasons: new Map<string, HiddenReason>(),
      };
    }

    const source = flatFiles ? collectFlatFiles(currentDirNode) : currentDirNode.children;
    const q = searchQuery.trim().toLowerCase();

    const filtered = source.filter((node) => {
      if (typeFilter === "dirs" && !node.is_dir) return false;
      if (typeFilter === "files" && node.is_dir) return false;
      if (extFilter) {
        const nodeExt = node.extension ? `.${node.extension}` : "<no-ext>";
        if (node.is_dir || nodeExt !== extFilter) return false;
      }
      if (q && !node.name.toLowerCase().includes(q) && !node.path.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });

    const reasons = new Map<string, HiddenReason>();
    // Pierce collapsed block on search OR explicit Ctrl+Shift+H ungrouped mode
    if (searchActive || ungroupHidden || flatFiles) {
      for (const n of filtered) {
        const cl = classifyHiddenOrSystem(
          n,
          currentDirNode.path,
          mountPointSet,
          dotHiddenNames,
        );
        if (cl.hidden && cl.reason) reasons.set(n.path, cl.reason);
      }
      return {
        regularEntries: sortNodes(filtered),
        hiddenEntries: [] as FsNode[],
        hiddenReasons: reasons,
      };
    }

    const regular: FsNode[] = [];
    const hidden: FsNode[] = [];
    for (const n of filtered) {
      const cl = classifyHiddenOrSystem(
        n,
        currentDirNode.path,
        mountPointSet,
        dotHiddenNames,
      );
      if (cl.hidden && cl.reason) {
        hidden.push(n);
        reasons.set(n.path, cl.reason);
      } else {
        regular.push(n);
      }
    }

    return {
      regularEntries: sortNodes(regular),
      hiddenEntries: sortNodes(hidden),
      hiddenReasons: reasons,
    };
  }, [
    currentDirNode,
    dotHiddenNames,
    extFilter,
    flatFiles,
    mountPointSet,
    searchActive,
    searchQuery,
    sortNodes,
    typeFilter,
    ungroupHidden,
  ]);

  const flatSelectableNodes = useMemo(() => {
    if (viewMode === "standard" && treemapHiddenView) {
      return hiddenEntries;
    }
    if (hiddenExpanded && hiddenEntries.length > 0) {
      return [...hiddenEntries, ...regularEntries];
    }
    return regularEntries;
  }, [hiddenEntries, hiddenExpanded, regularEntries, treemapHiddenView, viewMode]);

  const selectedNode = useMemo(() => {
    if (!currentDirNode) return null;
    if (selectedPath) {
      const hit =
        flatSelectableNodes.find((n) => n.path === selectedPath) ??
        hiddenEntries.find((n) => n.path === selectedPath) ??
        findNodeByPath(currentDirNode, selectedPath);
      if (hit) return hit;
    }
    return flatSelectableNodes[0] ?? hiddenEntries[0] ?? currentDirNode;
  }, [currentDirNode, flatSelectableNodes, hiddenEntries, selectedPath]);

  // Fetch rich UNIX metadata for Inspector whenever selectedNode changes
  useEffect(() => {
    if (!selectedNode || !report) {
      setEntryMeta(null);
      return;
    }
    let cancelled = false;
    api
      .getEntryMetadata(selectedNode.path)
      .then((m) => {
        if (!cancelled) setEntryMeta(m);
      })
      .catch(() => {
        if (!cancelled) setEntryMeta(null);
      });
    return () => {
      cancelled = true;
    };
  }, [report, selectedNode]);

  // Scoped extension breakdown ("This folder" vs "Full mount")
  const activeExtensions = useMemo(() => {
    if (!report || !currentDirNode) return [];
    if (extScope === "mount" || currentDirNode.path === report.tree.path) {
      return report.extensions;
    }
    return computeSubtreeExtensions(currentDirNode, apparentSize);
  }, [apparentSize, currentDirNode, extScope, report]);

  const selectedLastOpen = useMemo(() => {
    void openWithVersion;
    if (!selectedNode) return null;
    return getLastOpenMethod(
      selectedNode.path,
      selectedNode.is_dir,
      entryMeta?.mime_type ?? undefined,
    );
  }, [entryMeta?.mime_type, openWithVersion, selectedNode]);

  const navigateBackOneStep = useCallback(() => {
    if (scanning) return;
    if (treemapHiddenView) {
      setTreemapHiddenView(false);
      return;
    }
    if (extFilter) {
      setExtFilter(null);
      return;
    }
    if (flatFiles) {
      setFlatFiles(false);
      return;
    }
    if (breadcrumbs.length > 1 && currentDirNode) {
      const parent = breadcrumbs[breadcrumbs.length - 2].path;
      setForwardStack((prev) => [...prev, currentDirNode.path]);
      setMultiSelected(new Set());
      setCurrentDirPath(parent);
      return;
    }
    if (report !== null) {
      setReport(null);
      setCurrentDirPath(null);
      setForwardStack([]);
      setMultiSelected(new Set());
    }
  }, [
    breadcrumbs,
    currentDirNode,
    extFilter,
    flatFiles,
    report,
    scanning,
    treemapHiddenView,
  ]);

  const navigateForwardOneStep = useCallback(() => {
    if (scanning || forwardStack.length === 0) return;
    const nextPath = forwardStack[forwardStack.length - 1];
    setForwardStack((prev) => prev.slice(0, -1));
    setFlatFiles(false);
    setTreemapHiddenView(false);
    setMultiSelected(new Set());
    setCurrentDirPath(nextPath);
  }, [forwardStack, scanning]);

  const triggerTrashDirect = useCallback(
    async (nodes: FsNode[]) => {
      if (!report || nodes.length === 0) return;
      const keepDir = currentDirPath;
      const valid = nodes.filter(
        (n) =>
          !isProtectedNodePath(n.path, mounts) &&
          !(
            n.path.endsWith("/.local/share/Trash") ||
            n.path.includes("/.local/share/Trash/") ||
            n.path.toLowerCase().includes("$recycle.bin")
          ),
      );
      if (valid.length === 0) {
        onNotify("error", "Selected item(s) cannot be moved to Trash directly.");
        return;
      }
      setDeleting(true);
      try {
        for (const n of valid) {
          await api.trashAnalyzerPath(n.path);
        }
        const trashedPaths = valid.map((n) => n.path);
        const label =
          valid.length === 1
            ? `Moved "${valid[0].name}" to ${platform === "windows" ? "Recycle Bin" : "Trash"}`
            : `Moved ${valid.length} items to ${platform === "windows" ? "Recycle Bin" : "Trash"}`;
        setPendingDelete(null);
        setMultiSelected(new Set());
        onNotify(
          "success",
          label,
          platform === "windows"
            ? undefined
            : {
                undoAction: {
                  label: "Undo",
                  onClick: () => {
                    void api
                      .restoreTrashedPaths(trashedPaths)
                      .then((cnt) => {
                        onNotify("success", `Restored ${cnt} item(s) from Trash`);
                        void runScan(report.root, true, keepDir);
                      })
                      .catch((err) => onNotify("error", String(err)));
                  },
                },
              },
        );
        await runScan(report.root, true, keepDir);
      } catch (err) {
        onNotify("error", String(err));
      } finally {
        setDeleting(false);
      }
    },
    [currentDirPath, mounts, onNotify, report, runScan],
  );

  const handleDeleteConfirmed = async () => {
    if (!pendingDelete || !report) return;
    const { mode, nodes } = pendingDelete;
    if (mode === "trash") {
      await triggerTrashDirect(nodes);
      return;
    }
    const keepDir = currentDirPath;
    setDeleting(true);
    try {
      let totalReclaimed = 0;
      for (const node of nodes) {
        totalReclaimed += await api.deleteAnalyzerPath(node.path);
      }
      const label =
        nodes.length === 1
          ? `Permanently deleted "${nodes[0].name}" (${formatBytesIec(totalReclaimed)} reclaimed)`
          : `Permanently deleted ${nodes.length} items (${formatBytesIec(totalReclaimed)} reclaimed)`;
      onNotify("success", label);
      setPendingDelete(null);
      setMultiSelected(new Set());
      await runScan(report.root, true, keepDir);
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setDeleting(false);
    }
  };

  const handleCopyPath = useCallback(
    async (path: string) => {
      try {
        await copyPathToClipboard(path);
        onNotify("success", `Copied path: ${formatMiddleEllipsisPath(path, 48)}`);
      } catch (err) {
        onNotify("error", `Copy failed: ${String(err)}`);
      }
    },
    [onNotify],
  );

  const handleSendNodesToCleanup = useCallback(
    (nodes: FsNode[]) => {
      const items: QueuedCleanupArtifact[] = nodes
        .filter((n) => n.is_dir && !isProtectedNodePath(n.path, mounts))
        .map((n) => ({
          path: n.path,
          name: n.name,
          bytes: apparentSize ? n.apparent_bytes : n.allocated_bytes,
          badge: detectBuildArtifactBadge(n, siblingNames) ?? "Folder Target",
        }));
      if (items.length === 0) {
        onNotify("error", "Select one or more non-protected directories to queue.");
        return;
      }
      onSendToCleanup(items);
      setMultiSelected(new Set());
    },
    [apparentSize, mounts, onNotify, onSendToCleanup, siblingNames],
  );

  const lastNavTsRef = useRef(0);

  // Mouse Back/Forward & Keyboard-first Analyzer shortcuts
  useEffect(() => {
    const onMouseUp = (e: MouseEvent) => {
      const isBack = e.button === 3 || e.button === 8;
      const isForward = e.button === 4 || e.button === 9;
      if (isBack || isForward) {
        e.preventDefault();
        e.stopPropagation();
        const now = performance.now();
        if (now - lastNavTsRef.current < 80) return;
        lastNavTsRef.current = now;
        if (isBack) navigateBackOneStep();
        else navigateForwardOneStep();
      }
    };

    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput =
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        target?.isContentEditable;
      if (inInput || openWithNode || pendingDelete || viewMode === "advanced") {
        if (e.key === "Escape" && openWithNode) setOpenWithNode(null);
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "h") {
        e.preventDefault();
        if (e.shiftKey) {
          setUngroupHidden((v) => !v);
        } else {
          setHiddenExpanded((v) => !v);
        }
        return;
      }

      if (!report) return;

      if (e.key === "Backspace" || e.key === "h" || (e.altKey && e.key === "ArrowLeft")) {
        e.preventDefault();
        navigateBackOneStep();
      } else if (e.altKey && e.key === "ArrowRight") {
        e.preventDefault();
        navigateForwardOneStep();
      } else if (e.key === "j" || e.key === "ArrowDown") {
        e.preventDefault();
        if (flatSelectableNodes.length === 0) return;
        const idx = flatSelectableNodes.findIndex((n) => n.path === selectedNode?.path);
        const next = flatSelectableNodes[Math.min(flatSelectableNodes.length - 1, idx + 1)];
        if (next) setSelectedPath(next.path);
      } else if (e.key === "k" || e.key === "ArrowUp") {
        e.preventDefault();
        if (flatSelectableNodes.length === 0) return;
        const idx = flatSelectableNodes.findIndex((n) => n.path === selectedNode?.path);
        const prev = flatSelectableNodes[Math.max(0, idx <= 0 ? 0 : idx - 1)];
        if (prev) setSelectedPath(prev.path);
      } else if (e.key === "Enter" || e.key === "l") {
        if (!selectedNode) return;
        e.preventDefault();
        if (selectedNode.is_dir) {
          openDirectory(selectedNode.path);
        } else {
          setOpenWithNode(selectedNode);
        }
      } else if (e.key === "o" && selectedNode) {
        e.preventDefault();
        setOpenWithNode(selectedNode);
      } else if (e.key === "c" && selectedNode && !e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        void handleCopyPath(selectedNode.path);
      } else if (e.key === "Delete" && selectedNode) {
        e.preventDefault();
        void triggerTrashDirect([selectedNode]);
      }
    };

    window.addEventListener("mouseup", onMouseUp, true);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mouseup", onMouseUp, true);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [
    flatSelectableNodes,
    handleCopyPath,
    navigateBackOneStep,
    navigateForwardOneStep,
    openDirectory,
    openWithNode,
    pendingDelete,
    report,
    selectedNode,
    triggerTrashDirect,
    viewMode,
  ]);

  const handleRowSelect = (
    node: FsNode,
    e: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean },
  ) => {
    if (e.ctrlKey || e.metaKey) {
      setMultiSelected((prev) => {
        const next = new Set(prev);
        if (next.has(node.path)) next.delete(node.path);
        else next.add(node.path);
        return next;
      });
      setLastAnchorPath(node.path);
      setSelectedPath(node.path);
      onOpenDrawer();
      return;
    }

    if (e.shiftKey && lastAnchorPath) {
      const a = flatSelectableNodes.findIndex((n) => n.path === lastAnchorPath);
      const b = flatSelectableNodes.findIndex((n) => n.path === node.path);
      if (a >= 0 && b >= 0) {
        const [start, end] = a <= b ? [a, b] : [b, a];
        setMultiSelected(
          new Set(flatSelectableNodes.slice(start, end + 1).map((n) => n.path)),
        );
        setSelectedPath(node.path);
        return;
      }
    }

    setMultiSelected(new Set());
    setLastAnchorPath(node.path);
    setSelectedPath(node.path);
    onOpenDrawer();
  };

  const uacPromptModal = pendingUacPath && (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
      onClick={() => void handleUacContinueStandard()}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md rounded-[28px] p-6 space-y-4 shadow-2xl"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
      >
        <h3 className="text-lg font-semibold tracking-tight">
          Fast NTFS Scan Available
        </h3>
        <p
          className="text-sm leading-relaxed"
          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
        >
          Run as Administrator for NTFS MFT fast scan (~5–10s), or continue with standard scan.
        </p>
        <label
          className="flex items-center gap-2 text-xs cursor-pointer select-none"
          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
        >
          <input
            type="checkbox"
            checked={dontAskUacAgain}
            onChange={(e) => setDontAskUacAgain(e.target.checked)}
          />
          Don&apos;t ask again
        </label>
        <div className="flex items-center justify-end gap-2.5 pt-1">
          <SquircleButton
            variant="tonal"
            size="sm"
            onClick={() => void handleUacContinueStandard()}
          >
            Continue Standard Scan
          </SquircleButton>
          <SquircleButton
            variant="filled"
            size="sm"
            onClick={() => void handleUacRunElevated()}
          >
            Run as Administrator
          </SquircleButton>
        </div>
      </div>
    </div>
  );

  if (scanning) {
    const pct = progress?.percent ?? null;
    const determinate = pct !== null;
    return (
      <>
      <div className="flex-1 flex flex-col items-center justify-center p-8">
        <div
          className="w-full max-w-md rounded-[28px] p-8 flex flex-col items-center text-center gap-4"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
        >
          <MorphingLoader size={68} label="Analyzing filesystem" />
          <div className="space-y-1 w-full">
            <div className="flex items-center justify-center gap-2.5">
              <h2 className="text-lg font-semibold tracking-tight">
                Scanning Directory Tree
              </h2>
              {determinate && (
                <span
                  className="px-2.5 py-0.5 rounded-full text-xs font-semibold tabular-nums"
                  style={{
                    backgroundColor: "var(--md-sys-color-primary-container)",
                    color: "var(--md-sys-color-on-primary-container)",
                  }}
                >
                  {Math.round(pct)}%
                </span>
              )}
            </div>
            <p
              className="text-xs font-mono truncate mx-auto max-w-xs"
              style={{ color: "var(--md-sys-color-primary)" }}
            >
              {progress?.path ?? customPath}
            </p>
          </div>
          <WavyProgressLinear
            value={determinate ? pct : 45}
            indeterminate={!determinate}
            height={14}
          />
          <div
            className="flex flex-wrap items-center justify-center gap-3 text-xs tabular-nums"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <span
              className="px-2 py-0.5 rounded-full text-[10px] font-semibold uppercase tracking-wide"
              style={{
                backgroundColor:
                  progress?.scan_backend === "mft"
                    ? "var(--md-sys-color-primary-container)"
                    : "var(--md-sys-color-secondary-container)",
                color:
                  progress?.scan_backend === "mft"
                    ? "var(--md-sys-color-on-primary-container)"
                    : "var(--md-sys-color-on-secondary-container)",
              }}
            >
              {progress?.scan_backend === "mft" ? "MFT" : "Walker"}
            </span>
            <span>
              {progress?.files_total
                ? `${(progress.entries_seen ?? 0).toLocaleString()} / ${progress.files_total.toLocaleString()} tracked`
                : `${(progress?.files_seen ?? 0).toLocaleString()} files`}
            </span>
            <span>
              {progress?.bytes_total
                ? `${formatBytesIec(progress.bytes_seen)} / ${formatBytesIec(progress.bytes_total)}`
                : `${formatBytesIec(progress?.bytes_seen ?? 0)} read`}
            </span>
            {typeof progress?.elapsed_ms === "number" && (
              <span>{(progress.elapsed_ms / 1000).toFixed(1)}s</span>
            )}
          </div>
          <SquircleButton
            variant="text"
            size="sm"
            onClick={() => void api.cancelAnalyze().catch(() => {})}
          >
            Cancel
          </SquircleButton>
        </div>
      </div>
      {uacPromptModal}
      </>
    );
  }

  // Mount Picker screen
  if (!report || !currentDirNode) {
    return (
      <>
      <div className="flex-1 min-h-0 overflow-y-auto pr-1 space-y-6 pb-4">
        <section
          className="rounded-[28px] p-6 space-y-4"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
        >
          <div>
            <h2 className="text-lg font-semibold tracking-tight">Disk Space Analyzer</h2>
            <p className="text-xs mt-0.5" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              Pick a mounted filesystem below or scan any custom folder with hardlink deduplication
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2.5">
            <input
              type="text"
              value={customPath}
              onChange={(e) => setCustomPath(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void runScan(customPath);
              }}
              placeholder="/home"
              className="flex-1 min-w-[220px] h-10 px-4 rounded-full text-sm font-mono focus:outline-none selectable-text"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                color: "var(--md-sys-color-on-surface)",
              }}
            />
            <button
              type="button"
              onClick={() => setOneFileSystem((v) => !v)}
              className="h-10 px-4 rounded-full text-xs font-medium cursor-pointer transition-colors"
              style={{
                backgroundColor: oneFileSystem
                  ? "var(--md-sys-color-secondary-container)"
                  : "var(--md-sys-color-surface-container)",
                color: oneFileSystem
                  ? "var(--md-sys-color-on-secondary-container)"
                  : "var(--md-sys-color-on-surface-variant)",
              }}
            >
              {oneFileSystem ? "Single FS: On" : "Single FS: Off"}
            </button>
            <SquircleButton
              variant="filled"
              size="md"
              icon={<FolderSearch size={16} />}
              onClick={() => void runScan(customPath)}
            >
              Scan Path
            </SquircleButton>
          </div>
        </section>

        <section className="space-y-3">
          <h3 className="text-sm font-semibold px-1">Mounted Filesystems</h3>
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3.5">
            {mounts.map((m) => (
              <button
                key={m.mount_point}
                type="button"
                onClick={() => void runScan(m.mount_point)}
                className="rounded-[24px] p-5 text-left cursor-pointer transition-colors hover:brightness-105 space-y-3"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2.5 min-w-0">
                    <HardDrive size={18} style={{ color: "var(--md-sys-color-primary)" }} />
                    <span className="font-mono font-semibold text-base truncate">
                      {m.mount_point}
                    </span>
                  </div>
                  <span
                    className="px-2.5 py-0.5 rounded-full text-[11px] font-medium"
                    style={{
                      backgroundColor: "var(--md-sys-color-surface-container-highest)",
                      color: "var(--md-sys-color-on-surface-variant)",
                    }}
                  >
                    {m.fs_type}
                  </span>
                </div>
                <div className="space-y-1.5">
                  <WavyProgressLinear value={m.used_percent} animated={false} height={11} />
                  <div
                    className="flex justify-between text-xs tabular-nums"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    <span>{formatBytesIec(m.used_bytes)} used</span>
                    <span>{formatBytesIec(m.total_bytes)}</span>
                  </div>
                </div>
              </button>
            ))}
          </div>
        </section>
      </div>
      {uacPromptModal}
    </>
    );
  }

  const currentTotalBytes = apparentSize
    ? currentDirNode.apparent_bytes
    : currentDirNode.allocated_bytes;
  const hiddenTotalBytes = hiddenEntries.reduce(
    (s, n) => s + (apparentSize ? n.apparent_bytes : n.allocated_bytes),
    0,
  );
  const hiddenPct =
    currentTotalBytes > 0 ? Math.min(100, (hiddenTotalBytes / currentTotalBytes) * 100) : 0;

  const selectedProtected = selectedNode
    ? isProtectedNodePath(selectedNode.path, mounts)
    : true;
  const selectedIsTrash = selectedNode
    ? selectedNode.path.endsWith("/.local/share/Trash") ||
      selectedNode.path.includes("/.local/share/Trash/")
    : false;
  const selectedArtifactBadge = selectedNode
    ? detectBuildArtifactBadge(selectedNode, siblingNames)
    : null;

  const multiSelectedNodes = flatSelectableNodes.filter((n) => multiSelected.has(n.path));
  const multiSelectedBytes = multiSelectedNodes.reduce(
    (s, n) => s + (apparentSize ? n.apparent_bytes : n.allocated_bytes),
    0,
  );

  const renderEntryRow = (node: FsNode, indented = false) => {
    const bytes = apparentSize ? node.apparent_bytes : node.allocated_bytes;
    const pct = currentTotalBytes > 0 ? Math.min(100, (bytes / currentTotalBytes) * 100) : 0;
    const isSelected = selectedNode?.path === node.path;
    const isHovered = hoveredPath === node.path;
    const isChecked = multiSelected.has(node.path);
    const reason = hiddenReasons.get(node.path);
    const artifactBadge = detectBuildArtifactBadge(node, siblingNames);

    return (
      <div
        key={node.path}
        onMouseEnter={() => setHoveredPath(node.path)}
        onMouseLeave={() => setHoveredPath((cur) => (cur === node.path ? null : cur))}
        onClick={(e) => handleRowSelect(node, e)}
        onDoubleClick={() => {
          if (node.is_dir) {
            openDirectory(node.path);
          } else {
            setOpenWithNode(node);
          }
        }}
        className="group rounded-[18px] px-3.5 py-2.5 flex items-center justify-between gap-4 cursor-pointer transition-colors"
        style={{
          marginLeft: indented ? "14px" : undefined,
          backgroundColor:
            isSelected || isChecked || isHovered
              ? "var(--md-sys-color-surface-container-high)"
              : indented
                ? "var(--md-sys-color-surface-container)"
                : "var(--md-sys-color-surface-container-low)",
          boxShadow: isSelected
            ? "inset 0 0 0 2px var(--md-sys-color-primary)"
            : isChecked
              ? "inset 0 0 0 1.5px var(--md-sys-color-tertiary)"
              : isHovered
                ? "inset 0 0 0 1px var(--md-sys-color-outline-variant)"
                : "none",
        }}
      >
        <div className="flex items-center gap-3 min-w-0 flex-1">
          {/* Subtle multi-select checkbox */}
          <button
            type="button"
            aria-label={`Select ${node.name}`}
            onClick={(e) => {
              e.stopPropagation();
              handleRowSelect(node, { ctrlKey: true, metaKey: true, shiftKey: false });
            }}
            className={`w-5 h-5 rounded-md flex items-center justify-center shrink-0 transition-opacity cursor-pointer ${
              isChecked ? "opacity-100" : "opacity-0 group-hover:opacity-80"
            }`}
            style={{
              backgroundColor: isChecked
                ? "var(--md-sys-color-primary)"
                : "var(--md-sys-color-surface-container-highest)",
              color: isChecked ? "var(--md-sys-color-on-primary)" : "transparent",
            }}
          >
            <Check size={12} strokeWidth={3} />
          </button>

          {node.is_dir ? (
            <div
              className="w-8 h-8 rounded-xl flex items-center justify-center shrink-0"
              style={{
                backgroundColor: "var(--md-sys-color-primary-container)",
                color: "var(--md-sys-color-on-primary-container)",
              }}
            >
              <EntryCategoryIcon node={node} dotHiddenNames={dotHiddenNames} />
            </div>
          ) : (
            <DesktopFileThumb
              path={node.path}
              name={node.name}
              extension={node.extension}
              size={32}
              platform={platform}
            />
          )}

          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="text-sm font-medium truncate">
                {node.name}
                {node.is_dir ? "/" : ""}
              </span>
              {reason && (
                <span
                  className="px-2 py-0.5 rounded-full text-[10px] font-semibold uppercase"
                  style={{
                    backgroundColor:
                      reason === "system"
                        ? "var(--md-sys-color-error-container)"
                        : "var(--md-sys-color-surface-container-highest)",
                    color:
                      reason === "system"
                        ? "var(--md-sys-color-on-error-container)"
                        : "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  {reason}
                </span>
              )}
              {artifactBadge && (
                <span
                  className="px-2 py-0.5 rounded-full text-[10px] font-semibold"
                  style={{
                    backgroundColor: "var(--md-sys-color-tertiary-container)",
                    color: "var(--md-sys-color-on-tertiary-container)",
                  }}
                >
                  {artifactBadge}
                </span>
              )}
            </div>
            <div
              className="text-[11px] truncate font-mono"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              {node.is_dir
                ? `${node.file_count.toLocaleString()} files · ${node.dir_count.toLocaleString()} dirs`
                : formatMiddleEllipsisPath(node.path, 52)}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-4 shrink-0">
          <div className="hidden sm:flex items-center gap-2 w-32">
            <div
              className="flex-1 h-2 rounded-full overflow-hidden"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-highest)",
              }}
            >
              <div
                className="h-full rounded-full"
                style={{
                  width: `${Math.max(2, pct)}%`,
                  backgroundColor: "var(--md-sys-color-primary)",
                }}
              />
            </div>
            <span
              className="w-11 text-right text-[11px] tabular-nums"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              {pct.toFixed(1)}%
            </span>
          </div>

          <div className="w-20 text-right text-sm font-semibold tabular-nums">
            {formatBytesIec(bytes)}
          </div>
        </div>
      </div>
    );
  };

  return (
    <div className="flex-1 min-h-0 flex gap-3 relative">
      <div className="flex-1 min-w-0 flex flex-col gap-3 min-h-0">
        {/* Top Toolbar & Breadcrumbs */}
        <div
          className="rounded-[24px] px-4 py-3 space-y-2.5 shrink-0"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 flex-wrap min-w-0">
              <SquircleButton
                variant="outlined"
                size="sm"
                icon={<ArrowLeft size={14} />}
                onClick={navigateBackOneStep}
                title="Back one step (Mouse Back / Backspace)"
              >
                {treemapHiddenView
                  ? "Folder"
                  : breadcrumbs.length > 1
                    ? "Back"
                    : "Mounts"}
              </SquircleButton>
              <div className="flex items-center gap-1 flex-wrap ml-1">
                {breadcrumbs.map((crumb, idx) => (
                  <div key={crumb.path} className="flex items-center gap-1">
                    {idx > 0 && (
                      <ChevronRight
                        size={13}
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      />
                    )}
                    <button
                      type="button"
                      onClick={() => openDirectory(crumb.path)}
                      className="px-2.5 py-1 rounded-full text-xs font-mono cursor-pointer transition-colors"
                      style={{
                        backgroundColor:
                          idx === breadcrumbs.length - 1 && !treemapHiddenView
                            ? "var(--md-sys-color-secondary-container)"
                            : "var(--md-sys-color-surface-container)",
                        color:
                          idx === breadcrumbs.length - 1 && !treemapHiddenView
                            ? "var(--md-sys-color-on-secondary-container)"
                            : "var(--md-sys-color-on-surface-variant)",
                      }}
                    >
                      {crumb.label}
                    </button>
                  </div>
                ))}
                {treemapHiddenView && (
                  <div className="flex items-center gap-1">
                    <ChevronRight
                      size={13}
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    />
                    <span
                      className="px-2.5 py-1 rounded-full text-xs font-medium inline-flex items-center gap-1"
                      style={{
                        backgroundColor: "var(--md-sys-color-tertiary-container)",
                        color: "var(--md-sys-color-on-tertiary-container)",
                      }}
                    >
                      <EyeOff size={12} /> Hidden Items
                    </span>
                  </div>
                )}
              </div>
            </div>

            <div className="flex items-center gap-2">
              {report.scan_backend && (
                <span
                  title={report.fallback_reason ?? `Scanned using ${report.scan_backend} backend`}
                  className="px-2.5 py-1 rounded-full text-[10px] font-semibold uppercase tracking-wide tabular-nums"
                  style={{
                    backgroundColor:
                      report.scan_backend === "mft"
                        ? "var(--md-sys-color-primary-container)"
                        : "var(--md-sys-color-secondary-container)",
                    color:
                      report.scan_backend === "mft"
                        ? "var(--md-sys-color-on-primary-container)"
                        : "var(--md-sys-color-on-secondary-container)",
                  }}
                >
                  {report.scan_backend === "mft" ? "MFT" : "Walker"}
                  {typeof report.elapsed_ms === "number"
                    ? ` · ${(report.elapsed_ms / 1000).toFixed(1)}s`
                    : ""}
                </span>
              )}
              {report.unaccounted_bytes !== null && report.unaccounted_bytes > 1024 * 1024 && (
                <span
                  title="Difference between filesystem used blocks and scanned entries (reserved space, cross-mount directories, or unreadable system paths)"
                  className="px-2.5 py-1 rounded-full text-[11px] tabular-nums"
                  style={{
                    backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    color: "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  Unaccounted: {formatBytesIec(report.unaccounted_bytes)}
                </span>
              )}
              <SquircleButton
                variant="tonal"
                size="sm"
                icon={<RefreshCw size={13} />}
                onClick={() => void runScan(report.root, true, currentDirPath)}
              >
                Rescan
              </SquircleButton>
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-1.5">
              <PillSegmentedControl<AnalyzerSortMode>
                layoutId="analyzer-sort-pill"
                size="sm"
                value={sortMode}
                onChange={setSortMode}
                options={[
                  { value: "size_desc", label: "Size ↓" },
                  { value: "size_asc", label: "Size ↑" },
                  { value: "name", label: "Name" },
                  { value: "items", label: "Items" },
                ]}
              />
              <PillSegmentedControl<TypeFilter>
                layoutId="analyzer-type-pill"
                size="sm"
                value={typeFilter}
                onChange={setTypeFilter}
                options={[
                  { value: "all", label: "All" },
                  { value: "dirs", label: "Dirs" },
                  { value: "files", label: "Files" },
                ]}
              />
              <button
                type="button"
                onClick={() => setFlatFiles((v) => !v)}
                className="px-3 py-1.5 rounded-full text-xs font-medium cursor-pointer"
                style={{
                  backgroundColor: flatFiles
                    ? "var(--md-sys-color-tertiary-container)"
                    : "var(--md-sys-color-surface-container)",
                  color: flatFiles
                    ? "var(--md-sys-color-on-tertiary-container)"
                    : "var(--md-sys-color-on-surface-variant)",
                }}
              >
                Flat Files
              </button>
              <button
                type="button"
                onClick={() => setApparentSize((v) => !v)}
                className="px-3 py-1.5 rounded-full text-xs font-medium cursor-pointer"
                style={{
                  backgroundColor: apparentSize
                    ? "var(--md-sys-color-tertiary-container)"
                    : "var(--md-sys-color-surface-container)",
                  color: apparentSize
                    ? "var(--md-sys-color-on-tertiary-container)"
                    : "var(--md-sys-color-on-surface-variant)",
                }}
              >
                {apparentSize ? "Apparent" : "Allocated"}
              </button>
              {extFilter && (
                <button
                  type="button"
                  onClick={() => setExtFilter(null)}
                  className="px-3 py-1.5 rounded-full text-xs font-medium cursor-pointer"
                  style={{
                    backgroundColor: "var(--md-sys-color-primary-container)",
                    color: "var(--md-sys-color-on-primary-container)",
                  }}
                >
                  Ext: {extFilter} ×
                </button>
              )}
            </div>

            <PillSegmentedControl<AnalyzerViewMode>
              layoutId="analyzer-view-pill"
              size="sm"
              value={viewMode}
              onChange={(m) => {
                setViewMode(m);
                if (m === "advanced") setTreemapHiddenView(false);
              }}
              options={[
                { value: "standard", label: "Standard" },
                { value: "advanced", label: "Advanced Map" },
              ]}
            />
          </div>
        </div>

        {/* Explorer Canvas: Files Table (Top) + Docked Pure-Quad Local Treemap (Bottom) */}
        <div className="flex-1 min-h-0 flex flex-col gap-2.5 overflow-hidden">
          {regularEntries.length === 0 && hiddenEntries.length === 0 ? (
            <EmptyStateCard
              icon={<FolderSearch size={24} />}
              title="No Entries Match Filters"
              message="Try clearing the search bar, switching Flat Files, or clearing the extension filter."
            />
          ) : (
            <>
              <div
                ref={tableScrollRef}
                className="flex-1 min-h-0 overflow-y-auto pr-1 pb-2"
              >
                <div className="space-y-1.5">
                  {/* Pinned Hidden & System Items summary block (always on top regardless of sort) */}
                  {hiddenEntries.length > 0 && (
                    <div
                      className="rounded-[22px] p-2 space-y-2 mb-2"
                      style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
                    >
                      <button
                        type="button"
                        onClick={() => setHiddenExpanded((v) => !v)}
                        title="Toggle Hidden & System Items (Ctrl+H)"
                        className="w-full rounded-[16px] px-3.5 py-2.5 flex items-center justify-between gap-4 text-left cursor-pointer transition-colors hover:brightness-110"
                        style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                      >
                        <div className="flex items-center gap-3 min-w-0 flex-1">
                          <div
                            className="w-8 h-8 rounded-xl flex items-center justify-center shrink-0"
                            style={{
                              backgroundColor: "var(--md-sys-color-tertiary-container)",
                              color: "var(--md-sys-color-on-tertiary-container)",
                            }}
                          >
                            <EyeOff size={15} />
                          </div>
                          <div className="min-w-0">
                            <div className="flex items-center gap-2">
                              <span className="text-sm font-semibold">
                                Hidden &amp; System Items
                              </span>
                              <span
                                className="px-2 py-0.5 rounded-full text-[10px] font-semibold tabular-nums"
                                style={{
                                  backgroundColor: "var(--md-sys-color-surface-container-highest)",
                                  color: "var(--md-sys-color-on-surface-variant)",
                                }}
                              >
                                {hiddenEntries.length} items
                              </span>
                            </div>
                            <div
                              className="text-[11px] font-mono truncate"
                              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                            >
                              {hiddenEntries
                                .slice(0, 3)
                                .map((h) => h.name)
                                .join(", ")}
                              {hiddenEntries.length > 3
                                ? ` +${hiddenEntries.length - 3} more`
                                : ""}
                            </div>
                          </div>
                        </div>

                        <div className="flex items-center gap-4 shrink-0">
                          <div className="hidden sm:flex items-center gap-2 w-32">
                            <div
                              className="flex-1 h-2 rounded-full overflow-hidden"
                              style={{
                                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                              }}
                            >
                              <div
                                className="h-full rounded-full"
                                style={{
                                  width: `${Math.max(2, hiddenPct)}%`,
                                  backgroundColor: "var(--md-sys-color-tertiary)",
                                }}
                              />
                            </div>
                            <span
                              className="w-11 text-right text-[11px] tabular-nums"
                              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                            >
                              {hiddenPct.toFixed(1)}%
                            </span>
                          </div>
                          <div className="w-20 text-right text-sm font-semibold tabular-nums">
                            {formatBytesIec(hiddenTotalBytes)}
                          </div>
                          {hiddenExpanded ? <ChevronDown size={16} /> : <ChevronRight size={16} />}
                        </div>
                      </button>

                      {hiddenExpanded && (
                        <div className="space-y-1.5 pb-1">
                          {hiddenEntries.map((h) => renderEntryRow(h, true))}
                        </div>
                      )}
                    </div>
                  )}

                  {regularEntries.map((node) => renderEntryRow(node, false))}
                </div>
              </div>

              {/* Docked Bottom Pure-Quad Local Treemap */}
              <div
                className="shrink-0 rounded-[18px] p-2 flex flex-col gap-1.5"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-low)",
                  border: "1px solid var(--md-sys-color-outline-variant)",
                }}
              >
                <div className="flex items-center justify-between gap-2 px-1">
                  <div className="flex items-center gap-2 min-w-0">
                    <span
                      className="text-[11px] font-semibold uppercase tracking-wider shrink-0"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      Local Treemap
                    </span>
                    <span
                      className="text-[11px] font-mono truncate"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {treemapHiddenView
                        ? `${currentDirNode.name} · Hidden Items`
                        : currentDirNode.path}
                    </span>
                  </div>
                  <div className="flex items-center gap-2 shrink-0">
                    {treemapHiddenView && (
                      <button
                        type="button"
                        onClick={() => setTreemapHiddenView(false)}
                        className="px-2 py-0.5 rounded-full text-[10.5px] font-medium cursor-pointer"
                        style={{
                          backgroundColor: "var(--md-sys-color-secondary-container)",
                          color: "var(--md-sys-color-on-secondary-container)",
                        }}
                      >
                        Show all entries
                      </button>
                    )}
                    <span
                      className="text-[10.5px] hidden sm:inline"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      Click to select · Double-click folder to zoom
                    </span>
                  </div>
                </div>
                <div className="relative w-full h-[196px] xl:h-[228px] overflow-hidden">
                  <Treemap
                    nodes={treemapHiddenView ? hiddenEntries : regularEntries}
                    hiddenAggregate={
                      !treemapHiddenView && hiddenEntries.length > 0
                        ? { count: hiddenEntries.length, bytes: hiddenTotalBytes }
                        : null
                    }
                    apparentSize={apparentSize}
                    totalParentBytes={treemapHiddenView ? hiddenTotalBytes : currentTotalBytes}
                    selectedPath={selectedNode?.path ?? null}
                    highlightedPath={hoveredPath}
                    seedHex={seedHex}
                    compact
                    pureQuad
                    onHover={(n) => setHoveredPath(n?.path ?? null)}
                    onSelect={(n) => {
                      setSelectedPath(n.path);
                      onOpenDrawer();
                    }}
                    onOpenDir={(n) => openDirectory(n.path)}
                    onOpenHiddenGroup={() => setTreemapHiddenView(true)}
                    onInspectRemainder={() => {
                      setSortMode("size_desc");
                      tableScrollRef.current?.scrollTo({
                        top: tableScrollRef.current.scrollHeight,
                        behavior: "smooth",
                      });
                    }}
                  />
                </div>
              </div>
            </>
          )}
        </div>
      </div>

      {/* Multi-Select Floating Bulk Bar */}
      {multiSelectedNodes.length >= 2 && (
        <div
          className="fixed bottom-5 left-1/2 -translate-x-1/2 z-40 rounded-full px-5 py-2.5 shadow-2xl flex items-center gap-3"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-highest)",
            boxShadow: "0 12px 32px rgba(0, 0, 0, 0.45)",
          }}
        >
          <span className="text-xs font-semibold tabular-nums">
            {multiSelectedNodes.length} selected · {formatBytesIec(multiSelectedBytes)}
          </span>
          <SquircleButton
            variant="danger"
            size="sm"
            icon={<Trash2 size={13} />}
            onClick={() =>
              void triggerTrashDirect(multiSelectedNodes)
            }
          >
            Move to Trash
          </SquircleButton>
          {multiSelectedNodes.some((n) => n.is_dir && !isProtectedNodePath(n.path, mounts)) && (
            <SquircleButton
              variant="tonal"
              size="sm"
              icon={<Sparkles size={13} />}
              onClick={() => handleSendNodesToCleanup(multiSelectedNodes)}
            >
              Send to Cleanup
            </SquircleButton>
          )}
          <button
            type="button"
            onClick={() => setMultiSelected(new Set())}
            aria-label="Clear selection"
            className="p-1.5 rounded-full cursor-pointer hover:bg-[var(--md-sys-color-surface-container)]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <X size={14} />
          </button>
        </div>
      )}

      {/* Right Extensions & Entry Inspector Drawer */}
      <RightDrawer
        open={drawerOpen}
        title={selectedNode?.name ?? "Inspector"}
        subtitle={`${formatBytesIec(
          selectedNode
            ? apparentSize
              ? selectedNode.apparent_bytes
              : selectedNode.allocated_bytes
            : 0,
        )} · ${report.fs_type ?? "fs"}`}
        onClose={onCloseDrawer}
      >
        {selectedNode && (
          <div
            className="rounded-[22px] p-4 space-y-3"
            style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
          >
            {/* Middle-ellipsis formatted path + Copy */}
            <div className="flex items-center justify-between gap-2">
              <span
                title={selectedNode.path}
                className="text-xs font-mono truncate selectable-text"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {formatMiddleEllipsisPath(selectedNode.path, 38)}
              </span>
              <button
                type="button"
                title="Copy full path (c)"
                onClick={() => void handleCopyPath(selectedNode.path)}
                className="p-1.5 rounded-full shrink-0 cursor-pointer hover:bg-[var(--md-sys-color-surface-container-highest)]"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                <Copy size={13} />
              </button>
            </div>

            {/* Open with + Quick Utilities */}
            <div className="flex flex-wrap items-center gap-1.5">
              {selectedLastOpen && (
                <SquircleButton
                  variant="filled"
                  size="sm"
                  icon={<ExternalLink size={13} />}
                  onClick={() => {
                    const p = selectedNode.path;
                    const label =
                      selectedLastOpen.kind === "app"
                        ? selectedLastOpen.name
                        : selectedLastOpen.label;
                    if (selectedLastOpen.kind === "app") {
                      void api
                        .openPathWithApp(p, selectedLastOpen.desktopId, false)
                        .then(() => onNotify("success", `Opened "${selectedNode.name}" with ${label}`))
                        .catch((e) => onNotify("error", String(e)));
                    } else if (selectedLastOpen.kind === "command") {
                      void api
                        .openPathWithCommand(p, selectedLastOpen.program, selectedLastOpen.args)
                        .then(() => onNotify("success", `Launched ${label}`))
                        .catch((e) => onNotify("error", String(e)));
                    } else if (selectedLastOpen.kind === "reveal") {
                      void api
                        .revealInFileManager(p)
                        .catch((e) => onNotify("error", String(e)));
                    } else {
                      void api
                        .openTerminalHere(p)
                        .catch((e) => onNotify("error", String(e)));
                    }
                  }}
                  title="Quick open with last used method for this extension"
                >
                  Open · {selectedLastOpen.kind === "app" ? selectedLastOpen.name : selectedLastOpen.label}
                </SquircleButton>
              )}
              <SquircleButton
                variant="tonal"
                size="sm"
                icon={<ExternalLink size={13} />}
                onClick={() => setOpenWithNode(selectedNode)}
                title="Open with application (o)"
              >
                Open with
              </SquircleButton>
              <button
                type="button"
                title="Copy Path (c)"
                onClick={() => void handleCopyPath(selectedNode.path)}
                className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-highest)]"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-low)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                <Copy size={14} />
              </button>
              <button
                type="button"
                title="Reveal in File Manager"
                onClick={() =>
                  void api
                    .revealInFileManager(selectedNode.path)
                    .catch((e) => onNotify("error", String(e)))
                }
                className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-highest)]"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-low)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                <FolderOpen size={14} />
              </button>
              <button
                type="button"
                title="Open Terminal Here"
                onClick={() =>
                  void api
                    .openTerminalHere(selectedNode.path)
                    .catch((e) => onNotify("error", String(e)))
                }
                className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-highest)]"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-low)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                <Terminal size={14} />
              </button>
            </div>

            {selectedNode.is_dir && selectedNode.path !== currentDirNode.path && (
              <div className="flex flex-wrap gap-1.5">
                <SquircleButton
                  variant="outlined"
                  size="sm"
                  onClick={() => openDirectory(selectedNode.path)}
                >
                  Open Directory
                </SquircleButton>
                {selectedArtifactBadge && !selectedProtected && (
                  <SquircleButton
                    variant="tonal"
                    size="sm"
                    icon={<Sparkles size={13} />}
                    onClick={() => handleSendNodesToCleanup([selectedNode])}
                  >
                    Send to Cleanup
                  </SquircleButton>
                )}
              </div>
            )}

            {/* Rich UNIX Metadata */}
            <div
              className="grid grid-cols-2 gap-2 pt-2 text-[11px] tabular-nums"
              style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              <div>
                <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  Allocated
                </div>
                <div className="font-semibold">
                  {formatBytesIec(selectedNode.allocated_bytes)}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  Apparent
                </div>
                <div className="font-semibold">
                  {formatBytesIec(selectedNode.apparent_bytes)}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  Modified
                </div>
                <div className="font-medium truncate">
                  {selectedNode.mtime_epoch > 0
                    ? new Date(selectedNode.mtime_epoch * 1000).toLocaleDateString()
                    : "-"}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  Permissions
                </div>
                <div className="font-mono font-medium">
                  {entryMeta ? `${entryMeta.permissions} (${entryMeta.mode_octal})` : "-"}
                </div>
              </div>
              {entryMeta?.is_symlink && entryMeta.symlink_target && (
                <div className="col-span-2">
                  <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                    Symlink Target
                  </div>
                  <div className="font-mono truncate" title={entryMeta.symlink_target}>
                    → {entryMeta.symlink_target}
                  </div>
                </div>
              )}
            </div>

            {/* Separated Destructive Controls */}
            <div
              className="pt-2.5 flex flex-wrap items-center gap-2"
              style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              {selectedProtected ? (
                <span
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs font-medium"
                  style={{
                    backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    color: "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  <ShieldAlert size={13} /> System Protected
                </span>
              ) : (
                <>
                  {!selectedIsTrash && (
                    <SquircleButton
                      variant="outlined"
                      size="sm"
                      disabled={deleting}
                      onClick={() => void triggerTrashDirect([selectedNode])}
                    >
                      Move to Trash
                    </SquircleButton>
                  )}
                  <SquircleButton
                    variant="danger"
                    size="sm"
                    icon={<Trash2 size={13} />}
                    disabled={deleting}
                    onClick={() =>
                      setPendingDelete({ mode: "permanent", nodes: [selectedNode] })
                    }
                  >
                    Delete Permanently
                  </SquircleButton>
                </>
              )}
            </div>
          </div>
        )}

        {/* Scoped Extensions Breakdown */}
        <div className="space-y-2.5">
          <div className="flex items-center justify-between gap-2">
            <span
              className="text-xs font-medium uppercase tracking-wider"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Extensions
            </span>
            <PillSegmentedControl<ExtensionScope>
              layoutId="analyzer-ext-scope-pill"
              size="sm"
              value={extScope}
              onChange={setExtScope}
              options={[
                { value: "folder", label: "This folder" },
                { value: "mount", label: "Full mount" },
              ]}
            />
          </div>

          {extFilter && (
            <button
              type="button"
              onClick={() => setExtFilter(null)}
              className="text-xs px-2.5 py-1 rounded-full cursor-pointer"
              style={{
                backgroundColor: "var(--md-sys-color-primary-container)",
                color: "var(--md-sys-color-on-primary-container)",
              }}
            >
              Filtering {extFilter} · Clear ×
            </button>
          )}

          <div className="space-y-1.5">
            {activeExtensions.slice(0, 14).map((ext) => {
              const active = extFilter === ext.extension;
              return (
                <button
                  key={ext.extension}
                  type="button"
                  onClick={() => setExtFilter(active ? null : ext.extension)}
                  className="w-full rounded-[14px] px-3 py-2 text-left cursor-pointer transition-colors space-y-1"
                  style={{
                    backgroundColor: active
                      ? "var(--md-sys-color-secondary-container)"
                      : "var(--md-sys-color-surface-container)",
                  }}
                >
                  <div className="flex items-center justify-between text-xs tabular-nums">
                    <span className="font-mono font-semibold">{ext.extension}</span>
                    <span>
                      {formatBytesIec(
                        apparentSize ? ext.apparent_bytes : ext.total_bytes,
                      )}{" "}
                      ({ext.percentage.toFixed(1)}%)
                    </span>
                  </div>
                  <div
                    className="h-1.5 rounded-full overflow-hidden"
                    style={{
                      backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    }}
                  >
                    <div
                      className="h-full rounded-full"
                      style={{
                        width: `${Math.min(100, Math.max(2, ext.percentage))}%`,
                        backgroundColor: "var(--md-sys-color-primary)",
                      }}
                    />
                  </div>
                </button>
              );
            })}
          </div>
        </div>
      </RightDrawer>

      <OpenWithModal
        open={openWithNode !== null}
        targetPath={openWithNode?.path ?? null}
        targetName={openWithNode?.name ?? ""}
        isDir={openWithNode?.is_dir}
        onLaunched={() => setOpenWithVersion((v) => v + 1)}
        onClose={() => setOpenWithNode(null)}
        onNotify={onNotify}
      />

      <ConfirmModal
        open={pendingDelete !== null}
        title={
          pendingDelete?.mode === "permanent"
            ? "Delete Permanently from Disk?"
            : "Move to FreeDesktop Trash?"
        }
        description={
          pendingDelete?.mode === "permanent"
            ? `This permanently deletes ${
                pendingDelete.nodes.length === 1
                  ? `"${pendingDelete.nodes[0].name}"`
                  : `${pendingDelete.nodes.length} selected items`
              } without moving to Trash. Disk space is reclaimed immediately and cannot be undone.`
            : "Selected items will be moved to FreeDesktop Trash."
        }
        paths={pendingDelete ? pendingDelete.nodes.map((n) => n.path) : []}
        confirmLabel={
          pendingDelete?.mode === "permanent" ? "Delete Permanently" : "Move to Trash"
        }
        danger
        busy={deleting}
        onCancel={() => setPendingDelete(null)}
        onConfirm={() => void handleDeleteConfirmed()}
      />

      {viewMode === "advanced" && (
        <DesktopAdvancedTreemap
          platform={platform}
          rootPath={report.tree.path}
          currentNode={currentDirNode}
          apparentSize={apparentSize}
          unaccountedBytes={Math.max(0, report.unaccounted_bytes ?? 0)}
          isAtRoot={currentDirNode.path === report.tree.path}
          onNavigateDir={(p) => openDirectory(p)}
          onOpenFile={(node) => {
            void api
              .openPathDefault(node.path)
              .catch(() => setOpenWithNode(node));
          }}
          onRevealPath={(p) => {
            void api
              .revealInFileManager(p)
              .catch((e) => onNotify("error", String(e)));
          }}
          onExit={() => setViewMode("standard")}
        />
      )}

      {uacPromptModal}
    </div>
  );
}
