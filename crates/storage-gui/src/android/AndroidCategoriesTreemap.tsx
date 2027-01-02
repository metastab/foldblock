import {
  AppWindow,
  Download,
  FileText,
  Film,
  Image as ImageIcon,
  Music,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { AndroidCategoryEntry, AndroidCategoryId } from "./androidCategories";
import { formatBytesDecimalOrIec } from "./androidHelpers";

interface LayoutRect {
  entry: AndroidCategoryEntry;
  x: number;
  y: number;
  w: number;
  h: number;
}

const MIN_TILE_WIDTH = 100;
const MIN_TILE_HEIGHT = 48;

function canFitCount(count: number, width: number, height: number): boolean {
  const cols = Math.floor(width / MIN_TILE_WIDTH);
  const rows = Math.floor(height / MIN_TILE_HEIGHT);
  return cols * rows >= count;
}

function minWidthForAxis(count: number, height: number): number {
  const maxRows = Math.max(1, Math.floor(height / MIN_TILE_HEIGHT));
  const colsNeeded = Math.ceil(count / maxRows);
  return colsNeeded * MIN_TILE_WIDTH;
}

function minHeightForAxis(count: number, width: number): number {
  const maxCols = Math.max(1, Math.floor(width / MIN_TILE_WIDTH));
  const rowsNeeded = Math.ceil(count / maxCols);
  return rowsNeeded * MIN_TILE_HEIGHT;
}

function partitionConstrained(
  group: AndroidCategoryEntry[],
  x: number,
  y: number,
  w: number,
  h: number,
  out: LayoutRect[],
): void {
  const n = group.length;
  if (n === 0) return;
  if (n === 1) {
    out.push({ entry: group[0], x, y, w, h });
    return;
  }

  const totalWeight = group.reduce((s, e) => s + Math.max(0.01, e.weight), 0);

  type Candidate = {
    splitIdx: number;
    verticalCut: boolean;
    firstSize: number;
    score: number;
  };

  let best: Candidate | null = null;

  for (let splitIdx = 1; splitIdx < n; splitIdx += 1) {
    const leftCount = splitIdx;
    const rightCount = n - splitIdx;
    const leftWeight = group
      .slice(0, splitIdx)
      .reduce((s, e) => s + Math.max(0.01, e.weight), 0);
    const idealRatio = leftWeight / totalWeight;

    // Option A: side-by-side (vertical cut)
    const minLeftW = minWidthForAxis(leftCount, h);
    const minRightW = minWidthForAxis(rightCount, h);
    if (minLeftW + minRightW <= w + 0.01) {
      const clampedW = Math.max(minLeftW, Math.min(w - minRightW, w * idealRatio));
      if (
        canFitCount(leftCount, clampedW, h) &&
        canFitCount(rightCount, w - clampedW, h)
      ) {
        const leftRatio = clampedW / w;
        const distortion = Math.abs(leftRatio - idealRatio);
        // Slightly prefer cutting the longer axis so tiles stay well-proportioned.
        const axisPenalty = w >= h ? 0 : 0.14;
        const singlePenalty =
          (leftCount === 1 && clampedW < 118 && h < 76) ||
          (rightCount === 1 && w - clampedW < 118 && h < 76)
            ? 0.25
            : 0;
        const score = distortion + axisPenalty + singlePenalty;
        if (!best || score < best.score) {
          best = { splitIdx, verticalCut: true, firstSize: clampedW, score };
        }
      }
    }

    // Option B: stacked (horizontal cut)
    const minTopH = minHeightForAxis(leftCount, w);
    const minBotH = minHeightForAxis(rightCount, w);
    if (minTopH + minBotH <= h + 0.01) {
      const clampedH = Math.max(minTopH, Math.min(h - minBotH, h * idealRatio));
      if (
        canFitCount(leftCount, w, clampedH) &&
        canFitCount(rightCount, w, h - clampedH)
      ) {
        const topRatio = clampedH / h;
        const distortion = Math.abs(topRatio - idealRatio);
        const axisPenalty = h > w ? 0 : 0.14;
        const singlePenalty =
          (leftCount === 1 && clampedH < 52) || (rightCount === 1 && h - clampedH < 52)
            ? 0.25
            : 0;
        const score = distortion + axisPenalty + singlePenalty;
        if (!best || score < best.score) {
          best = { splitIdx, verticalCut: false, firstSize: clampedH, score };
        }
      }
    }
  }

  if (!best) {
    // Graceful grid fallback when viewport cannot satisfy recursive split constraints.
    const cols = Math.max(1, Math.min(n, Math.floor(w / MIN_TILE_WIDTH) || 2));
    const rows = Math.ceil(n / cols);
    const cellW = w / cols;
    const cellH = h / rows;
    for (let i = 0; i < n; i += 1) {
      const col = i % cols;
      const row = Math.floor(i / cols);
      out.push({
        entry: group[i],
        x: x + col * cellW,
        y: y + row * cellH,
        w: cellW,
        h: cellH,
      });
    }
    return;
  }

  const first = group.slice(0, best.splitIdx);
  const second = group.slice(best.splitIdx);
  if (best.verticalCut) {
    partitionConstrained(first, x, y, best.firstSize, h, out);
    partitionConstrained(second, x + best.firstSize, y, w - best.firstSize, h, out);
  } else {
    partitionConstrained(first, x, y, w, best.firstSize, out);
    partitionConstrained(second, x, y + best.firstSize, w, h - best.firstSize, out);
  }
}

export function layoutCategoriesConstrained(
  entries: AndroidCategoryEntry[],
  width: number,
  height: number,
): LayoutRect[] {
  const sorted = [...entries]
    .filter((e) => e.weight > 0)
    .sort((a, b) => b.weight - a.weight);
  if (sorted.length === 0 || width < 40 || height < 40) return [];

  const out: LayoutRect[] = [];
  partitionConstrained(sorted, 0, 0, width, height, out);

  return out.map((r) => {
    const x1 = Math.max(0, Math.min(width, r.x));
    const y1 = Math.max(0, Math.min(height, r.y));
    const x2 = Math.max(x1, Math.min(width, r.x + r.w));
    const y2 = Math.max(y1, Math.min(height, r.y + r.h));
    return { entry: r.entry, x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
  });
}

function CategoryGlyph({ id, size }: { id: AndroidCategoryId; size: number }) {
  switch (id) {
    case "downloads":
      return <Download size={size} />;
    case "images":
      return <ImageIcon size={size} />;
    case "videos":
      return <Film size={size} />;
    case "audio":
      return <Music size={size} />;
    case "documents":
      return <FileText size={size} />;
    case "apps":
      return <AppWindow size={size} />;
  }
}

interface AndroidCategoriesTreemapProps {
  entries: AndroidCategoryEntry[];
  onSelectCategory: (id: AndroidCategoryId) => void;
}

export function AndroidCategoriesTreemap({
  entries,
  onSelectCategory,
}: AndroidCategoriesTreemapProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const [box, setBox] = useState({ width: 0, height: 0 });

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const sync = (w: number, h: number) => {
      const nw = Math.floor(w);
      const nh = Math.floor(h);
      if (nw > 20 && nh > 20) {
        setBox((prev) =>
          prev.width === nw && prev.height === nh ? prev : { width: nw, height: nh },
        );
      }
    };
    const ro = new ResizeObserver((list) => {
      for (const e of list) sync(e.contentRect.width, e.contentRect.height);
    });
    ro.observe(el);
    const r = el.getBoundingClientRect();
    sync(r.width, r.height);
    return () => ro.disconnect();
  }, []);

  const rects = useMemo(
    () => layoutCategoriesConstrained(entries, box.width, box.height),
    [box.height, box.width, entries],
  );

  return (
    <div
      ref={hostRef}
      className="relative w-full h-[256px] overflow-hidden"
      style={{ backgroundColor: "#0C0E12" }}
      aria-label="Storage categories treemap"
    >
      {rects.map(({ entry, x, y, w, h }) => {
        const sizeLabel =
          entry.realBytes !== null ? formatBytesDecimalOrIec(entry.realBytes) : "—";
        const isShortWideStrip = h < 76 && w >= 148;
        const isShortCompact = h < 76 && w < 148;
        const isNarrowBlock = !isShortWideStrip && !isShortCompact && w < 130;

        return (
          <button
            key={entry.id}
            type="button"
            onClick={() => onSelectCategory(entry.id)}
            className={`absolute text-left overflow-hidden cursor-pointer active:brightness-110 transition-all focus:outline-none ${
              isShortWideStrip
                ? "flex flex-row items-center justify-between gap-2"
                : isShortCompact
                  ? "flex flex-col justify-center gap-0.5"
                  : "flex flex-col justify-between"
            }`}
            style={{
              boxSizing: "border-box",
              left: `${x}px`,
              top: `${y}px`,
              width: `${w}px`,
              height: `${h}px`,
              padding: isShortWideStrip
                ? "6px 9px"
                : isShortCompact
                  ? "5px 7px"
                  : isNarrowBlock
                    ? "8px 8px"
                    : "10px 11px",
              borderRadius: "0px",
              backgroundColor: entry.color,
              border: "1.5px solid #0C0E12",
              color: "#FFFFFF",
            }}
          >
            {isShortWideStrip ? (
              <>
                <div className="flex items-center gap-1.5 min-w-0 shrink">
                  <span
                    className="inline-flex items-center justify-center shrink-0"
                    style={{
                      width: 22,
                      height: 22,
                      borderRadius: "0px",
                      backgroundColor: "rgba(0,0,0,0.24)",
                    }}
                  >
                    <CategoryGlyph id={entry.id} size={13} />
                  </span>
                  <span className="text-[11px] font-semibold leading-none whitespace-nowrap">
                    {entry.label}
                  </span>
                </div>
                <span className="text-[11px] font-bold tabular-nums leading-none whitespace-nowrap shrink-0">
                  {sizeLabel}
                </span>
              </>
            ) : isShortCompact ? (
              <>
                <div className="flex items-center gap-1 min-w-0">
                  <CategoryGlyph id={entry.id} size={11} />
                  <span className="text-[10.5px] font-semibold leading-[1.15] whitespace-nowrap">
                    {entry.label}
                  </span>
                </div>
                <div className="text-[11px] font-bold tabular-nums leading-[1.15] whitespace-nowrap">
                  {sizeLabel}
                </div>
              </>
            ) : isNarrowBlock ? (
              <>
                <span
                  className="inline-flex items-center justify-center shrink-0"
                  style={{
                    width: 24,
                    height: 24,
                    borderRadius: "0px",
                    backgroundColor: "rgba(0,0,0,0.24)",
                  }}
                >
                  <CategoryGlyph id={entry.id} size={14} />
                </span>
                <div className="min-w-0 space-y-0.5">
                  <div className="text-[11px] font-semibold leading-[1.15] whitespace-nowrap">
                    {entry.label}
                  </div>
                  <div className="text-[11.5px] font-bold tabular-nums leading-[1.15] whitespace-nowrap">
                    {sizeLabel}
                  </div>
                </div>
              </>
            ) : (
              <>
                <div className="flex items-center justify-between gap-1 min-w-0">
                  <span
                    className="inline-flex items-center justify-center shrink-0"
                    style={{
                      width: 26,
                      height: 26,
                      borderRadius: "0px",
                      backgroundColor: "rgba(0,0,0,0.24)",
                    }}
                  >
                    <CategoryGlyph id={entry.id} size={15} />
                  </span>
                </div>
                <div className="min-w-0 space-y-0.5">
                  <div className="text-[12.5px] font-semibold leading-tight whitespace-nowrap">
                    {entry.label}
                  </div>
                  <div className="text-[13px] font-bold tabular-nums leading-tight whitespace-nowrap">
                    {sizeLabel}
                  </div>
                  {entry.subtitle && (
                    <div
                      className="text-[10px] leading-tight whitespace-nowrap"
                      style={{ color: "rgba(255,255,255,0.84)" }}
                    >
                      {entry.subtitle}
                    </div>
                  )}
                </div>
              </>
            )}
          </button>
        );
      })}
    </div>
  );
}
