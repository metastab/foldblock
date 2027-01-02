import {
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
const CATEGORY_ICON_SIZE = 18;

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
        const axisPenalty = w >= h ? 0 : 0.14;
        const score = distortion + axisPenalty;
        if (!best || score < best.score) {
          best = { splitIdx, verticalCut: true, firstSize: clampedW, score };
        }
      }
    }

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
        const score = distortion + axisPenalty;
        if (!best || score < best.score) {
          best = { splitIdx, verticalCut: false, firstSize: clampedH, score };
        }
      }
    }
  }

  if (!best) {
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

/** Clean Android robot head silhouette (transparent eye cutouts via even-odd fill). */
function AndroidBotIcon({ size }: { size: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
    >
      <path
        fillRule="evenodd"
        clipRule="evenodd"
        d="M17.523 15.3414C16.971 15.3414 16.523 14.8934 16.523 14.3414C16.523 13.7894 16.971 13.3414 17.523 13.3414C18.075 13.3414 18.523 13.7894 18.523 14.3414C18.523 14.8934 18.075 15.3414 17.523 15.3414ZM6.477 15.3414C5.925 15.3414 5.477 14.8934 5.477 14.3414C5.477 13.7894 5.925 13.3414 6.477 13.3414C7.029 13.3414 7.477 13.7894 7.477 14.3414C7.477 14.8934 7.029 15.3414 6.477 15.3414ZM17.882 9.2574L19.914 5.7364C20.068 5.4704 19.977 5.1304 19.711 4.9764C19.445 4.8224 19.105 4.9134 18.951 5.1794L16.893 8.7444C15.425 8.0744 13.764 7.6944 12 7.6944C10.236 7.6944 8.575 8.0744 7.107 8.7444L5.049 5.1794C4.895 4.9134 4.555 4.8224 4.289 4.9764C4.023 5.1304 3.932 5.4704 4.086 5.7364L6.118 9.2574C2.634 11.1504 0.25 14.6634 0 18.7864H24C23.75 14.6634 21.366 11.1504 17.882 9.2574Z"
      />
    </svg>
  );
}

function CategoryGlyph({ id, size }: { id: AndroidCategoryId; size: number }) {
  switch (id) {
    case "downloads":
      return <Download size={size} strokeWidth={2.2} />;
    case "images":
      return <ImageIcon size={size} strokeWidth={2.1} />;
    case "videos":
      return <Film size={size} strokeWidth={2.1} />;
    case "audio":
      return <Music size={size} strokeWidth={2.2} />;
    case "documents":
      return <FileText size={size} strokeWidth={2.1} />;
    case "apps":
      return <AndroidBotIcon size={size} />;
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
        const accessibleLabel = `${entry.label}: ${sizeLabel}`;

        return (
          <button
            key={entry.id}
            type="button"
            onClick={() => onSelectCategory(entry.id)}
            aria-label={accessibleLabel}
            title={accessibleLabel}
            className="absolute overflow-hidden cursor-pointer active:brightness-110 transition-all focus:outline-none"
            style={{
              boxSizing: "border-box",
              left: `${x}px`,
              top: `${y}px`,
              width: `${w}px`,
              height: `${h}px`,
              padding: "4px",
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              justifyContent: "center",
              gap: "4px",
              borderRadius: "0px",
              backgroundColor: entry.color,
              border: "1.5px solid #0C0E12",
              color: "#FFFFFF",
            }}
          >
            <span className="inline-flex items-center justify-center shrink-0">
              <CategoryGlyph id={entry.id} size={CATEGORY_ICON_SIZE} />
            </span>
            <span className="text-[11.5px] font-bold tabular-nums leading-none whitespace-nowrap">
              {sizeLabel}
            </span>
          </button>
        );
      })}
    </div>
  );
}
