import { useEffect, useState } from 'react';
import {
  SCHEMA_LIMITS,
  formatTimestamp,
  validateRemoteConfigInput,
  type RemoteConfigDoc,
} from '../schema';

interface Props {
  config: RemoteConfigDoc | null;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  onSave: (input: {
    banner_enabled: boolean;
    banner_text: string;
    pause_auto_update: boolean;
    recommended_version: string;
    disable_acrylic_default: boolean;
  }) => Promise<void>;
}

export function RemoteConfigView({
  config,
  loading,
  error,
  onRetry,
  onSave,
}: Props) {
  const [bannerEnabled, setBannerEnabled] = useState(false);
  const [bannerText, setBannerText] = useState('');
  const [pauseAutoUpdate, setPauseAutoUpdate] = useState(false);
  const [recommendedVersion, setRecommendedVersion] = useState('');
  const [disableAcrylic, setDisableAcrylic] = useState(false);
  const [saving, setSaving] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [confirmPauseModal, setConfirmPauseModal] = useState(false);

  useEffect(() => {
    if (!config) return;
    setBannerEnabled(config.banner_enabled);
    setBannerText(config.banner_text);
    setPauseAutoUpdate(config.pause_auto_update);
    setRecommendedVersion(config.recommended_version);
    setDisableAcrylic(config.disable_acrylic_default);
    setFormError(null);
  }, [config]);

  useEffect(() => {
    if (!confirmPauseModal) return;
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === 'Escape') {
        setConfirmPauseModal(false);
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [confirmPauseModal]);

  if (error) {
    return (
      <div className="border border-rose-900/60 bg-rose-950/20 rounded-xl p-6 space-y-3">
        <p className="text-sm font-medium text-rose-200">Unable to load remote config</p>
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

  if (loading || !config) {
    return <div className="h-80 border border-slate-800/80 bg-[#10131e] rounded-xl animate-pulse" />;
  }

  const isDirty =
    bannerEnabled !== config.banner_enabled ||
    bannerText !== config.banner_text ||
    pauseAutoUpdate !== config.pause_auto_update ||
    recommendedVersion !== config.recommended_version ||
    disableAcrylic !== config.disable_acrylic_default;

  async function commitSave() {
    const payload = {
      banner_enabled: bannerEnabled,
      banner_text: bannerText,
      pause_auto_update: pauseAutoUpdate,
      recommended_version: recommendedVersion,
      disable_acrylic_default: disableAcrylic,
    };
    const invalid = validateRemoteConfigInput(payload);
    if (invalid) {
      setFormError(invalid);
      return;
    }
    setFormError(null);
    setSaving(true);
    try {
      await onSave(payload);
    } catch (err) {
      setFormError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (pauseAutoUpdate && !config?.pause_auto_update) {
      setConfirmPauseModal(true);
      return;
    }
    void commitSave();
  }

  return (
    <form onSubmit={handleSubmit} className="max-w-3xl space-y-6">
      <div className="border border-slate-800/80 bg-[#10131e] rounded-xl p-6 space-y-5">
        <div className="flex items-baseline justify-between gap-4 border-b border-slate-800/80 pb-4">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">Inert safety flags</h2>
            <p className="text-xs text-slate-400 mt-1">
              Clients read only these 5 typed values. Executable URLs, scripts, and updater
              signature overrides are disallowed by security rules.
            </p>
          </div>
          <span className="text-xs text-slate-500 font-mono whitespace-nowrap">
            Updated {formatTimestamp(config.updated_at)}
          </span>
        </div>

        <label className="flex items-start justify-between gap-4 cursor-pointer">
          <div>
            <p className="text-sm text-slate-200">Show announcement banner in Studio</p>
            <p className="text-xs text-slate-500 mt-0.5">
              Displays a quiet plain-text notice at the top of the Studio settings view.
            </p>
          </div>
          <input
            type="checkbox"
            checked={bannerEnabled}
            onChange={(e) => setBannerEnabled(e.target.checked)}
            className="mt-1 h-4 w-4 accent-violet-500 cursor-pointer"
          />
        </label>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between text-xs">
            <label htmlFor="banner-text" className="text-slate-300">
              Banner message (plain text)
            </label>
            <span className="text-slate-500 font-mono tabular-nums">
              {bannerText.length}/{SCHEMA_LIMITS.MAX_BANNER_TEXT}
            </span>
          </div>
          <input
            id="banner-text"
            type="text"
            maxLength={SCHEMA_LIMITS.MAX_BANNER_TEXT}
            value={bannerText}
            onChange={(e) => setBannerText(e.target.value)}
            placeholder="Example: Windows v0.1.5 fixes multi-monitor resume after sleep."
            className="w-full h-9 px-3 text-xs bg-[#0b0d14] border border-slate-800 rounded-lg text-slate-100 placeholder:text-slate-600 focus:outline-none focus:border-violet-500"
          />
          {bannerEnabled && bannerText.trim().length > 0 && (
            <div className="mt-2 px-3 py-2 rounded-lg border border-slate-700/80 bg-[#1a1829] text-xs text-slate-200">
              <span className="text-slate-500 mr-2">Studio preview ·</span>
              {bannerText.trim()}
            </div>
          )}
        </div>

        <div className="border-t border-slate-800/80 pt-5 space-y-5">
          <label className="flex items-start justify-between gap-4 cursor-pointer">
            <div>
              <p className="text-sm text-amber-300">Pause automatic updates globally</p>
              <p className="text-xs text-slate-500 mt-0.5">
                Emergency kill switch: stops automatic installs on launch while leaving manual
                checks available. Never bypasses SHA-256 verification.
              </p>
            </div>
            <input
              type="checkbox"
              checked={pauseAutoUpdate}
              onChange={(e) => setPauseAutoUpdate(e.target.checked)}
              className="mt-1 h-4 w-4 accent-amber-500 cursor-pointer"
            />
          </label>

          <label className="flex items-start justify-between gap-4 cursor-pointer">
            <div>
              <p className="text-sm text-slate-200">Default Studio to opaque window mode</p>
              <p className="text-xs text-slate-500 mt-0.5">
                Safe fallback when a specific Windows cumulative update causes acrylic flicker.
              </p>
            </div>
            <input
              type="checkbox"
              checked={disableAcrylic}
              onChange={(e) => setDisableAcrylic(e.target.checked)}
              className="mt-1 h-4 w-4 accent-violet-500 cursor-pointer"
            />
          </label>

          <div className="space-y-1.5 max-w-xs">
            <label htmlFor="recommended-version" className="text-xs text-slate-300 block">
              Recommended version (strict semver)
            </label>
            <input
              id="recommended-version"
              type="text"
              maxLength={SCHEMA_LIMITS.MAX_VERSION}
              value={recommendedVersion}
              onChange={(e) => setRecommendedVersion(e.target.value)}
              placeholder="0.1.5"
              className="w-full h-9 px-3 text-xs font-mono bg-[#0b0d14] border border-slate-800 rounded-lg text-slate-100 placeholder:text-slate-600 focus:outline-none focus:border-violet-500"
            />
          </div>
        </div>

        {formError && <p className="text-xs text-rose-400">{formError}</p>}

        <div className="pt-2 flex items-center justify-between gap-4">
          <span className="text-xs text-slate-500">
            {isDirty ? 'Unsaved changes' : 'In sync with Firestore'}
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={!isDirty || saving}
              onClick={() => {
                setBannerEnabled(config.banner_enabled);
                setBannerText(config.banner_text);
                setPauseAutoUpdate(config.pause_auto_update);
                setRecommendedVersion(config.recommended_version);
                setDisableAcrylic(config.disable_acrylic_default);
                setFormError(null);
              }}
              className="px-4 py-2 text-xs font-medium rounded-lg border border-slate-700 text-slate-300 hover:bg-slate-800 disabled:opacity-40 transition-colors cursor-pointer"
            >
              Reset
            </button>
            <button
              type="submit"
              disabled={!isDirty || saving}
              className="px-4 py-2 text-xs font-medium rounded-lg bg-violet-600 text-white hover:bg-violet-500 disabled:opacity-40 transition-colors cursor-pointer"
            >
              {saving ? 'Saving...' : 'Save configuration'}
            </button>
          </div>
        </div>
      </div>

      {confirmPauseModal && (
        <div
          className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-4"
          onClick={() => setConfirmPauseModal(false)}
        >
          <div
            className="w-full max-w-md border border-slate-700 bg-[#111420] rounded-xl p-6 space-y-4"
            onClick={(e) => e.stopPropagation()}
          >
            <h3 className="text-base font-semibold text-slate-100">
              Pause auto-updates globally?
            </h3>
            <p className="text-xs text-slate-400 leading-relaxed">
              Opt-in clients reading remote config will skip automatic update installation until
              you disable this switch again. Manual update checks inside Studio will remain
              available.
            </p>
            <div className="flex items-center justify-end gap-2 pt-2">
              <button
                type="button"
                onClick={() => setConfirmPauseModal(false)}
                className="px-4 py-2 text-xs font-medium rounded-lg border border-slate-700 text-slate-300 hover:bg-slate-800 cursor-pointer"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  setConfirmPauseModal(false);
                  void commitSave();
                }}
                className="px-4 py-2 text-xs font-medium rounded-lg bg-amber-600 text-white hover:bg-amber-500 cursor-pointer"
              >
                Confirm pause
              </button>
            </div>
          </div>
        </div>
      )}
    </form>
  );
}
