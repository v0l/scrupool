import { useRef, useState } from 'preact/hooks';
import {
  axisTop,
  nearestIndex,
  smooth,
  smoothWindowSecs,
  splitSegments,
  tickLabel,
  tooltipTime,
  xTicks,
  yTicks,
  type ChartPoint,
  type Metric,
} from './chart-math';
import { formatCount, formatHashrate } from './format';

const W = 1000;
const H = 320;

export function formatMetric(v: number, metric: Metric): string {
  if (metric === 'hashrate') return formatHashrate(v);
  if (metric === 'workers') return `${Math.round(v)}`;
  return `${v.toFixed(v >= 10 ? 1 : 2)}%`;
}

function axisLabel(v: number, metric: Metric): string {
  if (metric === 'hashrate') return v === 0 ? '0' : formatCount(v);
  if (metric === 'workers') return `${Math.round(v)}`;
  return `${v}%`;
}

function linePath(seg: ChartPoint[], x: (t: number) => number, y: (v: number) => number): string {
  return seg.map((p, i) => `${i === 0 ? 'M' : 'L'}${x(p.t).toFixed(1)},${y(p.v).toFixed(1)}`).join(' ');
}

export function HistoryChart({ points: rawPoints, metric }: { points: ChartPoint[]; metric: Metric }) {
  const box = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  const smoothing = metric === 'workers' ? 0 : smoothWindowSecs(rawPoints);
  const points = smooth(rawPoints, smoothing);

  if (points.length < 2) {
    return (
      <div class="chart-empty">
        <p>History is still building.</p>
        <p>Samples are stored every five minutes, so a line appears once there are two.</p>
      </div>
    );
  }

  const t0 = points[0]!.t;
  const t1 = points[points.length - 1]!.t;
  const maxV = Math.max(...points.map((p) => p.v));
  const top = axisTop(maxV, metric);
  const x = (t: number) => ((t - t0) / Math.max(1, t1 - t0)) * W;
  const y = (v: number) => H - (v / top) * H;
  const segments = splitSegments(points);
  const ticks = yTicks(top);
  const narrow = typeof window !== 'undefined' && window.innerWidth < 600;
  const xt = xTicks(t0, t1, narrow ? 4 : 7, -new Date().getTimezoneOffset() * 60);

  const onMove = (e: PointerEvent) => {
    const el = box.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const frac = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    setHover(nearestIndex(points, t0 + frac * (t1 - t0)));
  };

  const hp = hover !== null ? points[hover]! : null;
  const hx = hp ? (x(hp.t) / W) * 100 : 0;

  return (
    <div class="chart">
      <div class="y-axis" aria-hidden="true">
        {ticks
          .slice()
          .reverse()
          .map((v) => (
            <span key={v}>{axisLabel(v, metric)}</span>
          ))}
      </div>
      <div
        class="plot"
        ref={box}
        onPointerMove={onMove}
        onPointerDown={onMove}
        onPointerLeave={() => setHover(null)}
        role="img"
        aria-label={`Pool ${metric} over time`}
      >
        <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none">
          {ticks.map((v) => (
            <line key={v} x1={0} x2={W} y1={y(v)} y2={y(v)} class={v === 0 ? 'baseline' : 'gridline'} />
          ))}
          {segments.map((seg, i) => (
            <path
              key={i}
              class="area"
              d={`${linePath(seg, x, y)} L${x(seg[seg.length - 1]!.t).toFixed(1)},${H} L${x(seg[0]!.t).toFixed(1)},${H} Z`}
            />
          ))}
          {segments.map((seg, i) => (
            <path key={i} class="line" d={linePath(seg, x, y)} />
          ))}
        </svg>
        {hp ? (
          <>
            <div class="cursor" style={{ left: `${hx}%` }} />
            <div class="dot" style={{ left: `${hx}%`, top: `${(y(hp.v) / H) * 100}%` }} />
            <div class={`tip ${hx > 60 ? 'left' : 'right'}`} style={{ left: `${hx}%` }}>
              <div class="tip-time">{tooltipTime(hp.t)}</div>
              <div class="tip-value">{formatMetric(hp.v, metric)}</div>
              {smoothing > 0 ? <div class="tip-sub">raw {formatMetric(rawPoints[hover!]!.v, metric)}</div> : null}
              <div class="tip-sub">{hp.note}</div>
            </div>
          </>
        ) : null}
      </div>
      <div class="x-axis" aria-hidden="true">
        {xt.map(({ t, step }) => (
          <span key={t} style={{ left: `${(x(t) / W) * 100}%` }}>
            {tickLabel(t, step)}
          </span>
        ))}
      </div>
      {smoothing > 0 ? (
        <p class="smoothing-note">Averaged over {formatSmoothing(smoothing)} to hide share to share noise.</p>
      ) : null}
    </div>
  );
}

function formatSmoothing(secs: number): string {
  return secs >= 86400 ? `${secs / 86400} day` : `${secs / 3600} hour${secs >= 7200 ? 's' : ''}`;
}
