import { useEffect, useId, useRef } from "react";
import type { HealthSeverity } from "../../api/types";
import { useEffectiveReducedMotion } from "../../theme/m3Theme";

interface WavyProgressCircularProps {
  value: number;
  size?: number;
  strokeWidth?: number;
  severity?: HealthSeverity;
  showWave?: boolean;
  label?: string;
  className?: string;
}

function severityColor(severity: HealthSeverity): string {
  switch (severity) {
    case "critical":
      return "var(--md-sys-color-error)";
    case "warning":
      return "var(--md-sys-color-warning)";
    case "busy":
      return "var(--md-sys-color-tertiary)";
    case "ok":
    default:
      return "var(--md-sys-color-primary)";
  }
}

function polarArc(
  cx: number,
  cy: number,
  r: number,
  startDeg: number,
  endDeg: number,
): string {
  const rad = (deg: number) => (deg * Math.PI) / 180;
  const x1 = cx + r * Math.cos(rad(startDeg));
  const y1 = cy + r * Math.sin(rad(startDeg));
  const x2 = cx + r * Math.cos(rad(endDeg));
  const y2 = cy + r * Math.sin(rad(endDeg));
  const large = endDeg - startDeg > 180 ? 1 : 0;
  return `M${x1.toFixed(2)},${y1.toFixed(2)} A${r.toFixed(2)},${r.toFixed(2)} 0 ${large} 1 ${x2.toFixed(2)},${y2.toFixed(2)}`;
}

/**
 * M3 Expressive circular wavy gauge with radial oscillation and severity tone shifting.
 */
export function WavyProgressCircular({
  value,
  size = 86,
  strokeWidth = 5,
  severity = "ok",
  showWave = true,
  label,
  className = "",
}: WavyProgressCircularProps) {
  const reducedMotion = useEffectiveReducedMotion();
  const activePathRef = useRef<SVGPathElement>(null);
  const clipId = useId();

  const clamped = Math.max(0, Math.min(100, Number.isFinite(value) ? value : 0));
  const strokeColor = severityColor(severity);
  const cx = size / 2;
  const cy = size / 2;
  const radius = Math.max(12, size / 2 - strokeWidth - 3.5);
  const startDeg = -90;
  const sweepDeg = (clamped / 100) * 360;
  const endDeg = startDeg + sweepDeg;

  const trackGapDeg = clamped > 2 && clamped < 97 ? 8 : 0;
  const trackStart = endDeg + trackGapDeg;
  const trackEnd = startDeg + 360 - trackGapDeg;
  const showTrack = clamped < 98.5 && trackEnd > trackStart;

  useEffect(() => {
    const activePath = activePathRef.current;
    if (!activePath) return;

    const amplitude = showWave && !reducedMotion && clamped > 2 ? 1.85 : 0;
    const waveFreq = 12;

    const renderWave = (nowMs: number) => {
      if (clamped <= 0.4) {
        activePath.setAttribute("d", "");
        return;
      }
      const phase = reducedMotion ? 0 : (nowMs / 1000) * 3.8;
      const steps = Math.max(16, Math.round(sweepDeg / 4));
      const parts: string[] = [];
      for (let i = 0; i <= steps; i += 1) {
        const frac = i / steps;
        const deg = startDeg + frac * sweepDeg;
        const theta = (deg * Math.PI) / 180;
        const r =
          amplitude > 0
            ? radius + amplitude * Math.sin(waveFreq * theta - phase)
            : radius;
        const x = cx + r * Math.cos(theta);
        const y = cy + r * Math.sin(theta);
        parts.push(`${i === 0 ? "M" : "L"}${x.toFixed(2)},${y.toFixed(2)}`);
      }
      activePath.setAttribute("d", parts.join(" "));
    };

    if (reducedMotion || !showWave || clamped <= 2) {
      renderWave(0);
      return;
    }

    let rafId = 0;
    const tick = (now: number) => {
      renderWave(now);
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [clamped, cx, cy, radius, reducedMotion, showWave, startDeg, sweepDeg]);

  const formattedPct = label ?? `${Math.round(clamped)}%`;

  return (
    <div
      className={`relative inline-flex items-center justify-center shrink-0 ${className}`}
      style={{ width: size, height: size }}
    >
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} data-clip-id={clipId}>
        {showTrack && (
          <path
            d={polarArc(cx, cy, radius, trackStart, trackEnd)}
            fill="none"
            stroke="var(--md-sys-color-surface-container-highest)"
            strokeWidth={strokeWidth}
            strokeLinecap="round"
          />
        )}
        <path
          ref={activePathRef}
          fill="none"
          stroke={strokeColor}
          strokeWidth={strokeWidth}
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      <span
        className="absolute inset-0 flex items-center justify-center font-semibold tabular-nums tracking-tight"
        style={{
          color: "var(--md-sys-color-on-surface)",
          fontSize: size < 68 ? "0.75rem" : "0.95rem",
        }}
      >
        {formattedPct}
      </span>
    </div>
  );
}
