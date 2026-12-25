import { useEffect, useMemo, useState } from 'react';
import { Check, Copy, Search, Trash2, X } from 'lucide-react';
import {
  CRASH_STATUSES,
  SEVERITIES,
  buildGitHubIssueMarkdown,
  formatRelativeTime,
  formatTimestamp,
  platformLabel,
  type CrashDoc,
  type CrashStatus,
  type Severity,
} from '../schema';

interface Props {
  items: CrashDoc[];
  loading: boolean;
  loadingMore: boolean;
  hasMore: boolean;
  error: string | null;
  statusFilter: 'all' | CrashStatus;
  severityFilter: 'all' | Severity;
  selectedCrash: CrashDoc | null;
  onStatusFilterChange: (next: 'all' | CrashStatus) => void;
  onSeverityFilterChange: (next: 'all' | Severity) => void;
  onSelectCrash: (crash: CrashDoc | null) => void;
  onLoadMore: () => void;
  onRetry: () => void;
  onUpdateStatus: (id: string, status: CrashStatus) => Promise<void>;
  onDelete: (id: string) => Promise<void>;
}

export function LogsView({
  items,
  loading,
  loadingMore,
  hasMore,
  error,
  statusFilter,
  severityFilter,
  selectedCrash,
  onStatusFilterChange,
  onSeverityFilterChange,
  onSelectCrash,
  onLoadMore,
  onRetry,
  onUpdateStatus,
  onDelete,
}: Props) {
  const [search, setSearch] = useState('');
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  useEffect(() => {
    if (!selectedCrash) return;
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === 'Escape') {
        onSelectCrash(null);
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [selectedCrash, onSelectCrash]);

  const signatureCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const item of items) {
      counts.set(item.signature_hash, (counts.get(item.signature_hash) ?? 0) + 1);
    }
    return counts;
  }, [items]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return items;
    return items.filter(
      (item) =>
        item.message.toLowerCase().includes(q) ||
        item.version.toLowerCase().includes(q) ||
        item.os_build.toLowerCase().includes(q) ||
        item.gpu_vendor.toLowerCase().includes(q) ||
        item.gpu_backend.toLowerCase().includes(q) ||
        item.signature_hash.toLowerCase().includes(q),
    );
  }, [items, search]);

  async function handleCopyMarkdown(crash: CrashDoc) {
    await navigator.clipboard.writeText(buildGitHubIssueMarkdown(crash));
    setCopiedId(crash.id);
    window.setTimeout(() => setCopiedId((prev) => (prev === crash.id ? null : prev)), 2000);
  }

  async function handleStatusChange(crash: CrashDoc, next: CrashStatus) {
    setBusyId(crash.id);
    try {
      await onUpdateStatus(crash.id, next);
    } finally {
      setBusyId(null);
    }
  }

  async function handleDelete(crash: CrashDoc) {
    setBusyId(crash.id);
    try {
      await onDelete(crash.id);
    } finally {
      setBusyId(null);
    }
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-col lg:flex-row lg:items-center gap-3 justify-between">
        <div className="relative w-full lg:max-w-sm">
          <Search className="w-4 h-4 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" />
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Filter loaded logs by message, version, GPU..."
            className="w-full h-9 pl-9 pr-3 text-xs bg-[#10131e] border border-slate-800 rounded-lg text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-violet-500"
          />
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1 p-1 bg-[#10131e] border border-slate-800 rounded-lg">
            {(['all', ...CRASH_STATUSES] as const).map((status) => (
              <button
                key={status}
                type="button"
                onClick={() => onStatusFilterChange(status)}
                className={`px-3 py-1 text-xs font-medium rounded-md transition-colors whitespace-nowrap shrink-0 cursor-pointer ${
                  statusFilter === status
                    ? 'bg-slate-800 text-slate-100'
                    : 'text-slate-400 hover:text-slate-200'
                }`}
              >
                {status === 'all' ? 'All statuses' : status.charAt(0).toUpperCase() + status.slice(1)}
              </button>
            ))}
          </div>

          <div className="flex items-center gap-1 p-1 bg-[#10131e] border border-slate-800 rounded-lg">
            {(['all', ...SEVERITIES] as const).map((severity) => (
              <button
                key={severity}
                type="button"
                onClick={() => onSeverityFilterChange(severity)}
                className={`px-3 py-1 text-xs font-medium rounded-md transition-colors whitespace-nowrap shrink-0 cursor-pointer ${
                  severityFilter === severity
                    ? 'bg-slate-800 text-slate-100'
                    : 'text-slate-400 hover:text-slate-200'
                }`}
              >
                {severity === 'all' ? 'All levels' : severity}
              </button>
            ))}
          </div>
        </div>
      </div>

      {error ? (
        <div className="border border-rose-900/60 bg-rose-950/20 rounded-xl p-6 space-y-3">
          <p className="text-sm font-medium text-rose-200">Unable to load crash logs</p>
          <p className="text-xs text-slate-400 font-mono break-words">{error}</p>
          <button
            type="button"
            onClick={onRetry}
            className="px-4 py-2 text-xs font-medium rounded-lg border border-slate-700 text-slate-200 hover:bg-slate-800 transition-colors cursor-pointer"
          >
            Retry
          </button>
        </div>
      ) : loading ? (
        <div className="border border-slate-800/80 bg-[#10131e] rounded-xl divide-y divide-slate-800/60">
          {Array.from({ length: 8 }).map((_, i) => (
            <div key={i} className="h-10 px-4 flex items-center gap-4">
              <div className="h-3 w-12 bg-slate-800 rounded animate-pulse" />
              <div className="h-3 flex-1 bg-slate-800/70 rounded animate-pulse" />
              <div className="h-3 w-20 bg-slate-800/60 rounded animate-pulse" />
            </div>
          ))}
        </div>
      ) : filtered.length === 0 ? (
        <div className="border border-slate-800/80 bg-[#10131e] rounded-xl px-6 py-12 text-center space-y-1">
          <p className="text-sm text-slate-200">No crash logs match this filter</p>
          <p className="text-xs text-slate-500">
            Adjust status, severity, or search terms — or wait for new opt-in reports.
          </p>
        </div>
      ) : (
        <div className="border border-slate-800/80 bg-[#10131e] rounded-xl overflow-hidden">
          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse">
              <thead>
                <tr className="border-b border-slate-800/80 text-xs text-slate-400">
                  <th className="py-2.5 px-4 font-medium">Severity</th>
                  <th className="py-2.5 px-3 font-medium">Redacted message</th>
                  <th className="py-2.5 px-3 font-medium">Environment</th>
                  <th className="py-2.5 px-3 font-medium">Status</th>
                  <th className="py-2.5 px-3 font-medium text-right">Seen</th>
                  <th className="py-2.5 px-4 font-medium text-right">When</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60 text-xs">
                {filtered.map((crash) => {
                  const isSelected = selectedCrash?.id === crash.id;
                  const seenCount = signatureCounts.get(crash.signature_hash) ?? 1;
                  return (
                    <tr
                      key={crash.id}
                      onClick={() => onSelectCrash(crash)}
                      className={`h-10 cursor-pointer transition-colors ${
                        isSelected ? 'bg-violet-500/10' : 'hover:bg-slate-800/40'
                      }`}
                    >
                      <td className="px-4 font-mono font-medium whitespace-nowrap">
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
                      <td className="px-3 text-slate-200 max-w-sm truncate font-mono">
                        {crash.message}
                      </td>
                      <td className="px-3 text-slate-400 whitespace-nowrap font-mono tabular-nums">
                        {platformLabel(crash.platform)} v{crash.version} · {crash.gpu_backend}
                      </td>
                      <td className="px-3 whitespace-nowrap">
                        <span
                          className={
                            crash.status === 'resolved'
                              ? 'text-emerald-400'
                              : crash.status === 'ignored'
                                ? 'text-slate-500'
                                : 'text-slate-200'
                          }
                        >
                          {crash.status.charAt(0).toUpperCase() + crash.status.slice(1)}
                        </span>
                      </td>
                      <td className="px-3 text-right text-slate-400 font-mono tabular-nums whitespace-nowrap">
                        {seenCount}×
                      </td>
                      <td className="px-4 text-right text-slate-500 font-mono tabular-nums whitespace-nowrap">
                        {formatRelativeTime(crash.created_at)}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          {hasMore && (
            <div className="px-4 py-3 border-t border-slate-800/80 flex justify-center">
              <button
                type="button"
                disabled={loadingMore}
                onClick={onLoadMore}
                className="px-4 py-1.5 text-xs font-medium rounded-lg border border-slate-700 text-slate-200 hover:bg-slate-800 disabled:opacity-50 transition-colors whitespace-nowrap shrink-0 cursor-pointer"
              >
                {loadingMore ? 'Loading next 50...' : 'Load 50 more'}
              </button>
            </div>
          )}
        </div>
      )}

      {selectedCrash && (
        <div
          className="fixed inset-0 z-40 flex justify-end bg-black/50"
          onClick={() => onSelectCrash(null)}
        >
          <aside
            className="w-full max-w-lg h-full bg-[#0f121c] border-l border-slate-800 p-6 overflow-y-auto flex flex-col gap-6"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-4 border-b border-slate-800 pb-4">
              <div className="space-y-1 min-w-0">
                <div className="text-xs text-slate-400 flex items-center gap-2 font-mono">
                  <span
                    className={
                      selectedCrash.severity === 'PANIC'
                        ? 'text-rose-400'
                        : selectedCrash.severity === 'ERROR'
                          ? 'text-amber-400'
                          : 'text-slate-300'
                    }
                  >
                    {selectedCrash.severity}
                  </span>
                  <span aria-hidden="true">·</span>
                  <span>{platformLabel(selectedCrash.platform)}</span>
                  <span aria-hidden="true">·</span>
                  <span>{selectedCrash.source}</span>
                </div>
                <h3 className="text-base font-semibold text-slate-100 font-mono tabular-nums">
                  v{selectedCrash.version}
                </h3>
              </div>
              <button
                type="button"
                onClick={() => onSelectCrash(null)}
                aria-label="Close detail drawer"
                className="p-1.5 rounded-lg text-slate-400 hover:text-slate-100 hover:bg-slate-800 transition-colors cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="space-y-2">
              <p className="text-xs font-medium text-slate-400">Redacted message</p>
              <pre className="p-4 rounded-lg border border-slate-800 bg-[#0b0d14] text-xs font-mono text-slate-200 whitespace-pre-wrap break-words leading-relaxed">
                {selectedCrash.message}
              </pre>
            </div>

            <dl className="grid grid-cols-2 gap-y-4 gap-x-4 text-xs border-t border-slate-800/80 pt-4">
              <div>
                <dt className="text-slate-500">Status</dt>
                <dd className="text-slate-200 mt-0.5 capitalize">{selectedCrash.status}</dd>
              </div>
              <div>
                <dt className="text-slate-500">Occurrences in page</dt>
                <dd className="text-slate-200 font-mono tabular-nums mt-0.5">
                  {signatureCounts.get(selectedCrash.signature_hash) ?? 1}×
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">OS build</dt>
                <dd className="text-slate-200 font-mono tabular-nums mt-0.5 break-all">
                  {selectedCrash.os_build}
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">GPU</dt>
                <dd className="text-slate-200 font-mono mt-0.5">
                  {selectedCrash.gpu_vendor} / {selectedCrash.gpu_backend}
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">Displays</dt>
                <dd className="text-slate-200 font-mono tabular-nums mt-0.5">
                  {selectedCrash.display_count}
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">Timestamp</dt>
                <dd className="text-slate-200 font-mono tabular-nums mt-0.5">
                  {formatTimestamp(selectedCrash.created_at)}
                </dd>
              </div>
              <div className="col-span-2">
                <dt className="text-slate-500">Signature hash</dt>
                <dd className="text-slate-300 font-mono text-[11px] break-all mt-0.5">
                  {selectedCrash.signature_hash}
                </dd>
              </div>
            </dl>

            <div className="mt-auto pt-4 border-t border-slate-800 space-y-3">
              <div className="flex flex-wrap gap-2">
                {CRASH_STATUSES.map((next) => (
                  <button
                    key={next}
                    type="button"
                    disabled={busyId === selectedCrash.id || selectedCrash.status === next}
                    onClick={() => handleStatusChange(selectedCrash, next)}
                    className={`px-3.5 py-2 text-xs font-medium rounded-lg border transition-colors whitespace-nowrap shrink-0 cursor-pointer disabled:opacity-40 ${
                      next === 'resolved'
                        ? 'border-emerald-700/70 text-emerald-300 hover:bg-emerald-950/50'
                        : 'border-slate-700 text-slate-200 hover:bg-slate-800'
                    }`}
                  >
                    Mark {next}
                  </button>
                ))}
              </div>
              <div className="flex items-center justify-between gap-3">
                <button
                  type="button"
                  onClick={() => handleCopyMarkdown(selectedCrash)}
                  className="inline-flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium rounded-lg bg-violet-600 text-white hover:bg-violet-500 transition-colors whitespace-nowrap shrink-0 cursor-pointer"
                >
                  {copiedId === selectedCrash.id ? (
                    <>
                      <Check className="w-3.5 h-3.5" />
                      Copied markdown
                    </>
                  ) : (
                    <>
                      <Copy className="w-3.5 h-3.5" />
                      Copy GitHub Issue
                    </>
                  )}
                </button>
                <button
                  type="button"
                  disabled={busyId === selectedCrash.id}
                  onClick={() => handleDelete(selectedCrash)}
                  className="inline-flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium rounded-lg border border-rose-900/70 text-rose-300 hover:bg-rose-950/50 transition-colors whitespace-nowrap shrink-0 cursor-pointer disabled:opacity-40"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  Delete log
                </button>
              </div>
            </div>
          </aside>
        </div>
      )}
    </div>
  );
}
