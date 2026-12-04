import React, { useState, useEffect } from 'react';
import { API_BASE } from '@/constants';
import { Activity } from 'lucide-react';

interface TelemetryTimeseriesPoint {
  timestamp: string;
  minutes_ago: number;
  events_count: number;
  avg_latency_ms: number;
}

function buildSmoothPath(pts: { x: number; y: number }[]): string {
  if (pts.length === 0) return '';
  if (pts.length === 1) return `M ${pts[0].x} ${pts[0].y}`;
  let path = `M ${pts[0].x.toFixed(1)} ${pts[0].y.toFixed(1)}`;
  for (let i = 0; i < pts.length - 1; i++) {
    const p0 = pts[Math.max(i - 1, 0)];
    const p1 = pts[i];
    const p2 = pts[i + 1];
    const p3 = pts[Math.min(i + 2, pts.length - 1)];

    const cp1x = p1.x + (p2.x - p0.x) / 6;
    const cp1y = p1.y + (p2.y - p0.y) / 6;
    const cp2x = p2.x - (p3.x - p1.x) / 6;
    const cp2y = p2.y - (p3.y - p1.y) / 6;

    path += ` C ${cp1x.toFixed(1)} ${cp1y.toFixed(1)}, ${cp2x.toFixed(1)} ${cp2y.toFixed(1)}, ${p2.x.toFixed(1)} ${p2.y.toFixed(1)}`;
  }
  return path;
}

