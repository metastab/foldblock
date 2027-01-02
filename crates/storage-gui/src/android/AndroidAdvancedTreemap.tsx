import { ChevronRight, Palette, X, ZoomIn, ExternalLink } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { FsNode } from "../api/types";
import {
  classifyFileClass,
  FILE_CLASS_PALETTE,
  type FileClassId,
  RESTRICTED_QUAD_COLOR,
} from "./androidFileTypes";
import {
  buildAndroidBreadcrumbs,
  formatBytesDecimalOrIec,
  nodeIsRestricted,
} from "./androidHelpers";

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
  bytes: number;
  classId: FileClassId;
  isOther?: boolean;
  isRestrictedGap?: boolean;
  parentDirNode?: FsNode | null;
}

interface HitRegion {
  x: number;
  y: number;
  w: number;
  h: number;
  info: LeafFileInfo;
}

function collectDescendantFiles(folder: FsNode, skippedSet: Set<string>, cap = 350): FsNode[] {
  const files: FsNode[] = [];
  const stack: FsNode[] = [...folder.children];
  while (stack.length > 0 && files.length < cap) {
    const n = stack.pop()!;
    if (nodeIsRestricted(n, skippedSet)) continue;
    if (n.is_dir) {
      for (const ch of n.children) {
        stack.push(ch);
      }
    } else if (n.allocated_bytes > 0) {
      files.push(n);
    }
  }
  return files;
}

