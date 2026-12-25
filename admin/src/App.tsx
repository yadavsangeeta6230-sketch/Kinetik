import { useCallback, useEffect, useState } from 'react';
import {
  onAuthStateChanged,
  signInWithPopup,
  signOut,
  type User,
} from 'firebase/auth';
import type { QueryDocumentSnapshot } from 'firebase/firestore';
import {
  Activity,
  BarChart3,
  Check,
  Copy,
  FileWarning,
  LayoutGrid,
  LogOut,
  RefreshCw,
  SlidersHorizontal,
  Tag,
} from 'lucide-react';
import { auth, googleProvider, testConnection } from './firebase';
import {
  checkAdminAccess,
  deleteCatalogItem,
  deleteCrash,
  loadCatalog,
  loadCrashPage,
  loadOverviewMetrics,
  loadReleases,
  loadRemoteConfig,
  saveCatalogItem,
  saveRelease,
  saveRemoteConfig,
  updateCrashStatus,
  type OverviewMetrics,
} from './data';
import {
  PLATFORMS,
  platformLabel,
  type CatalogDoc,
  type CatalogInput,
  type CrashDoc,
  type CrashStatus,
  type Platform,
  type PlatformFilter,
  type ReleaseDoc,
  type RemoteConfigDoc,
  type Severity,
} from './schema';
import { OverviewView } from './components/OverviewView';
import { LogsView } from './components/LogsView';
import { InsightsView } from './components/InsightsView';
import { RemoteConfigView } from './components/RemoteConfigView';
import { ReleasesView } from './components/ReleasesView';
import { CatalogView } from './components/CatalogView';

type TabId = 'overview' | 'catalog' | 'logs' | 'insights' | 'config' | 'releases';

const NAV_ITEMS: Array<{ id: TabId; label: string; icon: typeof Activity }> = [
  { id: 'overview', label: 'Overview', icon: Activity },
  { id: 'catalog', label: 'Catalog', icon: LayoutGrid },
  { id: 'logs', label: 'Crash Logs', icon: FileWarning },
  { id: 'insights', label: 'Insights', icon: BarChart3 },
  { id: 'config', label: 'Remote Config', icon: SlidersHorizontal },
  { id: 'releases', label: 'Releases', icon: Tag },
];

