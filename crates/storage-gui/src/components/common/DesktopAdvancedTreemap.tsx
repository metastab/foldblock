import {
  ChevronRight,
  ExternalLink,
  FolderOpen,
  Palette,
  X,
  ZoomIn,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { formatBytesIec } from "../../api/tauri";
import type { FsNode } from "../../api/types";
import { formatMiddleEllipsisPath } from "../../utils/analyzerHelpers";
import {
  classifyDesktopFileClass,
  DESKTOP_FILE_CLASS_PALETTE,
  type FileClassId,
  UNACCOUNTED_QUAD_COLOR,
} from "../../utils/desktopFileTypes";

interface SquarifiedEntry<T> {
  data: T;
  value: number;
}

interface PlacedRect<T> {
  data: T;
  x: number;
  y: number;
  w: number;
  h: number;
}

function worstAspect(row: number[], shortSide: number): number {
  if (row.length === 0 || shortSide <= 0) return Number.POSITIVE_INFINITY;
  let sum = 0;
  let max = 0;
  let min = Number.POSITIVE_INFINITY;
  for (const v of row) {
    sum += v;
    if (v > max) max = v;
    if (v < min) min = v;
  }
  if (min <= 0 || sum <= 0) return Number.POSITIVE_INFINITY;
  const s2 = shortSide * shortSide;
  return Math.max((s2 * max) / (sum * sum), (sum * sum) / (s2 * min));
}

function squarify<T>(
  items: SquarifiedEntry<T>[],
  x0: number,
  y0: number,
  width: number,
  height: number,
): PlacedRect<T>[] {
  const positive = items.filter((i) => i.value > 0).sort((a, b) => b.value - a.value);
  if (positive.length === 0 || width < 2 || height < 2) return [];
  const totalValue = positive.reduce((s, i) => s + i.value, 0);
  if (totalValue <= 0) return [];

  const totalArea = width * height;
  const areas = positive.map((i) => (i.value / totalValue) * totalArea);
  const out: PlacedRect<T>[] = [];
  let rx = x0;
  let ry = y0;
  let rw = width;
  let rh = height;
  let row: { data: T; area: number }[] = [];

  const commit = (batch: { data: T; area: number }[]) => {
    if (batch.length === 0) return;
    const rowSum = batch.reduce((s, b) => s + b.area, 0);
    const horizontalCut = rw >= rh;
    if (horizontalCut) {
      const stripW = rh > 0 ? rowSum / rh : 0;
      let cy = ry;
      for (const b of batch) {
        const tileH = stripW > 0 ? b.area / stripW : 0;
        out.push({ data: b.data, x: rx, y: cy, w: stripW, h: tileH });
        cy += tileH;
      }
      rx += stripW;
      rw = Math.max(0, rw - stripW);
    } else {
      const stripH = rw > 0 ? rowSum / rw : 0;
      let cx = rx;
      for (const b of batch) {
        const tileW = stripH > 0 ? b.area / stripH : 0;
        out.push({ data: b.data, x: cx, y: ry, w: tileW, h: stripH });
        cx += tileW;
      }
      ry += stripH;
      rh = Math.max(0, rh - stripH);
    }
  };

  for (let i = 0; i < positive.length; i += 1) {
    const cand = { data: positive[i].data, area: areas[i] };
    if (row.length === 0) {
      row.push(cand);
      continue;
    }
    const shortSide = Math.max(1, Math.min(rw, rh));
    const curAreas = row.map((r) => r.area);
    const nextAreas = [...curAreas, cand.area];
    if (worstAspect(nextAreas, shortSide) <= worstAspect(curAreas, shortSide)) {
      row.push(cand);
    } else {
      commit(row);
      row = [cand];
    }
  }
  commit(row);

  return out.map((r) => {
    const x1 = Math.max(x0, Math.min(x0 + width, r.x));
    const y1 = Math.max(y0, Math.min(y0 + height, r.y));
    const x2 = Math.max(x1, Math.min(x0 + width, r.x + r.w));
    const y2 = Math.max(y1, Math.min(y0 + height, r.y + r.h));
    return { data: r.data, x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
  });
}

interface LeafFileInfo {
  node: FsNode | null;
  label: string;
  path: string;
  bytes: number;
  classId: FileClassId;
  isDirHeader?: boolean;
  isOther?: boolean;
  isUnaccountedGap?: boolean;
  parentDirNode?: FsNode | null;
}

interface HitRegion {
  x: number;
  y: number;
  w: number;
  h: number;
  info: LeafFileInfo;
}

function nodeBytes(node: FsNode, apparentSize: boolean): number {
  return apparentSize ? node.apparent_bytes : node.allocated_bytes;
}

/**
 * Bounded traversal collecting representative largest files inside a folder so ~850k-file
 * Windows drives stay instantaneous while preserving exact total bytes via `Other (N files)`.
 */
function collectFolderTopFiles(
  folder: FsNode,
  apparentSize: boolean,
  minKeepBytes: number,
  maxKeep: number,
  maxVisits = 25_000,
): { files: FsNode[]; visitsExhausted: boolean } {
  const candidates: FsNode[] = [];
  const stack: FsNode[] = [...folder.children];
  let visits = 0;

  while (stack.length > 0 && visits < maxVisits) {
    const n = stack.pop()!;
    visits += 1;
    if (n.is_dir) {
      // Skip tiny subtrees immediately when we already have plenty of candidates.
      if (nodeBytes(n, apparentSize) < minKeepBytes && candidates.length >= maxKeep) {
        continue;
      }
      for (let i = 0; i < n.children.length; i += 1) {
        stack.push(n.children[i]);
      }
    } else {
      const b = nodeBytes(n, apparentSize);
      if (b > 0 && b >= minKeepBytes) {
        candidates.push(n);
      }
    }
  }

  candidates.sort((a, b) => nodeBytes(b, apparentSize) - nodeBytes(a, apparentSize));
  return {
    files: candidates.slice(0, maxKeep),
    visitsExhausted: stack.length > 0,
  };
}

function buildBreadcrumbs(rootPath: string, currentPath: string) {
  if (currentPath === rootPath) return [{ label: rootPath, path: rootPath }];
  const sep = rootPath.includes("\\") || currentPath.includes("\\") ? "\\" : "/";
  const rel = currentPath.startsWith(rootPath)
    ? currentPath.slice(rootPath.length).replace(/^[\\/]+/, "")
    : currentPath;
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
}

interface DesktopAdvancedTreemapProps {
  platform: "linux" | "windows";
  rootPath: string;
  currentNode: FsNode;
  apparentSize: boolean;
  unaccountedBytes: number;
  isAtRoot: boolean;
  onNavigateDir: (path: string) => void;
  onOpenFile: (node: FsNode) => void;
  onRevealPath: (path: string) => void;
  onExit: () => void;
}

export function DesktopAdvancedTreemap({
  platform,
  rootPath,
  currentNode,
  apparentSize,
  unaccountedBytes,
  isAtRoot,
  onNavigateDir,
  onOpenFile,
  onRevealPath,
  onExit,
}: DesktopAdvancedTreemapProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const baseCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const hostRef = useRef<HTMLDivElement | null>(null);
  const hitsRef = useRef<HitRegion[]>([]);
  const [box, setBox] = useState({ width: 0, height: 0 });
  const [legendOpen, setLegendOpen] = useState(false);
  const [selected, setSelected] = useState<HitRegion | null>(null);
  const [hovered, setHovered] = useState<{
    region: HitRegion;
    x: number;
    y: number;
  } | null>(null);

  const breadcrumbs = useMemo(
    () => buildBreadcrumbs(rootPath, currentNode.path),
    [currentNode.path, rootPath],
  );

  // Reset inspection state when zooming folders.
  useEffect(() => {
    setSelected(null);
    setHovered(null);
  }, [currentNode.path]);

  // Esc exits fullscreen (closes legend first if open); Backspace navigates up one folder.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (legendOpen) {
          setLegendOpen(false);
        } else {
          onExit();
        }
        return;
      }
      if (e.key === "Backspace" && breadcrumbs.length > 1) {
        e.preventDefault();
        e.stopPropagation();
        onNavigateDir(breadcrumbs[breadcrumbs.length - 2].path);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [breadcrumbs, legendOpen, onExit, onNavigateDir]);

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const sync = (w: number, h: number) => {
      const nw = Math.floor(w);
      const nh = Math.floor(h);
      if (nw > 40 && nh > 40) {
        setBox((prev) =>
          prev.width === nw && prev.height === nh ? prev : { width: nw, height: nh },
        );
      }
    };
    const ro = new ResizeObserver((entries) => {
      for (const e of entries) sync(e.contentRect.width, e.contentRect.height);
    });
    ro.observe(el);
    const r = el.getBoundingClientRect();
    sync(r.width, r.height);
    return () => ro.disconnect();
  }, []);

  const totalViewBytes = useMemo(() => {
    const childSum = currentNode.children
      .filter((c) => nodeBytes(c, apparentSize) > 0)
      .reduce((s, c) => s + nodeBytes(c, apparentSize), 0);
    return childSum + (isAtRoot && unaccountedBytes > 0 ? unaccountedBytes : 0);
  }, [apparentSize, currentNode.children, isAtRoot, unaccountedBytes]);

  // Paint heavy treemap geometry into an offscreen buffer only when folder/size/mode changes.
  useEffect(() => {
    if (box.width < 40 || box.height < 40) return;
    const dpr = Math.min(3, window.devicePixelRatio || 1);
    let base = baseCanvasRef.current;
    if (!base) {
      base = document.createElement("canvas");
      baseCanvasRef.current = base;
    }
    base.width = Math.round(box.width * dpr);
    base.height = Math.round(box.height * dpr);
    const ctx = base.getContext("2d");
    if (!ctx) return;

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = "#0C0E12";
    ctx.fillRect(0, 0, box.width, box.height);

    // Diagonal hatch pattern for unaccounted / system reserved space at volume root.
    const hatchCanvas = document.createElement("canvas");
    hatchCanvas.width = 10;
    hatchCanvas.height = 10;
    const hctx = hatchCanvas.getContext("2d");
    if (hctx) {
      hctx.fillStyle = UNACCOUNTED_QUAD_COLOR;
      hctx.fillRect(0, 0, 10, 10);
      hctx.strokeStyle = "rgba(255,255,255,0.12)";
      hctx.lineWidth = 1.5;
      hctx.beginPath();
      hctx.moveTo(0, 10);
      hctx.lineTo(10, 0);
      hctx.stroke();
    }
    const hatchPattern = ctx.createPattern(hatchCanvas, "repeat");

    const topEntries: SquarifiedEntry<{
      kind: "dir" | "file" | "gap" | "other";
      node: FsNode | null;
      label: string;
      bytes: number;
    }>[] = [];

    const validChildren = currentNode.children
      .filter((c) => nodeBytes(c, apparentSize) > 0)
      .sort((a, b) => nodeBytes(b, apparentSize) - nodeBytes(a, apparentSize));

    let otherBytes = 0;
    let otherCount = 0;
    const minTopBytes = totalViewBytes * 0.004;

    for (const child of validChildren) {
      const b = nodeBytes(child, apparentSize);
      if (b >= minTopBytes || topEntries.length < 24) {
        topEntries.push({
          value: b,
          data: {
            kind: child.is_dir ? "dir" : "file",
            node: child,
            label: child.name,
            bytes: b,
          },
        });
      } else {
        otherBytes += b;
        otherCount += 1;
      }
    }

    if (otherCount > 0 && otherBytes > 0) {
      topEntries.push({
        value: otherBytes,
        data: {
          kind: "other",
          node: null,
          label: `Other (${otherCount} items)`,
          bytes: otherBytes,
        },
      });
    }

    if (isAtRoot && unaccountedBytes > 0) {
      topEntries.push({
        value: unaccountedBytes,
        data: {
          kind: "gap",
          node: null,
          label: "Unaccounted / System",
          bytes: unaccountedBytes,
        },
      });
    }

    const hits: HitRegion[] = [];
    const topRects = squarify(topEntries, 2, 2, box.width - 4, box.height - 4);

    for (const tr of topRects) {
      const { kind, node, label, bytes } = tr.data;

      if (kind === "gap") {
        ctx.fillStyle = hatchPattern ?? UNACCOUNTED_QUAD_COLOR;
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);
        ctx.strokeStyle = "rgba(148,163,184,0.45)";
        ctx.lineWidth = 1.5;
        ctx.strokeRect(
          tr.x + 0.75,
          tr.y + 0.75,
          Math.max(0, tr.w - 1.5),
          Math.max(0, tr.h - 1.5),
        );
        if (tr.w >= 90 && tr.h >= 38) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 4, tr.y + 4, tr.w - 8, tr.h - 8);
          ctx.clip();
          ctx.fillStyle = "#E2E8F0";
          ctx.font = "600 11px system-ui, -apple-system, sans-serif";
          ctx.fillText("Unaccounted / System", tr.x + 6, tr.y + 17);
          ctx.fillStyle = "rgba(226,232,240,0.75)";
          ctx.font = "500 10px system-ui, -apple-system, sans-serif";
          ctx.fillText(formatBytesIec(bytes), tr.x + 6, tr.y + 31);
          ctx.restore();
        }
        hits.push({
          x: tr.x,
          y: tr.y,
          w: tr.w,
          h: tr.h,
          info: {
            node: null,
            label: "Unaccounted / System",
            path: rootPath,
            bytes,
            classId: "other",
            isUnaccountedGap: true,
          },
        });
        continue;
      }

      if (kind === "other") {
        ctx.fillStyle = DESKTOP_FILE_CLASS_PALETTE.other.color;
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);
        ctx.strokeStyle = "#0C0E12";
        ctx.lineWidth = 1;
        ctx.strokeRect(
          tr.x + 0.5,
          tr.y + 0.5,
          Math.max(0, tr.w - 1),
          Math.max(0, tr.h - 1),
        );
        if (tr.w >= 64 && tr.h >= 24) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 4, tr.y + 2, tr.w - 8, tr.h - 4);
          ctx.clip();
          ctx.fillStyle = "#F1F5F9";
          ctx.font = "600 10.5px system-ui, -apple-system, sans-serif";
          ctx.fillText(label, tr.x + 5, tr.y + 14);
          ctx.restore();
        }
        hits.push({
          x: tr.x,
          y: tr.y,
          w: tr.w,
          h: tr.h,
          info: {
            node: null,
            label,
            path: currentNode.path,
            bytes,
            classId: "other",
            isOther: true,
          },
        });
        continue;
      }

      if (kind === "file" && node) {
        const cls = classifyDesktopFileClass(node.name, node.extension);
        ctx.fillStyle = DESKTOP_FILE_CLASS_PALETTE[cls].color;
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);
        ctx.strokeStyle = "#0C0E12";
        ctx.lineWidth = 1;
        ctx.strokeRect(
          tr.x + 0.5,
          tr.y + 0.5,
          Math.max(0, tr.w - 1),
          Math.max(0, tr.h - 1),
        );
        if (tr.w >= 72 && tr.h >= 28) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 4, tr.y + 2, tr.w - 8, tr.h - 4);
          ctx.clip();
          ctx.fillStyle = "#FFFFFF";
          ctx.font = "600 10.5px system-ui, -apple-system, sans-serif";
          ctx.fillText(node.name, tr.x + 5, tr.y + 14);
          if (tr.h >= 42) {
            ctx.fillStyle = "rgba(255,255,255,0.85)";
            ctx.font = "500 9.5px system-ui, -apple-system, sans-serif";
            ctx.fillText(formatBytesIec(bytes), tr.x + 5, tr.y + 27);
          }
          ctx.restore();
        }
        hits.push({
          x: tr.x,
          y: tr.y,
          w: tr.w,
          h: tr.h,
          info: {
            node,
            label: node.name,
            path: node.path,
            bytes,
            classId: cls,
          },
        });
        continue;
      }

      // Folder frame with crisp border + budgeted interior file quads.
      if (kind === "dir" && node) {
        const showHeader = tr.w >= 58 && tr.h >= 38;
        const headerH = showHeader ? 18 : 0;
        const pad = 2;
        const ix = tr.x + pad;
        const iy = tr.y + pad + headerH;
        const iw = Math.max(0, tr.w - pad * 2);
        const ih = Math.max(0, tr.h - pad * 2 - headerH);

        ctx.fillStyle = "#181B22";
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);

        if (iw >= 5 && ih >= 5) {
          const innerArea = iw * ih;
          // Minimum 16 px^2 leaf quad area budget keeps massive drives instantaneous.
          const minLeafBytes =
            innerArea > 0 ? Math.max(1, (bytes * 16) / innerArea) : Number.MAX_SAFE_INTEGER;
          const maxLeaves = Math.min(200, Math.max(10, Math.floor(innerArea / 36)));

          const { files } = collectFolderTopFiles(
            node,
            apparentSize,
            minLeafBytes,
            maxLeaves,
          );

          const leafEntries: SquarifiedEntry<LeafFileInfo>[] = [];
          let usedBytes = 0;
          for (const f of files) {
            const fb = nodeBytes(f, apparentSize);
            usedBytes += fb;
            leafEntries.push({
              value: fb,
              data: {
                node: f,
                label: f.name,
                path: f.path,
                bytes: fb,
                classId: classifyDesktopFileClass(f.name, f.extension),
                parentDirNode: node,
              },
            });
          }

          const remBytes = Math.max(0, bytes - usedBytes);
          const remFiles = Math.max(1, node.file_count - files.length);
          if (remBytes > 0) {
            leafEntries.push({
              value: remBytes,
              data: {
                node: null,
                label:
                  files.length > 0
                    ? `Other (${remFiles.toLocaleString()} files)`
                    : `${node.name} (${node.file_count.toLocaleString()} files)`,
                path: node.path,
                bytes: remBytes,
                classId: "other",
                isOther: files.length > 0,
                parentDirNode: node,
              },
            });
          }

          if (leafEntries.length === 0) {
            ctx.fillStyle = DESKTOP_FILE_CLASS_PALETTE.other.color;
            ctx.fillRect(ix, iy, iw, ih);
            hits.push({
              x: tr.x,
              y: tr.y,
              w: tr.w,
              h: tr.h,
              info: {
                node,
                label: node.name,
                path: node.path,
                bytes,
                classId: "other",
                parentDirNode: node,
              },
            });
          } else {
            const leafRects = squarify(leafEntries, ix, iy, iw, ih);
            for (const lr of leafRects) {
              ctx.fillStyle = DESKTOP_FILE_CLASS_PALETTE[lr.data.classId].color;
              ctx.fillRect(lr.x, lr.y, lr.w, lr.h);
              if (lr.w >= 4 && lr.h >= 4) {
                ctx.strokeStyle = "rgba(12,14,18,0.88)";
                ctx.lineWidth = 0.75;
                ctx.strokeRect(
                  lr.x + 0.375,
                  lr.y + 0.375,
                  Math.max(0, lr.w - 0.75),
                  Math.max(0, lr.h - 0.75),
                );
              }
              if (lr.w >= 64 && lr.h >= 24 && !lr.data.isOther) {
                ctx.save();
                ctx.beginPath();
                ctx.rect(lr.x + 2, lr.y + 1, lr.w - 4, lr.h - 2);
                ctx.clip();
                ctx.fillStyle = "rgba(255,255,255,0.92)";
                ctx.font = "500 9.5px system-ui, -apple-system, sans-serif";
                ctx.fillText(lr.data.label, lr.x + 3, lr.y + 11);
                ctx.restore();
              }
              hits.push({ x: lr.x, y: lr.y, w: lr.w, h: lr.h, info: lr.data });
            }
            if (showHeader) {
              hits.push({
                x: tr.x,
                y: tr.y,
                w: tr.w,
                h: headerH + pad,
                info: {
                  node,
                  label: node.name,
                  path: node.path,
                  bytes,
                  classId: "other",
                  isDirHeader: true,
                  parentDirNode: node,
                },
              });
            }
          }
        } else {
          ctx.fillStyle = DESKTOP_FILE_CLASS_PALETTE.other.color;
          ctx.fillRect(tr.x + 1, tr.y + 1, Math.max(0, tr.w - 2), Math.max(0, tr.h - 2));
          hits.push({
            x: tr.x,
            y: tr.y,
            w: tr.w,
            h: tr.h,
            info: {
              node,
              label: node.name,
              path: node.path,
              bytes,
              classId: "other",
              parentDirNode: node,
            },
          });
        }

        // Crisp high-contrast outer folder border.
        ctx.strokeStyle = "rgba(255,255,255,0.52)";
        ctx.lineWidth = 1.5;
        ctx.strokeRect(
          tr.x + 0.75,
          tr.y + 0.75,
          Math.max(0, tr.w - 1.5),
          Math.max(0, tr.h - 1.5),
        );

        if (showHeader) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 4, tr.y + 1, tr.w - 8, headerH);
          ctx.clip();
          ctx.fillStyle = "#F8FAFC";
          ctx.font = "700 10.5px system-ui, -apple-system, sans-serif";
          const txt = tr.w >= 130 ? `${label} · ${formatBytesIec(bytes)}` : label;
          ctx.fillText(txt, tr.x + 5, tr.y + 13);
          ctx.restore();
        }
      }
    }

    hitsRef.current = hits;
  }, [
    apparentSize,
    box.height,
    box.width,
    currentNode.children,
    currentNode.path,
    isAtRoot,
    rootPath,
    totalViewBytes,
    unaccountedBytes,
  ]);

  // Lightweight composite pass: blit cached base canvas + draw hover/selected crisp borders.
  const composite = useCallback(() => {
    const canvas = canvasRef.current;
    const base = baseCanvasRef.current;
    if (!canvas || !base || box.width < 40 || box.height < 40) return;
    const dpr = Math.min(3, window.devicePixelRatio || 1);
    if (canvas.width !== base.width || canvas.height !== base.height) {
      canvas.width = base.width;
      canvas.height = base.height;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(base, 0, 0);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    if (hovered) {
      const r = hovered.region;
      ctx.strokeStyle = "rgba(255,255,255,0.75)";
      ctx.lineWidth = 1.5;
      ctx.strokeRect(
        r.x + 0.75,
        r.y + 0.75,
        Math.max(0, r.w - 1.5),
        Math.max(0, r.h - 1.5),
      );
    }

    if (selected) {
      ctx.strokeStyle = "#FFFFFF";
      ctx.lineWidth = 2;
      ctx.strokeRect(
        selected.x + 1,
        selected.y + 1,
        Math.max(0, selected.w - 2),
        Math.max(0, selected.h - 2),
      );
    }
  }, [box.height, box.width, hovered, selected]);

  useEffect(() => {
    composite();
  }, [composite, totalViewBytes]);

  const hitTest = (clientX: number, clientY: number): HitRegion | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const px = clientX - rect.left;
    const py = clientY - rect.top;
    const hits = hitsRef.current;
    for (let i = hits.length - 1; i >= 0; i -= 1) {
      const h = hits[i];
      if (px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h) {
        return h;
      }
    }
    return null;
  };

  const handleMouseMove = (ev: React.MouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const region = hitTest(ev.clientX, ev.clientY);
    if (!region) {
      setHovered(null);
      return;
    }
    setHovered({
      region,
      x: ev.clientX - rect.left,
      y: ev.clientY - rect.top,
    });
  };

  const handleClick = (ev: React.MouseEvent<HTMLCanvasElement>) => {
    const region = hitTest(ev.clientX, ev.clientY);
    setSelected(region);
  };

  const handleDoubleClick = (ev: React.MouseEvent<HTMLCanvasElement>) => {
    const region = hitTest(ev.clientX, ev.clientY);
    if (!region) return;
    if (region.info.isDirHeader && region.info.node?.is_dir) {
      onNavigateDir(region.info.node.path);
    } else if (region.info.parentDirNode && region.info.parentDirNode.path !== currentNode.path) {
      onNavigateDir(region.info.parentDirNode.path);
    } else if (region.info.node?.is_dir) {
      onNavigateDir(region.info.node.path);
    } else if (region.info.node) {
      onOpenFile(region.info.node);
    }
  };

  const formatPct = (bytes: number) =>
    totalViewBytes > 0 ? ((bytes / totalViewBytes) * 100).toFixed(1) : "0.0";

  const tooltipLeft = hovered
    ? Math.min(Math.max(8, hovered.x + 14), Math.max(8, box.width - 310))
    : 0;
  const tooltipTop = hovered
    ? hovered.y + 92 > box.height
      ? Math.max(8, hovered.y - 84)
      : hovered.y + 14
    : 0;

  return (
    <div
      className="fixed inset-0 z-40 flex flex-col overflow-hidden"
      style={{ backgroundColor: "#0C0E12" }}
      role="dialog"
      aria-modal="true"
      aria-label="Advanced Treemap"
    >
      {/* Top Floating Bar */}
      <div
        className="shrink-0 px-4 py-2.5 flex items-center gap-3 border-b"
        style={{
          backgroundColor: "#111318",
          borderColor: "rgba(255,255,255,0.08)",
        }}
      >
        <div className="flex-1 min-w-0 flex items-center gap-1 overflow-x-auto">
          {breadcrumbs.map((crumb, idx) => {
            const isLast = idx === breadcrumbs.length - 1;
            return (
              <div key={crumb.path} className="flex items-center gap-1 shrink-0">
                {idx > 0 && <ChevronRight size={13} className="text-slate-500" />}
                <button
                  type="button"
                  onClick={() => onNavigateDir(crumb.path)}
                  className="h-7 px-2.5 rounded-full text-xs font-mono font-medium cursor-pointer transition-colors"
                  style={{
                    backgroundColor: isLast
                      ? "rgba(171,199,255,0.22)"
                      : "rgba(255,255,255,0.08)",
                    color: isLast ? "#D7E2FF" : "#CBD5E1",
                  }}
                >
                  {crumb.label}
                </button>
              </div>
            );
          })}
        </div>

        <span className="hidden md:inline text-[11px] text-slate-400 tabular-nums shrink-0">
          {currentNode.file_count.toLocaleString()} files · {formatBytesIec(totalViewBytes)}
          {" · "}
          Double-click folder to zoom · Esc to exit
        </span>

        <button
          type="button"
          onClick={() => setLegendOpen((v) => !v)}
          className="h-8 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium shrink-0 cursor-pointer transition-colors"
          style={{
            backgroundColor: legendOpen
              ? "rgba(171,199,255,0.26)"
              : "rgba(255,255,255,0.09)",
            color: "#F8FAFC",
          }}
        >
          <Palette size={14} />
          <span>Legend</span>
        </button>

        <button
          type="button"
          onClick={onExit}
          className="h-8 px-3.5 rounded-full inline-flex items-center gap-1.5 text-xs font-semibold shrink-0 cursor-pointer transition-colors hover:brightness-110"
          style={{ backgroundColor: "rgba(255,255,255,0.16)", color: "#FFFFFF" }}
        >
          <X size={14} />
          <span>Exit</span>
        </button>
      </div>

      {/* Canvas Viewport */}
      <div ref={hostRef} className="relative flex-1 min-h-0 w-full overflow-hidden">
        <canvas
          ref={canvasRef}
          onMouseMove={handleMouseMove}
          onMouseLeave={() => setHovered(null)}
          onClick={handleClick}
          onDoubleClick={handleDoubleClick}
          className="block w-full h-full cursor-crosshair"
        />

        {/* Floating Hover Tooltip */}
        {hovered && (
          <div
            className="pointer-events-none absolute z-20 max-w-[300px] rounded-xl px-3 py-2 shadow-2xl border border-white/15 space-y-0.5"
            style={{
              left: tooltipLeft,
              top: tooltipTop,
              backgroundColor: "rgba(17,19,24,0.95)",
              backdropFilter: "blur(8px)",
            }}
          >
            <div className="flex items-center gap-2 min-w-0">
              <span
                className="w-2.5 h-2.5 shrink-0"
                style={{
                  backgroundColor: hovered.region.info.isUnaccountedGap
                    ? UNACCOUNTED_QUAD_COLOR
                    : DESKTOP_FILE_CLASS_PALETTE[hovered.region.info.classId].color,
                }}
              />
              <span className="text-xs font-semibold text-white truncate">
                {hovered.region.info.label}
              </span>
            </div>
            <div className="text-[10.5px] font-mono text-slate-400 truncate">
              {formatMiddleEllipsisPath(hovered.region.info.path, 42)}
            </div>
            <div className="text-[11px] text-slate-200 tabular-nums">
              {hovered.region.info.isUnaccountedGap
                ? `${formatBytesIec(hovered.region.info.bytes)} (${formatPct(hovered.region.info.bytes)}%) · Reserved / restricted`
                : `${DESKTOP_FILE_CLASS_PALETTE[hovered.region.info.classId].label} · ${formatBytesIec(hovered.region.info.bytes)} (${formatPct(hovered.region.info.bytes)}%)`}
            </div>
          </div>
        )}

        {/* Color Legend Popover */}
        {legendOpen && (
          <div
            className="absolute top-3 right-3 z-20 rounded-2xl p-3.5 space-y-1.5 shadow-2xl border border-white/15"
            style={{
              backgroundColor: "rgba(17,19,24,0.96)",
              backdropFilter: "blur(10px)",
            }}
          >
            {Object.values(DESKTOP_FILE_CLASS_PALETTE).map((meta) => (
              <div key={meta.id} className="flex items-center gap-2.5 text-xs text-slate-200">
                <span
                  className="w-3 h-3 shrink-0"
                  style={{ backgroundColor: meta.color }}
                />
                <span>{meta.label}</span>
              </div>
            ))}
            <div className="flex items-center gap-2.5 text-xs text-slate-300 pt-1.5 border-t border-white/10">
              <span
                className="w-3 h-3 shrink-0"
                style={{
                  backgroundImage:
                    "repeating-linear-gradient(-45deg, #2D313A, #2D313A 2px, #475569 2px, #475569 4px)",
                }}
              />
              <span>Unaccounted / System</span>
            </div>
          </div>
        )}

        {/* Compact Bottom Inspection Bar */}
        {selected && (
          <div
            className="absolute left-4 right-4 bottom-4 z-20 max-w-4xl mx-auto rounded-2xl px-4 py-2.5 shadow-2xl border border-white/15 flex items-center gap-3"
            style={{
              backgroundColor: "rgba(17,19,24,0.95)",
              backdropFilter: "blur(10px)",
            }}
          >
            <span
              className="w-3.5 h-3.5 shrink-0"
              style={{
                backgroundColor: selected.info.isUnaccountedGap
                  ? UNACCOUNTED_QUAD_COLOR
                  : DESKTOP_FILE_CLASS_PALETTE[selected.info.classId].color,
              }}
            />
            <div className="min-w-0 flex-1">
              <div className="text-xs font-semibold text-white truncate">
                {selected.info.label}
              </div>
              <div className="text-[11px] text-slate-300 font-mono truncate tabular-nums">
                {formatMiddleEllipsisPath(selected.info.path, 56)} ·{" "}
                {formatBytesIec(selected.info.bytes)} ({formatPct(selected.info.bytes)}%)
              </div>
            </div>

            {selected.info.parentDirNode &&
              selected.info.parentDirNode.path !== currentNode.path && (
                <button
                  type="button"
                  onClick={() => onNavigateDir(selected.info.parentDirNode!.path)}
                  className="h-8 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium shrink-0 cursor-pointer"
                  style={{ backgroundColor: "rgba(171,199,255,0.22)", color: "#D7E2FF" }}
                >
                  <ZoomIn size={13} />
                  <span>Zoom In</span>
                </button>
              )}

            {!selected.info.isUnaccountedGap && !selected.info.isOther && (
              <button
                type="button"
                onClick={() => onRevealPath(selected.info.path)}
                className="h-8 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium shrink-0 cursor-pointer"
                style={{ backgroundColor: "rgba(255,255,255,0.12)", color: "#FFFFFF" }}
              >
                <FolderOpen size={13} />
                <span>{platform === "windows" ? "Reveal in Explorer" : "Reveal in File Manager"}</span>
              </button>
            )}

            {selected.info.node && !selected.info.node.is_dir && (
              <button
                type="button"
                onClick={() => onOpenFile(selected.info.node!)}
                className="h-8 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium shrink-0 cursor-pointer"
                style={{ backgroundColor: "rgba(255,255,255,0.18)", color: "#FFFFFF" }}
              >
                <ExternalLink size={13} />
                <span>Open</span>
              </button>
            )}

            <button
              type="button"
              onClick={() => setSelected(null)}
              aria-label="Dismiss selection"
              className="w-7 h-7 rounded-full flex items-center justify-center shrink-0 cursor-pointer text-slate-300 hover:text-white"
              style={{ backgroundColor: "rgba(255,255,255,0.08)" }}
            >
              <X size={13} />
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