interface AndroidAdvancedTreemapProps {
  rootPath: string;
  currentNode: FsNode;
  skippedSet: Set<string>;
  partitionGapBytes: number;
  isAtRoot: boolean;
  onNavigateDir: (path: string) => void;
  onOpenFile: (node: FsNode) => void;
  onExit: () => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

export function AndroidAdvancedTreemap({
  rootPath,
  currentNode,
  skippedSet,
  partitionGapBytes,
  isAtRoot,
  onNavigateDir,
  onOpenFile,
  onExit,
  onRegisterBackHandler,
}: AndroidAdvancedTreemapProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const hostRef = useRef<HTMLDivElement | null>(null);
  const hitsRef = useRef<HitRegion[]>([]);
  const [box, setBox] = useState({ width: 0, height: 0 });
  const [legendOpen, setLegendOpen] = useState(false);
  const [selected, setSelected] = useState<HitRegion | null>(null);

  const breadcrumbs = useMemo(
    () => buildAndroidBreadcrumbs(rootPath, currentNode.path),
    [currentNode.path, rootPath],
  );

  // Clear selection whenever user zooms to a different folder.
  useEffect(() => {
    setSelected(null);
  }, [currentNode.path]);

  // Android hardware back button: dismiss legend/selection -> step up folder -> exit fullscreen.
  useEffect(() => {
    if (!onRegisterBackHandler) return;
    onRegisterBackHandler(() => {
      if (legendOpen) {
        setLegendOpen(false);
        return true;
      }
      if (selected) {
        setSelected(null);
        return true;
      }
      if (breadcrumbs.length > 1) {
        onNavigateDir(breadcrumbs[breadcrumbs.length - 2].path);
        return true;
      }
      onExit();
      return true;
    });
    return () => onRegisterBackHandler(null);
  }, [breadcrumbs, legendOpen, onExit, onNavigateDir, onRegisterBackHandler, selected]);

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const sync = (w: number, h: number) => {
      const nw = Math.floor(w);
      const nh = Math.floor(h);
      if (nw > 20 && nh > 20) {
        setBox((prev) => (prev.width === nw && prev.height === nh ? prev : { width: nw, height: nh }));
      }
    };
    const ro = new ResizeObserver(() => {
      sync(el.clientWidth, el.clientHeight);
    });
    ro.observe(el);
    sync(el.clientWidth, el.clientHeight);
    return () => ro.disconnect();
  }, []);

  const totalViewBytes = useMemo(() => {
    const childSum = currentNode.children
      .filter((c) => !nodeIsRestricted(c, skippedSet) && c.allocated_bytes > 0)
      .reduce((s, c) => s + c.allocated_bytes, 0);
    return childSum + (isAtRoot && partitionGapBytes > 0 ? partitionGapBytes : 0);
  }, [currentNode.children, isAtRoot, partitionGapBytes, skippedSet]);

  const draw = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas || box.width < 20 || box.height < 20) return;
    const dpr = Math.min(3, window.devicePixelRatio || 1);
    canvas.width = Math.round(box.width * dpr);
    canvas.height = Math.round(box.height * dpr);
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = "#0C0E12";
    ctx.fillRect(0, 0, box.width, box.height);

    // Prepare diagonal hatch pattern for the honest `Apps / System / Restricted` quad.
    const hatchCanvas = document.createElement("canvas");
    hatchCanvas.width = 10;
    hatchCanvas.height = 10;
    const hctx = hatchCanvas.getContext("2d");
    if (hctx) {
      hctx.fillStyle = RESTRICTED_QUAD_COLOR;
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
      .filter((c) => !nodeIsRestricted(c, skippedSet) && c.allocated_bytes > 0)
      .sort((a, b) => b.allocated_bytes - a.allocated_bytes);

    let otherBytes = 0;
    let otherCount = 0;
    const minTopBytes = totalViewBytes * 0.008;

    for (const child of validChildren) {
      if (child.allocated_bytes >= minTopBytes || topEntries.length < 16) {
        topEntries.push({
          value: child.allocated_bytes,
          data: {
            kind: child.is_dir ? "dir" : "file",
            node: child,
            label: child.name,
            bytes: child.allocated_bytes,
          },
        });
      } else {
        otherBytes += child.allocated_bytes;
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

    if (isAtRoot && partitionGapBytes > 0) {
      topEntries.push({
        value: partitionGapBytes,
        data: {
          kind: "gap",
          node: null,
          label: "Apps / System / Restricted",
          bytes: partitionGapBytes,
        },
      });
    }

    const hits: HitRegion[] = [];
    const topRects = squarify(topEntries, 2, 2, box.width - 4, box.height - 4);

    for (const tr of topRects) {
      const { kind, node, label, bytes } = tr.data;

      if (kind === "gap") {
        ctx.fillStyle = hatchPattern ?? RESTRICTED_QUAD_COLOR;
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);
        ctx.strokeStyle = "rgba(148,163,184,0.45)";
        ctx.lineWidth = 1.5;
        ctx.strokeRect(tr.x + 0.75, tr.y + 0.75, Math.max(0, tr.w - 1.5), Math.max(0, tr.h - 1.5));

        if (tr.w >= 76 && tr.h >= 38) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 4, tr.y + 4, tr.w - 8, tr.h - 8);
          ctx.clip();
          ctx.fillStyle = "#E2E8F0";
          ctx.font = "600 11px system-ui, -apple-system, sans-serif";
          ctx.fillText("Apps / System", tr.x + 6, tr.y + 16);
          ctx.fillStyle = "rgba(226,232,240,0.75)";
          ctx.font = "500 10px system-ui, -apple-system, sans-serif";
          ctx.fillText(`~${formatBytesDecimalOrIec(bytes)}`, tr.x + 6, tr.y + 30);
          ctx.restore();
        }
        hits.push({
          x: tr.x,
          y: tr.y,
          w: tr.w,
          h: tr.h,
          info: {
            node: null,
            label: "Apps / System / Restricted",
            bytes,
            classId: "other",
            isRestrictedGap: true,
          },
        });
        continue;
      }

      if (kind === "other") {
        ctx.fillStyle = FILE_CLASS_PALETTE.other.color;
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);
        ctx.strokeStyle = "#0C0E12";
        ctx.lineWidth = 1;
        ctx.strokeRect(tr.x + 0.5, tr.y + 0.5, Math.max(0, tr.w - 1), Math.max(0, tr.h - 1));
        if (tr.w >= 58 && tr.h >= 24) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 3, tr.y + 2, tr.w - 6, tr.h - 4);
          ctx.clip();
          ctx.fillStyle = "#F1F5F9";
          ctx.font = "600 10px system-ui, -apple-system, sans-serif";
          ctx.fillText(label, tr.x + 4, tr.y + 14);
          ctx.restore();
        }
        hits.push({
          x: tr.x,
          y: tr.y,
          w: tr.w,
          h: tr.h,
          info: { node: null, label, bytes, classId: "other", isOther: true },
        });
        continue;
      }

      if (kind === "file" && node) {
        const cls = classifyFileClass(node.name, node.extension);
        ctx.fillStyle = FILE_CLASS_PALETTE[cls].color;
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);
        ctx.strokeStyle = "#0C0E12";
        ctx.lineWidth = 1;
        ctx.strokeRect(tr.x + 0.5, tr.y + 0.5, Math.max(0, tr.w - 1), Math.max(0, tr.h - 1));

        if (tr.w >= 64 && tr.h >= 28) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 3, tr.y + 2, tr.w - 6, tr.h - 4);
          ctx.clip();
          ctx.fillStyle = "#FFFFFF";
          ctx.font = "600 10px system-ui, -apple-system, sans-serif";
          ctx.fillText(node.name, tr.x + 4, tr.y + 13);
          if (tr.h >= 40) {
            ctx.fillStyle = "rgba(255,255,255,0.85)";
            ctx.font = "500 9.5px system-ui, -apple-system, sans-serif";
            ctx.fillText(formatBytesDecimalOrIec(node.allocated_bytes), tr.x + 4, tr.y + 25);
          }
          ctx.restore();
        }
        hits.push({
          x: tr.x,
          y: tr.y,
          w: tr.w,
          h: tr.h,
          info: { node, label: node.name, bytes: node.allocated_bytes, classId: cls },
        });
        continue;
      }

      // Nested folder quad: draw crisp outer frame + inner file quads colored by class.
      if (kind === "dir" && node) {
        const showHeader = tr.w >= 54 && tr.h >= 38;
        const headerH = showHeader ? 16 : 0;
        const pad = 2;
        const ix = tr.x + pad;
        const iy = tr.y + pad + headerH;
        const iw = Math.max(0, tr.w - pad * 2);
        const ih = Math.max(0, tr.h - pad * 2 - headerH);

        ctx.fillStyle = "#181B22";
        ctx.fillRect(tr.x, tr.y, tr.w, tr.h);

        if (iw >= 4 && ih >= 4) {
          const allFiles = collectDescendantFiles(node, skippedSet, 350).sort(
            (a, b) => b.allocated_bytes - a.allocated_bytes,
          );
          const innerTotalBytes = allFiles.reduce((s, f) => s + f.allocated_bytes, 0);
          const innerArea = iw * ih;
          const minLeafBytes =
            innerArea > 0 ? Math.max(1, (innerTotalBytes * 16) / innerArea) : Number.MAX_SAFE_INTEGER;

          const leafEntries: SquarifiedEntry<LeafFileInfo>[] = [];
          let remBytes = 0;
          let remCount = 0;
          const maxLeaves = Math.min(120, Math.max(8, Math.floor(innerArea / 40)));

          for (const f of allFiles) {
            if (leafEntries.length < maxLeaves && f.allocated_bytes >= minLeafBytes) {
              leafEntries.push({
                value: f.allocated_bytes,
                data: {
                  node: f,
                  label: f.name,
                  bytes: f.allocated_bytes,
                  classId: classifyFileClass(f.name, f.extension),
                  parentDirNode: node,
                },
              });
            } else {
              remBytes += f.allocated_bytes;
              remCount += 1;
            }
          }

          if (remCount > 0 && remBytes > 0) {
            leafEntries.push({
              value: remBytes,
              data: {
                node: null,
                label: `Other (${remCount} files)`,
                bytes: remBytes,
                classId: "other",
                isOther: true,
                parentDirNode: node,
              },
            });
          }

          if (leafEntries.length === 0) {
            // Fallback solid block if folder has bytes accounted outside the cap.
            ctx.fillStyle = FILE_CLASS_PALETTE.other.color;
            ctx.fillRect(ix, iy, iw, ih);
            hits.push({
              x: tr.x,
              y: tr.y,
              w: tr.w,
              h: tr.h,
              info: { node, label: node.name, bytes, classId: "other", parentDirNode: node },
            });
          } else {
            const leafRects = squarify(leafEntries, ix, iy, iw, ih);
            for (const lr of leafRects) {
              ctx.fillStyle = FILE_CLASS_PALETTE[lr.data.classId].color;
              ctx.fillRect(lr.x, lr.y, lr.w, lr.h);
              if (lr.w >= 4 && lr.h >= 4) {
                ctx.strokeStyle = "rgba(12,14,18,0.85)";
                ctx.lineWidth = 0.75;
                ctx.strokeRect(
                  lr.x + 0.375,
                  lr.y + 0.375,
                  Math.max(0, lr.w - 0.75),
                  Math.max(0, lr.h - 0.75),
                );
              }
              hits.push({ x: lr.x, y: lr.y, w: lr.w, h: lr.h, info: lr.data });
            }
            // Register header area so tapping the folder title selects/zooms the folder.
            if (showHeader) {
              hits.push({
                x: tr.x,
                y: tr.y,
                w: tr.w,
                h: headerH + pad,
                info: { node, label: node.name, bytes, classId: "other", parentDirNode: node },
              });
            }
          }
        } else {
          ctx.fillStyle = FILE_CLASS_PALETTE.other.color;
          ctx.fillRect(tr.x + 1, tr.y + 1, Math.max(0, tr.w - 2), Math.max(0, tr.h - 2));
          hits.push({
            x: tr.x,
            y: tr.y,
            w: tr.w,
            h: tr.h,
            info: { node, label: node.name, bytes, classId: "other", parentDirNode: node },
          });
        }

        // Crisp high-contrast outer folder border.
        ctx.strokeStyle = "rgba(255,255,255,0.52)";
        ctx.lineWidth = 1.5;
        ctx.strokeRect(tr.x + 0.75, tr.y + 0.75, Math.max(0, tr.w - 1.5), Math.max(0, tr.h - 1.5));

        if (showHeader) {
          ctx.save();
          ctx.beginPath();
          ctx.rect(tr.x + 3, tr.y + 1, tr.w - 6, headerH);
          ctx.clip();
          ctx.fillStyle = "#F8FAFC";
          ctx.font = "700 10px system-ui, -apple-system, sans-serif";
          const txt =
            tr.w >= 115 ? `${label} · ${formatBytesDecimalOrIec(bytes)}` : label;
          ctx.fillText(txt, tr.x + 4, tr.y + 12);
          ctx.restore();
        }
      }
    }

    // Highlight selected quad with sharp white outline.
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

    hitsRef.current = hits;
  }, [box.height, box.width, currentNode.children, isAtRoot, partitionGapBytes, selected, skippedSet, totalViewBytes]);

  useEffect(() => {
    draw();
  }, [draw]);

  const handleCanvasClick = (ev: React.MouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const px = ev.clientX - rect.left;
    const py = ev.clientY - rect.top;
    // Search in reverse so nested leaf / header regions win over outer fallback bounds.
    const hits = hitsRef.current;
    for (let i = hits.length - 1; i >= 0; i -= 1) {
      const h = hits[i];
      if (px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h) {
        setSelected(h);
        return;
      }
    }
    setSelected(null);
  };

  const selectedPct =
    selected && totalViewBytes > 0
      ? ((selected.info.bytes / totalViewBytes) * 100).toFixed(1)
      : "0.0";

  if (typeof document === "undefined") return null;

  return createPortal(
    <div
      data-swipe-block="true"
      data-android-overlay="true"
      className="flex flex-col overflow-hidden"
      style={{
        position: "fixed",
        inset: 0,
        width: "100vw",
        height: "100dvh",
        zIndex: 60,
        backgroundColor: "#0C0E12",
        paddingTop: "max(0.5rem, env(safe-area-inset-top))",
        paddingBottom: "max(0.5rem, env(safe-area-inset-bottom))",
      }}
    >
      {/* Compact Floating Top Bar */}
      <div className="shrink-0 px-3 pb-2 flex items-center gap-2">
        <div className="flex-1 min-w-0 flex items-center gap-1 overflow-x-auto no-scrollbar">
          {breadcrumbs.map((crumb, idx) => {
            const isLast = idx === breadcrumbs.length - 1;
            return (
              <div key={crumb.path} className="flex items-center gap-0.5 shrink-0">
                {idx > 0 && <ChevronRight size={12} className="text-slate-400" />}
                <button
                  type="button"
                  onClick={() => onNavigateDir(crumb.path)}
                  className="h-7 px-2.5 rounded-full text-[11px] font-medium cursor-pointer"
                  style={{
                    backgroundColor: isLast ? "rgba(171,199,255,0.22)" : "rgba(255,255,255,0.08)",
                    color: isLast ? "#D7E2FF" : "#CBD5E1",
                  }}
                >
                  {crumb.label}
                </button>
              </div>
            );
          })}
        </div>

        <button
          type="button"
          onClick={() => setLegendOpen((v) => !v)}
          aria-label="Toggle color legend"
          className="h-8 w-8 rounded-full flex items-center justify-center shrink-0 cursor-pointer"
          style={{
            backgroundColor: legendOpen ? "rgba(171,199,255,0.28)" : "rgba(255,255,255,0.10)",
            color: "#F8FAFC",
          }}
        >
          <Palette size={15} />
        </button>

        <button
          type="button"
          onClick={onExit}
          className="h-8 px-3 rounded-full inline-flex items-center gap-1 text-xs font-semibold shrink-0 cursor-pointer active:scale-95 transition-transform"
          style={{ backgroundColor: "rgba(255,255,255,0.14)", color: "#FFFFFF" }}
        >
          <X size={14} />
          <span>Exit</span>
        </button>
      </div>

      {/* Canvas Viewport */}
      <div ref={hostRef} className="relative flex-1 min-h-0 w-full overflow-hidden">
        <canvas
          ref={canvasRef}
          onClick={handleCanvasClick}
          className="block w-full h-full touch-manipulation"
        />

        {/* Color Legend Popover */}
        {legendOpen && (
          <div
            className="absolute top-2 right-2 z-10 rounded-2xl p-3 space-y-1.5 shadow-2xl border border-white/15"
            style={{ backgroundColor: "rgba(17,19,24,0.95)", backdropFilter: "blur(8px)" }}
          >
            {Object.values(FILE_CLASS_PALETTE).map((meta) => (
              <div key={meta.id} className="flex items-center gap-2 text-[11px] text-slate-200">
                <span
                  className="w-3 h-3 rounded-[2px] shrink-0"
                  style={{ backgroundColor: meta.color }}
                />
                <span>{meta.label}</span>
              </div>
            ))}
            <div className="flex items-center gap-2 text-[11px] text-slate-300 pt-1 border-t border-white/10">
              <span
                className="w-3 h-3 rounded-[2px] shrink-0"
                style={{
                  backgroundImage:
                    "repeating-linear-gradient(-45deg, #2D313A, #2D313A 2px, #475569 2px, #475569 4px)",
                }}
              />
              <span>Apps / System</span>
            </div>
          </div>
        )}

        {/* Compact Floating Bottom Inspection Pill */}
        {selected && (
          <div
            className="absolute left-3 right-3 bottom-3 z-10 rounded-2xl px-3.5 py-2.5 shadow-2xl border border-white/15 flex items-center gap-2.5"
            style={{ backgroundColor: "rgba(17,19,24,0.94)", backdropFilter: "blur(10px)" }}
          >
            <span
              className="w-3.5 h-3.5 rounded-[2px] shrink-0"
              style={{
                backgroundColor: selected.info.isRestrictedGap
                  ? RESTRICTED_QUAD_COLOR
                  : FILE_CLASS_PALETTE[selected.info.classId].color,
              }}
            />
            <div className="min-w-0 flex-1">
              <div className="text-xs font-semibold text-white truncate">{selected.info.label}</div>
              <div className="text-[10.5px] text-slate-300 tabular-nums truncate">
                {selected.info.isRestrictedGap
                  ? `~${formatBytesDecimalOrIec(selected.info.bytes)} (${selectedPct}%) · Requires root`
                  : `${FILE_CLASS_PALETTE[selected.info.classId].label} · ${formatBytesDecimalOrIec(selected.info.bytes)} (${selectedPct}%)`}
              </div>
            </div>

            {selected.info.parentDirNode &&
              selected.info.parentDirNode.path !== currentNode.path && (
                <button
                  type="button"
                  onClick={() => onNavigateDir(selected.info.parentDirNode!.path)}
                  className="h-8 px-2.5 rounded-full inline-flex items-center gap-1 text-[11px] font-medium shrink-0 cursor-pointer"
                  style={{ backgroundColor: "rgba(171,199,255,0.22)", color: "#D7E2FF" }}
                >
                  <ZoomIn size={12} />
                  <span>Zoom</span>
                </button>
              )}

            {selected.info.node && !selected.info.node.is_dir && (
              <button
                type="button"
                onClick={() => onOpenFile(selected.info.node!)}
                className="h-8 px-2.5 rounded-full inline-flex items-center gap-1 text-[11px] font-medium shrink-0 cursor-pointer"
                style={{ backgroundColor: "rgba(255,255,255,0.14)", color: "#FFFFFF" }}
              >
                <ExternalLink size={12} />
                <span>Open</span>
              </button>
            )}

            <button
              type="button"
              onClick={() => setSelected(null)}
              aria-label="Dismiss selection"
              className="w-7 h-7 rounded-full flex items-center justify-center shrink-0 cursor-pointer text-slate-300"
              style={{ backgroundColor: "rgba(255,255,255,0.08)" }}
            >
              <X size={13} />
            </button>
          </div>
        )}
      </div>
    </div>,
    document.body,
  );
}