export function App() {
  const [authReady, setAuthReady] = useState(false);
  const [user, setUser] = useState<User | null>(null);
  const [isAdmin, setIsAdmin] = useState<boolean | null>(null);
  const [authBusy, setAuthBusy] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);
  const [copiedUid, setCopiedUid] = useState(false);

  const [tab, setTab] = useState<TabId>('overview');
  const [platformFilter, setPlatformFilter] = useState<PlatformFilter>('all');
  const [toast, setToast] = useState<{ text: string; tone: 'ok' | 'err' } | null>(null);

  const [overview, setOverview] = useState<OverviewMetrics | null>(null);
  const [overviewLoading, setOverviewLoading] = useState(false);
  const [overviewError, setOverviewError] = useState<string | null>(null);

  const [crashes, setCrashes] = useState<CrashDoc[]>([]);
  const [crashCursor, setCrashCursor] = useState<QueryDocumentSnapshot | null>(null);
  const [crashHasMore, setCrashHasMore] = useState(false);
  const [crashesLoading, setCrashesLoading] = useState(false);
  const [crashesLoadingMore, setCrashesLoadingMore] = useState(false);
  const [crashesError, setCrashesError] = useState<string | null>(null);
  const [statusFilter, setStatusFilter] = useState<'all' | CrashStatus>('all');
  const [severityFilter, setSeverityFilter] = useState<'all' | Severity>('all');
  const [selectedCrash, setSelectedCrash] = useState<CrashDoc | null>(null);

  const [remoteConfig, setRemoteConfig] = useState<RemoteConfigDoc | null>(null);
  const [configLoading, setConfigLoading] = useState(false);
  const [configError, setConfigError] = useState<string | null>(null);

  const [releases, setReleases] = useState<Record<Platform, ReleaseDoc> | null>(null);
  const [releasesLoading, setReleasesLoading] = useState(false);
  const [releasesError, setReleasesError] = useState<string | null>(null);

  const [catalog, setCatalog] = useState<CatalogDoc[]>([]);
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [catalogError, setCatalogError] = useState<string | null>(null);

  const showToast = useCallback((text: string, tone: 'ok' | 'err' = 'ok') => {
    setToast({ text, tone });
    window.setTimeout(() => {
      setToast((prev) => (prev?.text === text ? null : prev));
    }, 3500);
  }, []);

  useEffect(() => {
    void testConnection();
    const unsub = onAuthStateChanged(auth, async (nextUser) => {
      setUser(nextUser);
      setAuthError(null);
      if (!nextUser) {
        setIsAdmin(null);
        setAuthReady(true);
        return;
      }
      if (!nextUser.emailVerified) {
        setIsAdmin(false);
        setAuthReady(true);
        return;
      }
      try {
        const allowed = await checkAdminAccess(nextUser.uid);
        setIsAdmin(allowed);
      } catch (err) {
        setIsAdmin(false);
        setAuthError(err instanceof Error ? err.message : String(err));
      } finally {
        setAuthReady(true);
      }
    });
    return unsub;
  }, []);

  const refreshOverview = useCallback(async () => {
    setOverviewLoading(true);
    setOverviewError(null);
    try {
      const data = await loadOverviewMetrics(platformFilter);
      setOverview(data);
    } catch (err) {
      setOverviewError(err instanceof Error ? err.message : String(err));
    } finally {
      setOverviewLoading(false);
    }
  }, [platformFilter]);

  const refreshCrashes = useCallback(async () => {
    setCrashesLoading(true);
    setCrashesError(null);
    try {
      const page = await loadCrashPage({
        platformFilter,
        statusFilter,
        severityFilter,
      });
      setCrashes(page.items);
      setCrashCursor(page.lastCursor);
      setCrashHasMore(page.hasMore);
    } catch (err) {
      setCrashesError(err instanceof Error ? err.message : String(err));
    } finally {
      setCrashesLoading(false);
    }
  }, [platformFilter, statusFilter, severityFilter]);

  const handleLoadMoreCrashes = useCallback(async () => {
    if (!crashCursor || crashesLoadingMore) return;
    setCrashesLoadingMore(true);
    try {
      const page = await loadCrashPage({
        platformFilter,
        statusFilter,
        severityFilter,
        cursor: crashCursor,
      });
      setCrashes((prev) => [...prev, ...page.items]);
      setCrashCursor(page.lastCursor);
      setCrashHasMore(page.hasMore);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'err');
    } finally {
      setCrashesLoadingMore(false);
    }
  }, [crashCursor, crashesLoadingMore, platformFilter, statusFilter, severityFilter, showToast]);

  const refreshRemoteConfig = useCallback(async () => {
    setConfigLoading(true);
    setConfigError(null);
    try {
      const data = await loadRemoteConfig();
      setRemoteConfig(data);
    } catch (err) {
      setConfigError(err instanceof Error ? err.message : String(err));
    } finally {
      setConfigLoading(false);
    }
  }, []);

  const refreshReleases = useCallback(async () => {
    setReleasesLoading(true);
    setReleasesError(null);
    try {
      const data = await loadReleases();
      setReleases(data);
    } catch (err) {
      setReleasesError(err instanceof Error ? err.message : String(err));
    } finally {
      setReleasesLoading(false);
    }
  }, []);

  const refreshCatalog = useCallback(async () => {
    setCatalogLoading(true);
    setCatalogError(null);
    try {
      const data = await loadCatalog();
      setCatalog(data);
    } catch (err) {
      setCatalogError(err instanceof Error ? err.message : String(err));
    } finally {
      setCatalogLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!authReady || !user || !isAdmin) return;
    if (tab === 'overview' || tab === 'insights') {
      void refreshOverview();
    } else if (tab === 'catalog') {
      void refreshCatalog();
    } else if (tab === 'logs') {
      void refreshCrashes();
    } else if (tab === 'config') {
      void refreshRemoteConfig();
    } else if (tab === 'releases') {
      void refreshReleases();
    }
  }, [
    authReady,
    user,
    isAdmin,
    tab,
    refreshOverview,
    refreshCatalog,
    refreshCrashes,
    refreshRemoteConfig,
    refreshReleases,
  ]);

  async function handleSignIn() {
    setAuthBusy(true);
    setAuthError(null);
    try {
      await signInWithPopup(auth, googleProvider);
    } catch (err) {
      setAuthError(err instanceof Error ? err.message : String(err));
    } finally {
      setAuthBusy(false);
    }
  }

  async function handleSignOut() {
    await signOut(auth);
    setOverview(null);
    setCrashes([]);
    setRemoteConfig(null);
    setReleases(null);
    setSelectedCrash(null);
  }

  async function handleUpdateCrashStatus(id: string, status: CrashStatus) {
    const existing =
      crashes.find((c) => c.id === id) ?? (selectedCrash?.id === id ? selectedCrash : null);
    const prevStatus = existing?.status;
    try {
      await updateCrashStatus(id, status);
      setCrashes((prev) => prev.map((c) => (c.id === id ? { ...c, status } : c)));
      setSelectedCrash((prev) => (prev?.id === id ? { ...prev, status } : prev));
      setOverview((prev) => {
        if (!prev) return prev;
        let nextOpenCount = prev.openCrashes;
        if (prevStatus && prevStatus !== status) {
          if (status === 'open') {
            nextOpenCount += 1;
          } else if (prevStatus === 'open') {
            nextOpenCount = Math.max(0, nextOpenCount - 1);
          }
        }
        let nextRecent: CrashDoc[] = prev.recentOpenCrashes.filter((c) => c.id !== id);
        if (status === 'open' && existing) {
          nextRecent = [{ ...existing, status: 'open' as const }, ...nextRecent].slice(0, 5);
        }
        return {
          ...prev,
          openCrashes: nextOpenCount,
          recentOpenCrashes: nextRecent,
        };
      });
      showToast(`Marked crash log as ${status}.`);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'err');
    }
  }

  async function handleDeleteCrash(id: string) {
    const existing =
      crashes.find((c) => c.id === id) ?? (selectedCrash?.id === id ? selectedCrash : null);
    try {
      await deleteCrash(id);
      setCrashes((prev) => prev.filter((c) => c.id !== id));
      setSelectedCrash((prev) => (prev?.id === id ? null : prev));
      setOverview((prev) => {
        if (!prev) return prev;
        const wasOpen =
          existing?.status === 'open' || prev.recentOpenCrashes.some((c) => c.id === id);
        return {
          ...prev,
          openCrashes: wasOpen ? Math.max(0, prev.openCrashes - 1) : prev.openCrashes,
          recentOpenCrashes: prev.recentOpenCrashes.filter((c) => c.id !== id),
        };
      });
      showToast('Deleted crash log.');
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'err');
    }
  }

  async function handleSaveRemoteConfig(input: {
    banner_enabled: boolean;
    banner_text: string;
    pause_auto_update: boolean;
    recommended_version: string;
    disable_acrylic_default: boolean;
  }) {
    await saveRemoteConfig(input);
    await refreshRemoteConfig();
    showToast('Saved remote configuration.');
  }

  async function handleSaveRelease(
    platform: Platform,
    input: { latest_version: string; release_url: string; notes_summary: string },
  ) {
    await saveRelease(platform, input);
    await refreshReleases();
    showToast(`Saved ${platformLabel(platform)} release info.`);
  }

  async function handleSaveCatalogItem(
    input: CatalogInput,
    existing?: CatalogDoc | null,
  ) {
    await saveCatalogItem(input, existing?.created_at ?? null);
    await refreshCatalog();
    showToast(existing ? `Updated "${input.title}".` : `Published "${input.title}".`);
  }

  async function handleDeleteCatalogItem(id: string) {
    try {
      await deleteCatalogItem(id);
      setCatalog((prev) => prev.filter((item) => item.id !== id));
      showToast('Deleted catalog wallpaper.');
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'err');
    }
  }

  function handleManualRefresh() {
    if (tab === 'overview' || tab === 'insights') {
      void refreshOverview();
    } else if (tab === 'catalog') {
      void refreshCatalog();
    } else if (tab === 'logs') {
      void refreshCrashes();
    } else if (tab === 'config') {
      void refreshRemoteConfig();
    } else {
      void refreshReleases();
    }
  }

  const isRefreshing =
    (tab === 'overview' || tab === 'insights')
      ? overviewLoading
      : tab === 'catalog'
        ? catalogLoading
        : tab === 'logs'
          ? crashesLoading
          : tab === 'config'
            ? configLoading
            : releasesLoading;

  if (!authReady) {
    return (
      <div className="min-h-screen bg-[#0b0d14] flex items-center justify-center">
        <p className="text-xs text-slate-400 font-mono">Checking session...</p>
      </div>
    );
  }

  if (!user) {
    return (
      <div className="min-h-screen bg-[#0b0d14] flex items-center justify-center p-6">
        <div className="w-full max-w-sm border border-slate-800 bg-[#10131e] rounded-xl p-7 space-y-6">
          <div className="space-y-1.5">
            <h1 className="text-lg font-semibold tracking-tight text-slate-100">
              M7Wallpaper Console
            </h1>
            <p className="text-xs text-slate-400 leading-relaxed">
              Sign in with your authorized maintainer Google account to review redacted crash logs
              and safe remote flags.
            </p>
          </div>
          {authError && (
            <p className="text-xs text-rose-400 font-mono break-words">{authError}</p>
          )}
          <button
            type="button"
            disabled={authBusy}
            onClick={handleSignIn}
            className="w-full h-10 rounded-lg bg-violet-600 text-sm font-medium text-white hover:bg-violet-500 disabled:opacity-50 transition-colors cursor-pointer"
          >
            {authBusy ? 'Signing in...' : 'Continue with Google'}
          </button>
          <p className="text-[11px] text-slate-500 leading-relaxed">
            Access is restricted via Firestore security rules and requires a verified email linked
            under the private <span className="font-mono">/admins/</span> collection.
          </p>
        </div>
      </div>
    );
  }

  if (!isAdmin) {
    return (
      <div className="min-h-screen bg-[#0b0d14] flex items-center justify-center p-6">
        <div className="w-full max-w-md border border-slate-800 bg-[#10131e] rounded-xl p-7 space-y-5">
          <div className="space-y-1.5">
            <h1 className="text-lg font-semibold tracking-tight text-slate-100">
              Admin access not enabled
            </h1>
            <p className="text-xs text-slate-400 leading-relaxed">
              This account is signed in but is not listed in the database{' '}
              <span className="font-mono">admins</span> collection yet, or the email is
              unverified. No diagnostic data has been fetched.
            </p>
          </div>
          <div className="p-3 rounded-lg border border-slate-800 bg-[#0b0d14] space-y-1.5">
            <div className="flex items-center justify-between text-[11px] text-slate-500">
              <span>Your Firebase Auth UID</span>
              <button
                type="button"
                onClick={async () => {
                  await navigator.clipboard.writeText(user.uid);
                  setCopiedUid(true);
                  window.setTimeout(() => setCopiedUid(false), 2000);
                }}
                className="inline-flex items-center gap-1 text-violet-400 hover:text-violet-300 cursor-pointer"
              >
                {copiedUid ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                {copiedUid ? 'Copied' : 'Copy'}
              </button>
            </div>
            <p className="text-xs font-mono text-slate-200 break-all">{user.uid}</p>
          </div>
          <p className="text-[11px] text-slate-500 leading-relaxed">
            First-time setup: in Firebase Console Firestore, create document{' '}
            <span className="font-mono">admins/&lt;your-uid&gt;</span> with field{' '}
            <span className="font-mono">enabled: true</span>, then refresh. This keeps your email
            and UID completely out of the public MIT repository.
          </p>
          {authError && (
            <p className="text-xs text-rose-400 font-mono break-words">{authError}</p>
          )}
          <div className="flex items-center gap-2 pt-1">
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="px-4 py-2 text-xs font-medium rounded-lg bg-violet-600 text-white hover:bg-violet-500 cursor-pointer"
            >
              Recheck access
            </button>
            <button
              type="button"
              onClick={handleSignOut}
              className="px-4 py-2 text-xs font-medium rounded-lg border border-slate-700 text-slate-300 hover:bg-slate-800 cursor-pointer"
            >
              Sign out
            </button>
          </div>
        </div>
      </div>
    );
  }

  const activeNav = NAV_ITEMS.find((item) => item.id === tab)!;

  return (
    <div className="min-h-screen bg-[#0b0d14] text-slate-100 flex">
      <aside className="w-60 shrink-0 border-r border-slate-800/80 bg-[#0d1019] flex flex-col justify-between">
        <div>
          <div className="h-14 px-5 flex items-center border-b border-slate-800/80">
            <span className="text-sm font-semibold tracking-tight text-slate-100 whitespace-nowrap">
              M7Wallpaper
            </span>
          </div>
          <nav className="p-3 space-y-1">
            {NAV_ITEMS.map(({ id, label, icon: Icon }) => {
              const active = tab === id;
              return (
                <button
                  key={id}
                  type="button"
                  onClick={() => setTab(id)}
                  className={`w-full h-9 px-3 rounded-lg text-xs font-medium flex items-center gap-2.5 transition-colors whitespace-nowrap shrink-0 cursor-pointer ${
                    active
                      ? 'bg-violet-500/15 text-violet-200'
                      : 'text-slate-400 hover:text-slate-200 hover:bg-slate-800/50'
                  }`}
                >
                  <Icon className="w-4 h-4 shrink-0" />
                  <span>{label}</span>
                </button>
              );
            })}
          </nav>
        </div>

        <div className="p-3 border-t border-slate-800/80 space-y-2">
          <div className="px-3 py-1.5">
            <p className="text-xs text-slate-200 truncate">
              {user.displayName || 'Maintainer'}
            </p>
            <p className="text-[11px] text-slate-500 font-mono truncate">{user.email}</p>
          </div>
          <button
            type="button"
            onClick={handleSignOut}
            className="w-full h-8 px-3 rounded-lg text-xs text-slate-400 hover:text-slate-100 hover:bg-slate-800/60 flex items-center gap-2 transition-colors whitespace-nowrap cursor-pointer"
          >
            <LogOut className="w-3.5 h-3.5" />
            <span>Sign out</span>
          </button>
        </div>
      </aside>

      <div className="flex-1 min-w-0 flex flex-col">
        <header className="h-14 px-6 border-b border-slate-800/80 bg-[#0d1019] flex items-center justify-between gap-6">
          <div className="text-xs text-slate-400 flex items-center gap-2 whitespace-nowrap min-w-0">
            <span>Console</span>
            <span aria-hidden="true">/</span>
            <span className="text-slate-100 font-medium">{activeNav.label}</span>
          </div>

          <div className="flex items-center gap-3 shrink-0">
            {(tab === 'overview' || tab === 'logs' || tab === 'insights') && (
              <div className="hidden sm:flex items-center gap-1 p-1 bg-[#0b0d14] border border-slate-800 rounded-lg">
                {(['all', ...PLATFORMS] as const).map((p) => (
                  <button
                    key={p}
                    type="button"
                    onClick={() => setPlatformFilter(p)}
                    className={`px-2.5 py-1 text-xs font-medium rounded-md transition-colors whitespace-nowrap shrink-0 cursor-pointer ${
                      platformFilter === p
                        ? 'bg-slate-800 text-slate-100'
                        : 'text-slate-400 hover:text-slate-200'
                    }`}
                  >
                    {p === 'all' ? 'All' : platformLabel(p)}
                  </button>
                ))}
              </div>
            )}

            <button
              type="button"
              disabled={isRefreshing}
              onClick={handleManualRefresh}
              className="h-8 px-3.5 rounded-lg border border-slate-700 text-xs font-medium text-slate-200 hover:bg-slate-800 inline-flex items-center gap-1.5 disabled:opacity-50 transition-colors whitespace-nowrap shrink-0 cursor-pointer"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${isRefreshing ? 'animate-spin' : ''}`} />
              <span>Refresh</span>
            </button>
          </div>
        </header>

        <main className="flex-1 p-6 max-w-6xl w-full mx-auto">
          {tab === 'overview' && (
            <OverviewView
              metrics={overview}
              loading={overviewLoading}
              error={overviewError}
              platformFilter={platformFilter}
              onRetry={() => void refreshOverview()}
              onOpenCrash={(crash) => {
                setSelectedCrash(crash);
                setTab('logs');
              }}
              onNavigateLogs={() => setTab('logs')}
            />
          )}

          {tab === 'catalog' && (
            <CatalogView
              items={catalog}
              loading={catalogLoading}
              error={catalogError}
              onRetry={() => void refreshCatalog()}
              onSave={handleSaveCatalogItem}
              onDelete={handleDeleteCatalogItem}
            />
          )}

          {tab === 'logs' && (
            <LogsView
              items={crashes}
              loading={crashesLoading}
              loadingMore={crashesLoadingMore}
              hasMore={crashHasMore}
              error={crashesError}
              statusFilter={statusFilter}
              severityFilter={severityFilter}
              selectedCrash={selectedCrash}
              onStatusFilterChange={setStatusFilter}
              onSeverityFilterChange={setSeverityFilter}
              onSelectCrash={setSelectedCrash}
              onLoadMore={() => void handleLoadMoreCrashes()}
              onRetry={() => void refreshCrashes()}
              onUpdateStatus={handleUpdateCrashStatus}
              onDelete={handleDeleteCrash}
            />
          )}

          {tab === 'insights' && (
            <InsightsView
              heartbeats={overview?.recentHeartbeats ?? []}
              loading={overviewLoading}
            />
          )}

          {tab === 'config' && (
            <RemoteConfigView
              config={remoteConfig}
              loading={configLoading}
              error={configError}
              onRetry={() => void refreshRemoteConfig()}
              onSave={handleSaveRemoteConfig}
            />
          )}

          {tab === 'releases' && (
            <ReleasesView
              releases={releases}
              loading={releasesLoading}
              error={releasesError}
              onRetry={() => void refreshReleases()}
              onSave={handleSaveRelease}
            />
          )}
        </main>
      </div>

      {toast && (
        <div
          role="status"
          className={`fixed bottom-5 right-5 z-50 px-4 py-2.5 rounded-lg border text-xs font-medium ${
            toast.tone === 'err'
              ? 'bg-rose-950/90 border-rose-800 text-rose-200'
              : 'bg-[#121623] border-slate-700 text-slate-100'
          }`}
        >
          {toast.text}
        </div>
      )}
    </div>
  );
}
