import type { HeartbeatDoc } from '../schema';

interface Props {
  heartbeats: HeartbeatDoc[];
  loading: boolean;
}

function BreakdownCard({
  title,
  rows,
  total,
}: {
  title: string;
  rows: Array<{ label: string; count: number }>;
  total: number;
}) {
  return (
    <div className="border border-slate-800/80 bg-[#10131e] rounded-xl p-5 space-y-4">
      <h3 className="text-sm font-semibold text-slate-100">{title}</h3>
      {rows.length === 0 ? (
        <p className="text-xs text-slate-500">No data in sampled window.</p>
      ) : (
        <div className="space-y-3">
          {rows.map((row) => {
            const pct = total > 0 ? Math.round((row.count / total) * 100) : 0;
            return (
              <div key={row.label} className="space-y-1">
                <div className="flex items-center justify-between gap-2 text-xs">
                  <span className="text-slate-300 font-mono truncate">{row.label}</span>
                  <span className="text-slate-400 font-mono tabular-nums whitespace-nowrap">
                    {row.count} · {pct}%
                  </span>
                </div>
                <div className="h-1.5 w-full bg-slate-800/80 rounded-full overflow-hidden">
                  <div className="h-full bg-slate-400/80" style={{ width: `${pct}%` }} />
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function tally<T>(
  items: T[],
  keyFn: (item: T) => string,
  maxRows = 6,
): Array<{ label: string; count: number }> {
  const map = new Map<string, number>();
  for (const item of items) {
    const key = keyFn(item) || 'unknown';
    map.set(key, (map.get(key) ?? 0) + 1);
  }
  return Array.from(map.entries())
    .map(([label, count]) => ({ label, count }))
    .sort((a, b) => b.count - a.count)
    .slice(0, maxRows);
}

export function InsightsView({ heartbeats, loading }: Props) {
  if (loading) {
    return (
      <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
        {Array.from({ length: 6 }).map((_, i) => (
          <div
            key={i}
            className="h-48 border border-slate-800/80 bg-[#10131e] rounded-xl animate-pulse"
          />
        ))}
      </div>
    );
  }

  if (heartbeats.length === 0) {
    return (
      <div className="border border-slate-800/80 bg-[#10131e] rounded-xl px-6 py-12 text-center space-y-1">
        <p className="text-sm text-slate-200">No heartbeat data yet</p>
        <p className="text-xs text-slate-500">
          Hardware, GPU backend, FPS cap, and scaling distributions appear once opt-in clients send
          daily summaries.
        </p>
      </div>
    );
  }

  const total = heartbeats.length;
  const audioCount = heartbeats.filter((h) => h.audio_reactive).length;
  const videoCount = heartbeats.filter((h) => h.has_video).length;
  const shaderCount = heartbeats.filter((h) => h.has_shader).length;

  return (
    <div className="space-y-5">
      <div className="grid grid-cols-1 sm:grid-cols-3 border border-slate-800/80 bg-[#10131e] rounded-xl divide-y sm:divide-y-0 sm:divide-x divide-slate-800/80">
        <div className="p-5 space-y-1">
          <span className="text-xs text-slate-400">Audio reactive adoption</span>
          <p className="text-xl font-semibold font-mono tabular-nums text-slate-100">
            {Math.round((audioCount / total) * 100)}%
          </p>
          <span className="text-xs text-slate-500 font-mono tabular-nums">
            {audioCount} of {total} sampled installs
          </span>
        </div>
        <div className="p-5 space-y-1">
          <span className="text-xs text-slate-400">Using video wallpapers</span>
          <p className="text-xl font-semibold font-mono tabular-nums text-slate-100">
            {Math.round((videoCount / total) * 100)}%
          </p>
          <span className="text-xs text-slate-500 font-mono tabular-nums">
            {videoCount} of {total} sampled installs
          </span>
        </div>
        <div className="p-5 space-y-1">
          <span className="text-xs text-slate-400">Using shader wallpapers</span>
          <p className="text-xl font-semibold font-mono tabular-nums text-slate-100">
            {Math.round((shaderCount / total) * 100)}%
          </p>
          <span className="text-xs text-slate-500 font-mono tabular-nums">
            {shaderCount} of {total} sampled installs
          </span>
        </div>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
        <BreakdownCard
          title="OS builds"
          rows={tally(heartbeats, (h) => `${h.os_family} (${h.os_build})`)}
          total={total}
        />
        <BreakdownCard
          title="GPU vendors"
          rows={tally(heartbeats, (h) => h.gpu_vendor)}
          total={total}
        />
        <BreakdownCard
          title="GPU backends"
          rows={tally(heartbeats, (h) => h.gpu_backend)}
          total={total}
        />
        <BreakdownCard
          title="Primary resolutions"
          rows={tally(heartbeats, (h) => h.primary_res)}
          total={total}
        />
        <BreakdownCard
          title="FPS caps"
          rows={tally(heartbeats, (h) => h.fps_mode)}
          total={total}
        />
        <BreakdownCard
          title="Scaling modes"
          rows={tally(heartbeats, (h) => h.scaling_mode)}
          total={total}
        />
      </div>
    </div>
  );
}
