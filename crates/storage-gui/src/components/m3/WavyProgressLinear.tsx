import { useEffect, useRef, useState } from "react";
import { useEffectiveReducedMotion } from "../../theme/m3Theme";

interface WavyProgressLinearProps {
  value: number;
  indeterminate?: boolean;
  animated?: boolean;
  height?: number;
  color?: string;
  trackColor?: string;
  className?: string;
}

function buildSineWavePath(
  startX: number,
  endX: number,
  midY: number,
  amplitude: number,
  phase: number,
  wavelength: number,
): string {
  if (endX <= startX + 1) {
    return "";
  }
  const step = 3;
  const parts: string[] = [];
  for (let x = startX; x <= endX; x += step) {
    const y =
      amplitude > 0.01
        ? midY + amplitude * Math.sin(((x - startX) / wavelength) * Math.PI * 2 - phase)
        : midY;
    parts.push(`${parts.length === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(2)}`);
  }
  const finalY =
    amplitude > 0.01
      ? midY + amplitude * Math.sin(((endX - startX) / wavelength) * Math.PI * 2 - phase)
      : midY;
  parts.push(`L${endX.toFixed(1)},${finalY.toFixed(2)}`);
  return parts.join(" ");
}

/**
 * M3 Expressive wavy linear indicator: sine-wave active segment, 4px gap,
 * flat rounded remaining track, and trailing stop dot.
 * Supports `animated={false}` for static dashboard gauges that retain the wavy shape.
 */
export function WavyProgressLinear({
  value,
  indeterminate = false,
  animated = true,
  height = 14,
  color = "var(--md-sys-color-primary)",
  trackColor = "var(--md-sys-color-surface-container-highest)",
  className = "",
}: WavyProgressLinearProps) {
  const reducedMotion = useEffectiveReducedMotion();
  const containerRef = useRef<HTMLDivElement>(null);
  const activePathRef = useRef<SVGPathElement>(null);
  const trackLineRef = useRef<SVGLineElement>(null);
  const [width, setWidth] = useState(240);

  const clamped = Math.max(0, Math.min(100, Number.isFinite(value) ? value : 0));

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        if (entry.contentRect.width > 16) {
          setWidth(Math.round(entry.contentRect.width));
        }
      }
    });
    ro.observe(el);
    setWidth(Math.max(60, Math.round(el.getBoundingClientRect().width || 240)));
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const midY = height / 2;
    const padX = 4;
    const usableEnd = Math.max(padX + 10, width - 8);
    const span = usableEnd - padX;
    // Keep the wavy geometry when animated=false; only flatten under OS/explicit reducedMotion.
    const amplitude = reducedMotion ? 0 : Math.min(3.2, height * 0.24);
    const wavelength = 24;
    const shouldAnimate = animated && !reducedMotion && (indeterminate || clamped > 0.5);

    const updateFrame = (nowMs: number) => {
      const activePath = activePathRef.current;
      const trackLine = trackLineRef.current;
      if (!activePath || !trackLine) return;

      const phase = shouldAnimate ? (nowMs / 1000) * 5.2 : 0;

      if (indeterminate) {
        if (reducedMotion || !animated) {
          activePath.setAttribute(
            "d",
            buildSineWavePath(padX, padX + span * 0.45, midY, amplitude, 0, wavelength),
          );
          trackLine.setAttribute("x1", String(padX));
          trackLine.setAttribute("x2", String(usableEnd));
          trackLine.setAttribute("opacity", "1");
        } else {
          const cycle = (nowMs % 1500) / 1500;
          const segWidth = span * 0.34;
          const start = padX + cycle * (span + segWidth) - segWidth;
          const segStart = Math.max(padX, start);
          const segEnd = Math.min(usableEnd, start + segWidth);
          activePath.setAttribute(
            "d",
            buildSineWavePath(segStart, segEnd, midY, amplitude, phase, wavelength),
          );
          trackLine.setAttribute("x1", String(padX));
          trackLine.setAttribute("x2", String(usableEnd));
          trackLine.setAttribute("opacity", "1");
        }
        return;
      }

      const activeEnd = padX + (clamped / 100) * span;
      if (clamped <= 0.5) {
        activePath.setAttribute("d", "");
      } else {
        activePath.setAttribute(
          "d",
          buildSineWavePath(padX, activeEnd, midY, amplitude, phase, wavelength),
        );
      }

      const gap = clamped > 0.5 ? 5 : 0;
      const trackStart = activeEnd + gap;
      if (trackStart < usableEnd - 1) {
        trackLine.setAttribute("x1", trackStart.toFixed(1));
        trackLine.setAttribute("x2", usableEnd.toFixed(1));
        trackLine.setAttribute("opacity", "1");
      } else {
        trackLine.setAttribute("opacity", "0");
      }
    };

    if (!shouldAnimate) {
      updateFrame(0);
      return;
    }

    let rafId = 0;
    const tick = (now: number) => {
      updateFrame(now);
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [animated, clamped, height, indeterminate, reducedMotion, width]);

  const midY = height / 2;

  return (
    <div ref={containerRef} className={`w-full overflow-hidden ${className}`}>
      <svg
        width="100%"
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        className="block"
      >
        <line
          ref={trackLineRef}
          x1={4}
          y1={midY}
          x2={Math.max(12, width - 8)}
          y2={midY}
          stroke={trackColor}
          strokeWidth={4}
          strokeLinecap="round"
        />
        <path
          ref={activePathRef}
          fill="none"
          stroke={color}
          strokeWidth={4}
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <circle cx={Math.max(6, width - 3.5)} cy={midY} r={2.2} fill={color} opacity={0.85} />
      </svg>
    </div>
  );
}