export const ThroughputTrendCard: React.FC = () => {
  const [metric, setMetric] = useState<'events' | 'latency'>('events');
  const [points, setPoints] = useState<TelemetryTimeseriesPoint[]>([]);
  const [currentThroughput, setCurrentThroughput] = useState<number>(0);
  const [currentLatency, setCurrentLatency] = useState<number>(0);

  useEffect(() => {
    let mounted = true;

    const fetchTimeseries = async () => {
      try {
        const res = await fetch(`${API_BASE}/api/v1/telemetry/timeseries?window_minutes=15`);
        if (res.ok && mounted) {
          const data = await res.json();
          setPoints(Array.isArray(data.points) ? data.points : []);
          setCurrentThroughput(typeof data.current_throughput === 'number' ? data.current_throughput : 0);
          setCurrentLatency(typeof data.current_latency === 'number' ? data.current_latency : 0);
        }
      } catch {
        // Keep the last good series; a transient fetch failure should not blank the chart.
      }
    };

    fetchTimeseries();
    const interval = setInterval(fetchTimeseries, 8000);
    return () => {
      mounted = false;
      clearInterval(interval);
    };
  }, []);

  // A bucket without events is not a sample. `avg_latency_ms` is carried forward
  // by the backend, so event presence is the only reliable "has data" signal.
  const hasSamples = points.some((p) => p.events_count > 0);

  const width = 500;
  const height = 180;
  const padding = 20;

  const maxVal = hasSamples
    ? Math.max(
        ...points.map((p) => (metric === 'events' ? p.events_count : p.avg_latency_ms)),
        1
      )
    : 1;

  const coords = hasSamples
    ? points.map((p, idx) => {
        const x =
          points.length > 1
            ? padding + (idx / (points.length - 1)) * (width - 2 * padding)
            : width / 2;
        const val = metric === 'events' ? p.events_count : p.avg_latency_ms;
        const y = height - padding - (val / maxVal) * (height - 2 * padding);
        return { x, y };
      })
    : [];

  const linePath = buildSmoothPath(coords);
  const areaPath = linePath
    ? `${linePath} L ${width - padding} ${height - padding} L ${padding} ${height - padding} Z`
    : '';

  return (
    <div className="bg-[#151312] border border-[#211f1e] hover:border-white/10 rounded-2xl p-6 transition-all shadow-xl flex flex-col justify-between h-full">
      <div>
        <div className="flex items-center justify-between mb-4">
          <div>
            <div className="flex items-center gap-2">
              <span className="font-mono text-[10px] uppercase tracking-wider text-[#998f8a]">Telemetry Stream</span>
              <span className="text-[#4d4541] text-[10px]">•</span>
              <h2 className="font-serif text-lg text-[#f5f0ed] tracking-tight">Throughput &amp; Latency Timeline</h2>
            </div>
            <p className="text-xs text-[#a8a29e] mt-0.5">
              Per-minute telemetry events and API latency, past 15 minutes
            </p>
          </div>

          <div className="flex items-center gap-1 bg-[#100e0d] p-1 rounded-xl border border-white/5 text-[10px] font-mono">
            <button
              type="button"
              onClick={() => setMetric('events')}
              className={`px-2.5 py-1 rounded-lg transition-all ${
                metric === 'events'
                  ? 'bg-[#2c2928] text-[#f5f0ed] font-medium border border-white/10 shadow-sm'
                  : 'text-[#998f8a] hover:text-[#f5f0ed]'
              }`}
            >
              Events
            </button>
            <button
              type="button"
              onClick={() => setMetric('latency')}
              className={`px-2.5 py-1 rounded-lg transition-all ${
                metric === 'latency'
                  ? 'bg-[#2c2928] text-[#f5f0ed] font-medium border border-white/10 shadow-sm'
                  : 'text-[#998f8a] hover:text-[#f5f0ed]'
              }`}
            >
              Latency
            </button>
          </div>
        </div>

        {/* Latest bucket readouts */}
        <div className="grid grid-cols-2 gap-3 mb-4 font-mono">
          <div className="bg-[#1d1b1a] p-3 rounded-xl border border-white/5">
            <div className="text-[10px] text-[#78716c] uppercase">Events · last minute</div>
            <div className="font-serif text-2xl text-[#f5f0ed] mt-0.5">
              {hasSamples ? `${Math.round(currentThroughput).toLocaleString()} events` : 'No samples'}
            </div>
          </div>
          <div className="bg-[#1d1b1a] p-3 rounded-xl border border-white/5">
            <div className="text-[10px] text-[#78716c] uppercase">Avg API latency</div>
            <div className="font-serif text-2xl text-[#f5f0ed] mt-0.5">
              {hasSamples && currentLatency > 0 ? `${currentLatency.toFixed(1)} ms` : 'No samples'}
            </div>
          </div>
        </div>

        {/* SVG area chart / empty state */}
        <div className="relative w-full h-[180px] bg-[#100e0d] rounded-xl border border-white/5 overflow-hidden p-2 flex items-center justify-center">
          {hasSamples ? (
            <svg viewBox={`0 0 ${width} ${height}`} className="w-full h-full">
              <defs>
                <linearGradient id="areaGradient" x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stopColor="#38bdf8" stopOpacity="0.25" />
                  <stop offset="100%" stopColor="#38bdf8" stopOpacity="0.0" />
                </linearGradient>
              </defs>

              {[0.25, 0.5, 0.75].map((pct) => (
                <line
                  key={pct}
                  x1={padding}
                  y1={height - padding - pct * (height - 2 * padding)}
                  x2={width - padding}
                  y2={height - padding - pct * (height - 2 * padding)}
                  stroke="rgba(255,255,255,0.04)"
                  strokeDasharray="4 4"
                />
              ))}

              {areaPath && <path d={areaPath} fill="url(#areaGradient)" />}
              {linePath && <path d={linePath} fill="none" stroke="#38bdf8" strokeWidth="2" strokeLinecap="round" />}

              {coords.map((c, i) => (
                <circle
                  key={i}
                  cx={c.x}
                  cy={c.y}
                  r="3"
                  fill="#151312"
                  stroke="#38bdf8"
                  strokeWidth="1.5"
                />
              ))}
            </svg>
          ) : (
            <div className="flex flex-col items-center gap-1.5 text-center px-6">
              <Activity size={26} className="text-[#4d4541]" />
              <p className="text-sm font-serif text-[#a8a29e]">No samples in the last 15 minutes</p>
              <p className="text-[11px] font-mono text-[#78716c]">
                Completed jobs and API events will appear here
              </p>
            </div>
          )}
        </div>
      </div>

      <div className="flex items-center justify-between text-[10px] font-mono text-[#78716c] mt-3 pt-3 border-t border-white/[0.04]">
        <span>Window: past 15 minutes · 1-minute buckets</span>
        <span>Auto-sampling every 8s</span>
      </div>
    </div>
  );
};
