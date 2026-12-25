import { ArrowUpRight } from 'lucide-react';
import type { OverviewMetrics } from '../data';
import {
  PLATFORMS,
  formatRelativeTime,
  platformLabel,
  type CrashDoc,
  type PlatformFilter,
} from '../schema';

interface Props {
  metrics: OverviewMetrics | null;
  loading: boolean;
  error: string | null;
  platformFilter: PlatformFilter;
  onRetry: () => void;
  onOpenCrash: (crash: CrashDoc) => void;
  onNavigateLogs: () => void;
}

export function OverviewView({
  metrics,
  loading,
  error,
  platformFilter,
  onRetry,
  onOpenCrash,
  onNavigateLogs,
}: Props) {
  if (error) {
    return (
      <div className="border border-rose-900/60 bg-rose-950/20 rounded-xl p-6 space-y-3">
        <p className="text-sm font-medium text-rose-200">Unable to load overview metrics</p>
        <p className="text-xs text-slate-400 font-mono break-words">{error}</p>
        <button
          type="button"
          onClick={onRetry}
          className="px-4 py-2 text-xs font-medium rounded-lg border border-slate-700 text-slate-200 hover:bg-slate-800 transition-colors whitespace-nowrap shrink-0 cursor-pointer"
        >
          Retry
        </button>
      </div>
    );
  }

  if (loading || !metrics) {
    return (
      <div className="space-y-6" aria-busy="true">
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <div
              key={i}
              className="h-24 border border-slate-800/80 bg-[#10131e] rounded-xl animate-pulse"
            />
          ))}
        </div>
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
          <div className="h-56 border border-slate-800/80 bg-[#10131e] rounded-xl animate-pulse" />
          <div className="h-56 border border-slate-800/80 bg-[#10131e] rounded-xl animate-pulse" />
        </div>
      </div>
    );
  }

  const crashFreeRate =
    metrics.active24h > 0
      ? Math.max(
          0,
          Math.min(
            100,
            ((metrics.active24h - metrics.crashes24h) / metrics.active24h) * 100,
          ),
        ).toFixed(1)
      : '100.0';

  const totalSample = Math.max(1, metrics.recentHeartbeats.length);

  const kpis = [
    {
      label: 'Active installs (24h)',
      value: metrics.active24h.toLocaleString(),
      sub: platformLabel(platformFilter),
      tone: 'text-slate-100',
    },
    {
      label: 'Heartbeats (7d)',
      value: metrics.heartbeats7d.toLocaleString(),
      sub: 'Opt-in daily summaries',
      tone: 'text-slate-100',
    },
    {
      label: 'Unresolved crashes',
      value: metrics.openCrashes.toLocaleString(),
      sub: `${metrics.crashes24h.toLocaleString()} new in 24h`,
      tone: metrics.openCrashes > 0 ? 'text-rose-400' : 'text-emerald-400',
    },
    {
      label: 'Crash-free rate (24h)',
      value: `${crashFreeRate}%`,
      sub: metrics.active24h === 0 ? 'No 24h heartbeats yet' : 'Unique install ratio',
      tone: Number(crashFreeRate) >= 99 ? 'text-emerald-400' : 'text-amber-400',
    },
  ];

  return (
    <div className="space-y-6">
      <section className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 border border-slate-800/80 bg-[#10131e] rounded-xl divide-y sm:divide-y-0 sm:divide-x divide-slate-800/80">
        {kpis.map((item) => (
          <div key={item.label} className="p-5 flex flex-col gap-1.5">
            <span className="text-xs text-slate-400">{item.label}</span>
            <span className={`text-2xl font-semibold font-mono tabular-nums ${item.tone}`}>
              {item.value}
            </span>
            <span className="text-xs text-slate-500">{item.sub}</span>
          </div>
        ))}
      </section>

      <section className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div className="border border-slate-800/80 bg-[#10131e] rounded-xl p-5 space-y-4">
          <div className="flex items-baseline justify-between gap-4">
            <h2 className="text-sm font-semibold text-slate-100">Platform distribution</h2>
            <span className="text-xs text-slate-500 font-mono tabular-nums">
              Last {metrics.recentHeartbeats.length} heartbeats
            </span>
          </div>
          {metrics.recentHeartbeats.length === 0 ? (
            <p className="text-sm text-slate-500 py-6">
              Waiting for the first opt-in heartbeat from Windows, Linux, or Android.
            </p>
          ) : (
            <div className="space-y-3.5">
              {PLATFORMS.map((platform) => {
                const count = metrics.platformCounts[platform];
                const pct = Math.round((count / totalSample) * 100);
                return (
                  <div key={platform} className="space-y-1.5">
                    <div className="flex items-center justify-between text-xs">
                      <span className="text-slate-200">{platformLabel(platform)}</span>
                      <span className="text-slate-400 font-mono tabular-nums">
                        {count} · {pct}%
                      </span>
                    </div>
                    <div className="h-1.5 w-full bg-slate-800/80 rounded-full overflow-hidden">
                      <div
                        className="h-full bg-violet-500 transition-transform origin-left"
                        style={{ width: `${pct}%` }}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <div className="border border-slate-800/80 bg-[#10131e] rounded-xl p-5 space-y-4">
          <div className="flex items-baseline justify-between gap-4">
            <h2 className="text-sm font-semibold text-slate-100">Version adoption</h2>
            <span className="text-xs text-slate-500 font-mono tabular-nums">
              Sampled window
            </span>
          </div>
          {metrics.versionCounts.length === 0 ? (
            <p className="text-sm text-slate-500 py-6">
              Version breakdown will populate once v0.1.5+ clients check in.
            </p>
          ) : (
            <div className="space-y-3.5">
              {metrics.versionCounts.map((row) => {
                const pct = Math.round((row.count / totalSample) * 100);
                return (
                  <div key={row.version} className="space-y-1.5">
                    <div className="flex items-center justify-between text-xs">
                      <span className="text-slate-200 font-mono tabular-nums">
                        v{row.version}
                      </span>
                      <span className="text-slate-400 font-mono tabular-nums">
                        {row.count} · {pct}%
                      </span>
                    </div>
                    <div className="h-1.5 w-full bg-slate-800/80 rounded-full overflow-hidden">
                      <div
                        className="h-full bg-emerald-500/80"
                        style={{ width: `${pct}%` }}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </section>

      <section className="border border-slate-800/80 bg-[#10131e] rounded-xl overflow-hidden">
        <div className="px-5 py-4 border-b border-slate-800/80 flex items-center justify-between gap-4">
          <h2 className="text-sm font-semibold text-slate-100">Recent unresolved crashes</h2>
          <button
            type="button"
            onClick={onNavigateLogs}
            className="text-xs font-medium text-violet-400 hover:text-violet-300 inline-flex items-center gap-1 whitespace-nowrap shrink-0 cursor-pointer"
          >
            Open crash logs
            <ArrowUpRight className="w-3.5 h-3.5" />
          </button>
        </div>
        {metrics.recentOpenCrashes.length === 0 ? (
          <div className="px-5 py-10 text-center space-y-1">
            <p className="text-sm text-slate-300">No unresolved crashes in this scope</p>
            <p className="text-xs text-slate-500">
              New opt-in panic and error reports will appear here automatically on refresh.
            </p>
          </div>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="border-b border-slate-800/80 text-xs text-slate-400">
                  <th className="py-2.5 px-5 font-medium">Severity</th>
                  <th className="py-2.5 px-3 font-medium">Message</th>
                  <th className="py-2.5 px-3 font-medium">Platform</th>
                  <th className="py-2.5 px-3 font-medium">Version</th>
                  <th className="py-2.5 px-5 font-medium text-right">Time</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60 text-xs">
                {metrics.recentOpenCrashes.map((crash) => (
                  <tr
                    key={crash.id}
                    onClick={() => onOpenCrash(crash)}
                    className="h-10 hover:bg-slate-800/40 cursor-pointer transition-colors"
                  >
                    <td className="px-5 font-mono font-medium whitespace-nowrap">
                      <span
                        className={
                          crash.severity === 'PANIC'
                            ? 'text-rose-400'
                            : crash.severity === 'ERROR'
                              ? 'text-amber-400'
                              : 'text-slate-300'
                        }
                      >
                        {crash.severity}
                      </span>
                    </td>
                    <td className="px-3 text-slate-200 max-w-md truncate font-mono">
                      {crash.message}
                    </td>
                    <td className="px-3 text-slate-400 whitespace-nowrap">
                      {platformLabel(crash.platform)} · {crash.source}
                    </td>
                    <td className="px-3 text-slate-300 font-mono tabular-nums whitespace-nowrap">
                      v{crash.version}
                    </td>
                    <td className="px-5 text-slate-500 font-mono tabular-nums text-right whitespace-nowrap">
                      {formatRelativeTime(crash.created_at)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </div>
  );
}
