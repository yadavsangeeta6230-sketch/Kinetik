import { useEffect, useState } from 'react';
import { ExternalLink } from 'lucide-react';
import {
  PLATFORMS,
  SCHEMA_LIMITS,
  formatTimestamp,
  platformLabel,
  validateReleaseInput,
  type Platform,
  type ReleaseDoc,
} from '../schema';

interface Props {
  releases: Record<Platform, ReleaseDoc> | null;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  onSave: (
    platform: Platform,
    input: {
      latest_version: string;
      release_url: string;
      notes_summary: string;
    },
  ) => Promise<void>;
}

function ReleaseCard({
  release,
  onSave,
}: {
  release: ReleaseDoc;
  onSave: Props['onSave'];
}) {
  const [version, setVersion] = useState(release.latest_version);
  const [url, setUrl] = useState(release.release_url);
  const [notes, setNotes] = useState(release.notes_summary);
  const [saving, setSaving] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    setVersion(release.latest_version);
    setUrl(release.release_url);
    setNotes(release.notes_summary);
    setErr(null);
  }, [release]);

  const dirty =
    version !== release.latest_version ||
    url !== release.release_url ||
    notes !== release.notes_summary;

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    const payload = { latest_version: version, release_url: url, notes_summary: notes };
    const invalid = validateReleaseInput(payload);
    if (invalid) {
      setErr(invalid);
      return;
    }
    setErr(null);
    setSaving(true);
    try {
      await onSave(release.platform, payload);
    } catch (error) {
      setErr(error instanceof Error ? error.message : String(error));
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      onSubmit={handleSave}
      className="border border-slate-800/80 bg-[#10131e] rounded-xl p-5 flex flex-col gap-4"
    >
      <div className="flex items-baseline justify-between gap-2 border-b border-slate-800/80 pb-3">
        <h3 className="text-sm font-semibold text-slate-100">
          {platformLabel(release.platform)}
        </h3>
        <span className="text-[11px] text-slate-500 font-mono tabular-nums">
          {release.updated_at ? formatTimestamp(release.updated_at) : 'Not set'}
        </span>
      </div>

      <div className="space-y-1.5">
        <label className="text-xs text-slate-400 block">Latest version</label>
        <input
          type="text"
          maxLength={SCHEMA_LIMITS.MAX_VERSION}
          value={version}
          onChange={(e) => setVersion(e.target.value)}
          placeholder="0.1.5"
          className="w-full h-9 px-3 text-xs font-mono bg-[#0b0d14] border border-slate-800 rounded-lg text-slate-100 placeholder:text-slate-600 focus:outline-none focus:border-violet-500"
        />
      </div>

      <div className="space-y-1.5">
        <div className="flex items-center justify-between text-xs">
          <label className="text-slate-400">GitHub release URL</label>
          {release.release_url && (
            <a
              href={release.release_url}
              target="_blank"
              rel="noreferrer"
              className="text-violet-400 hover:text-violet-300 inline-flex items-center gap-1"
            >
              Open
              <ExternalLink className="w-3 h-3" />
            </a>
          )}
        </div>
        <input
          type="url"
          maxLength={SCHEMA_LIMITS.MAX_RELEASE_URL}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://github.com/aamir-dev7/M7Wall/releases/tag/v0.1.5"
          className="w-full h-9 px-3 text-xs font-mono bg-[#0b0d14] border border-slate-800 rounded-lg text-slate-100 placeholder:text-slate-600 focus:outline-none focus:border-violet-500"
        />
      </div>

      <div className="space-y-1.5">
        <div className="flex items-center justify-between text-xs">
          <label className="text-slate-400">Release notes summary</label>
          <span className="text-slate-500 font-mono tabular-nums">
            {notes.length}/{SCHEMA_LIMITS.MAX_NOTES_SUMMARY}
          </span>
        </div>
        <textarea
          rows={3}
          maxLength={SCHEMA_LIMITS.MAX_NOTES_SUMMARY}
          value={notes}
          onChange={(e) => setNotes(e.target.value)}
          placeholder="Short release summary..."
          className="w-full px-3 py-2 text-xs bg-[#0b0d14] border border-slate-800 rounded-lg text-slate-100 placeholder:text-slate-600 focus:outline-none focus:border-violet-500 resize-none"
        />
      </div>

      {err && <p className="text-xs text-rose-400">{err}</p>}

      <div className="mt-auto pt-1 flex items-center justify-end gap-2">
        <button
          type="button"
          disabled={!dirty || saving}
          onClick={() => {
            setVersion(release.latest_version);
            setUrl(release.release_url);
            setNotes(release.notes_summary);
            setErr(null);
          }}
          className="px-4 py-2 text-xs font-medium rounded-lg border border-slate-700 text-slate-300 hover:bg-slate-800 disabled:opacity-40 transition-colors cursor-pointer"
        >
          Reset
        </button>
        <button
          type="submit"
          disabled={!dirty || saving}
          className="px-4 py-2 text-xs font-medium rounded-lg bg-violet-600 text-white hover:bg-violet-500 disabled:opacity-40 transition-colors cursor-pointer"
        >
          {saving ? 'Saving...' : 'Save'}
        </button>
      </div>
    </form>
  );
}

export function ReleasesView({ releases, loading, error, onRetry, onSave }: Props) {
  if (error) {
    return (
      <div className="border border-rose-900/60 bg-rose-950/20 rounded-xl p-6 space-y-3">
        <p className="text-sm font-medium text-rose-200">Unable to load release statuses</p>
        <p className="text-xs text-slate-400 font-mono break-words">{error}</p>
        <button
          type="button"
          onClick={onRetry}
          className="px-4 py-2 text-xs font-medium rounded-lg border border-slate-700 text-slate-200 hover:bg-slate-800 transition-colors cursor-pointer"
        >
          Retry
        </button>
      </div>
    );
  }

  if (loading || !releases) {
    return (
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
        {PLATFORMS.map((p) => (
          <div
            key={p}
            className="h-80 border border-slate-800/80 bg-[#10131e] rounded-xl animate-pulse"
          />
        ))}
      </div>
    );
  }

  return (
    <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
      {PLATFORMS.map((platform) => (
        <ReleaseCard key={platform} release={releases[platform]} onSave={onSave} />
      ))}
    </div>
  );
}
