import {
  Timestamp,
  collection,
  deleteDoc,
  doc,
  documentId,
  getCountFromServer,
  getDoc,
  getDocs,
  limit,
  orderBy,
  query,
  serverTimestamp,
  setDoc,
  startAfter,
  updateDoc,
  where,
  type QueryConstraint,
  type QueryDocumentSnapshot,
} from 'firebase/firestore';
import { db, handleFirestoreError, OperationType } from './firebase';
import {
  CATALOG_PLATFORMS,
  DEFAULT_REMOTE_CONFIG,
  PLATFORMS,
  SCHEMA_LIMITS,
  emptyRelease,
  validateCatalogInput,
  validateReleaseInput,
  validateRemoteConfigInput,
  type CatalogDoc,
  type CatalogInput,
  type CatalogKind,
  type CatalogPlatform,
  type CrashDoc,
  type CrashStatus,
  type HeartbeatDoc,
  type Platform,
  type PlatformFilter,
  type ReleaseDoc,
  type RemoteConfigDoc,
  type Severity,
} from './schema';

export async function checkAdminAccess(uid: string): Promise<boolean> {
  const path = `admins/${uid}`;
  try {
    const snap = await getDoc(doc(db, 'admins', uid));
    return snap.exists();
  } catch (error) {
    const msg = error instanceof Error ? error.message : String(error);
    if (
      msg.toLowerCase().includes('missing or insufficient permissions') ||
      msg.toLowerCase().includes('permission-denied')
    ) {
      return false;
    }
    handleFirestoreError(error, OperationType.GET, path);
  }
}

export interface OverviewMetrics {
  active24h: number;
  heartbeats7d: number;
  openCrashes: number;
  crashes24h: number;
  platformCounts: Record<Platform, number>;
  versionCounts: Array<{ version: string; count: number }>;
  recentOpenCrashes: CrashDoc[];
  recentHeartbeats: HeartbeatDoc[];
}

function mapHeartbeat(snap: QueryDocumentSnapshot): HeartbeatDoc {
  const d = snap.data();
  return {
    id: snap.id,
    install_hash: String(d.install_hash ?? ''),
    platform: d.platform as Platform,
    version: String(d.version ?? '0.0.0'),
    os_family: String(d.os_family ?? 'Unknown'),
    os_build: String(d.os_build ?? 'Unknown'),
    arch: d.arch ?? 'unknown',
    gpu_vendor: d.gpu_vendor ?? 'unknown',
    gpu_backend: d.gpu_backend ?? 'unknown',
    display_count: Number(d.display_count ?? 0),
    primary_res: String(d.primary_res ?? 'unknown'),
    fps_mode: d.fps_mode ?? 'unknown',
    scaling_mode: d.scaling_mode ?? 'unknown',
    audio_reactive: Boolean(d.audio_reactive),
    has_video: Boolean(d.has_video),
    has_shader: Boolean(d.has_shader),
    created_at: d.created_at instanceof Timestamp ? d.created_at : null,
  };
}

function mapCrash(snap: QueryDocumentSnapshot): CrashDoc {
  const d = snap.data();
  return {
    id: snap.id,
    signature_hash: String(d.signature_hash ?? ''),
    platform: d.platform as Platform,
    version: String(d.version ?? '0.0.0'),
    severity: (d.severity as Severity) ?? 'ERROR',
    source: d.source ?? 'studio',
    message: String(d.message ?? ''),
    os_build: String(d.os_build ?? 'Unknown'),
    gpu_vendor: d.gpu_vendor ?? 'unknown',
    gpu_backend: d.gpu_backend ?? 'unknown',
    display_count: Number(d.display_count ?? 0),
    status: (d.status as CrashStatus) ?? 'open',
    created_at: d.created_at instanceof Timestamp ? d.created_at : null,
  };
}

export async function loadOverviewMetrics(
  platformFilter: PlatformFilter,
): Promise<OverviewMetrics> {
  const now = Date.now();
  const since24h = Timestamp.fromMillis(now - 24 * 60 * 60 * 1000);
  const since7d = Timestamp.fromMillis(now - 7 * 24 * 60 * 60 * 1000);

  const platformConstraint: QueryConstraint[] =
    platformFilter === 'all'
      ? [where('platform', 'in', [...PLATFORMS])]
      : [where('platform', '==', platformFilter)];

  try {
    const [active24hSnap, heartbeats7dSnap, openCrashesSnap, crashes24hSnap] =
      await Promise.all([
        getCountFromServer(
          query(
            collection(db, 'heartbeats'),
            ...platformConstraint,
            where('created_at', '>=', since24h),
          ),
        ),
        getCountFromServer(
          query(
            collection(db, 'heartbeats'),
            ...platformConstraint,
            where('created_at', '>=', since7d),
          ),
        ),
        getCountFromServer(
          query(
            collection(db, 'crashes'),
            ...platformConstraint,
            where('status', '==', 'open'),
          ),
        ),
        getCountFromServer(
          query(
            collection(db, 'crashes'),
            ...platformConstraint,
            where('created_at', '>=', since24h),
          ),
        ),
      ]);

    const recentHeartbeatsQuery = query(
      collection(db, 'heartbeats'),
      ...platformConstraint,
      orderBy('created_at', 'desc'),
      orderBy(documentId(), 'desc'),
      limit(SCHEMA_LIMITS.MAX_INSIGHTS_SAMPLE),
    );
    const recentOpenQuery = query(
      collection(db, 'crashes'),
      ...platformConstraint,
      where('status', '==', 'open'),
      orderBy('created_at', 'desc'),
      orderBy(documentId(), 'desc'),
      limit(8),
    );

    const [hbSnap, crashSnap] = await Promise.all([
      getDocs(recentHeartbeatsQuery),
      getDocs(recentOpenQuery),
    ]);

    const recentHeartbeats = hbSnap.docs.map(mapHeartbeat);
    const recentOpenCrashes = crashSnap.docs.map(mapCrash);

    const platformCounts: Record<Platform, number> = {
      windows: 0,
      linux: 0,
      android: 0,
    };
    const versionMap = new Map<string, number>();

    for (const hb of recentHeartbeats) {
      if (hb.platform in platformCounts) {
        platformCounts[hb.platform] += 1;
      }
      versionMap.set(hb.version, (versionMap.get(hb.version) ?? 0) + 1);
    }

    const versionCounts = Array.from(versionMap.entries())
      .map(([version, count]) => ({ version, count }))
      .sort((a, b) => b.count - a.count)
      .slice(0, 6);

    return {
      active24h: active24hSnap.data().count,
      heartbeats7d: heartbeats7dSnap.data().count,
      openCrashes: openCrashesSnap.data().count,
      crashes24h: crashes24hSnap.data().count,
      platformCounts,
      versionCounts,
      recentOpenCrashes,
      recentHeartbeats,
    };
  } catch (error) {
    handleFirestoreError(error, OperationType.LIST, 'heartbeats / crashes');
  }
}

export interface CrashPageResult {
  items: CrashDoc[];
  lastCursor: QueryDocumentSnapshot | null;
  hasMore: boolean;
}

export async function loadCrashPage(params: {
  platformFilter: PlatformFilter;
  statusFilter: 'all' | CrashStatus;
  severityFilter: 'all' | Severity;
  cursor?: QueryDocumentSnapshot | null;
}): Promise<CrashPageResult> {
  const constraints: QueryConstraint[] = [];
  if (params.platformFilter === 'all') {
    constraints.push(where('platform', 'in', [...PLATFORMS]));
  } else {
    constraints.push(where('platform', '==', params.platformFilter));
  }
  if (params.statusFilter !== 'all') {
    constraints.push(where('status', '==', params.statusFilter));
  }
  if (params.severityFilter !== 'all') {
    constraints.push(where('severity', '==', params.severityFilter));
  }
  constraints.push(orderBy('created_at', 'desc'));
  constraints.push(orderBy(documentId(), 'desc'));
  if (params.cursor) {
    constraints.push(startAfter(params.cursor));
  }
  constraints.push(limit(SCHEMA_LIMITS.PAGE_SIZE));

  try {
    const snap = await getDocs(query(collection(db, 'crashes'), ...constraints));
    const items = snap.docs.map(mapCrash);
    return {
      items,
      lastCursor: snap.docs.length > 0 ? snap.docs[snap.docs.length - 1] : null,
      hasMore: snap.docs.length === SCHEMA_LIMITS.PAGE_SIZE,
    };
  } catch (error) {
    handleFirestoreError(error, OperationType.LIST, 'crashes');
  }
}

export async function updateCrashStatus(
  id: string,
  status: CrashStatus,
): Promise<void> {
  const path = `crashes/${id}`;
  try {
    await updateDoc(doc(db, 'crashes', id), { status });
  } catch (error) {
    handleFirestoreError(error, OperationType.UPDATE, path);
  }
}

export async function deleteCrash(id: string): Promise<void> {
  const path = `crashes/${id}`;
  try {
    await deleteDoc(doc(db, 'crashes', id));
  } catch (error) {
    handleFirestoreError(error, OperationType.DELETE, path);
  }
}

export async function loadRemoteConfig(): Promise<RemoteConfigDoc> {
  const path = 'config/global';
  try {
    const snap = await getDoc(doc(db, 'config', 'global'));
    if (!snap.exists()) {
      return DEFAULT_REMOTE_CONFIG;
    }
    const d = snap.data();
    return {
      banner_enabled: Boolean(d.banner_enabled),
      banner_text: String(d.banner_text ?? ''),
      pause_auto_update: Boolean(d.pause_auto_update),
      recommended_version: String(d.recommended_version ?? ''),
      disable_acrylic_default: Boolean(d.disable_acrylic_default),
      updated_at: d.updated_at instanceof Timestamp ? d.updated_at : null,
    };
  } catch (error) {
    handleFirestoreError(error, OperationType.GET, path);
  }
}

export async function saveRemoteConfig(input: {
  banner_enabled: boolean;
  banner_text: string;
  pause_auto_update: boolean;
  recommended_version: string;
  disable_acrylic_default: boolean;
}): Promise<void> {
  const validationError = validateRemoteConfigInput(input);
  if (validationError) {
    throw new Error(validationError);
  }
  const path = 'config/global';
  try {
    await setDoc(doc(db, 'config', 'global'), {
      banner_enabled: input.banner_enabled,
      banner_text: input.banner_text.trim(),
      pause_auto_update: input.pause_auto_update,
      recommended_version: input.recommended_version.trim(),
      disable_acrylic_default: input.disable_acrylic_default,
      updated_at: serverTimestamp(),
    });
  } catch (error) {
    handleFirestoreError(error, OperationType.WRITE, path);
  }
}

export async function loadReleases(): Promise<Record<Platform, ReleaseDoc>> {
  const out: Record<Platform, ReleaseDoc> = {
    windows: emptyRelease('windows'),
    linux: emptyRelease('linux'),
    android: emptyRelease('android'),
  };
  try {
    const snaps = await Promise.all(
      PLATFORMS.map((p) => getDoc(doc(db, 'releases', p))),
    );
    PLATFORMS.forEach((platform, idx) => {
      const snap = snaps[idx];
      if (snap.exists()) {
        const d = snap.data();
        out[platform] = {
          platform,
          latest_version: String(d.latest_version ?? ''),
          release_url: String(d.release_url ?? ''),
          notes_summary: String(d.notes_summary ?? ''),
          updated_at: d.updated_at instanceof Timestamp ? d.updated_at : null,
        };
      }
    });
    return out;
  } catch (error) {
    handleFirestoreError(error, OperationType.GET, 'releases');
  }
}

export async function saveRelease(
  platform: Platform,
  input: {
    latest_version: string;
    release_url: string;
    notes_summary: string;
  },
): Promise<void> {
  const validationError = validateReleaseInput(input);
  if (validationError) {
    throw new Error(validationError);
  }
  const path = `releases/${platform}`;
  try {
    await setDoc(doc(db, 'releases', platform), {
      platform,
      latest_version: input.latest_version.trim(),
      release_url: input.release_url.trim(),
      notes_summary: input.notes_summary.trim(),
      updated_at: serverTimestamp(),
    });
  } catch (error) {
    handleFirestoreError(error, OperationType.WRITE, path);
  }
}

function mapCatalog(snap: QueryDocumentSnapshot): CatalogDoc {
  const d = snap.data();
  const rawTags = Array.isArray(d.tags) ? d.tags : [];
  return {
    id: snap.id,
    title: String(d.title ?? ''),
    kind: (d.kind === 'shader' ? 'shader' : 'video') as CatalogKind,
    platform: CATALOG_PLATFORMS.includes(d.platform as CatalogPlatform)
      ? (d.platform as CatalogPlatform)
      : 'all',
    resolution: String(d.resolution ?? 'unknown'),
    size_bytes: Number(d.size_bytes ?? 0),
    sha256: String(d.sha256 ?? '').toLowerCase(),
    download_url: String(d.download_url ?? ''),
    thumb_url: String(d.thumb_url ?? ''),
    tags: rawTags
      .map((t) => String(t).trim())
      .filter((t) => t.length > 0)
      .slice(0, SCHEMA_LIMITS.MAX_CATALOG_TAGS),
    featured: Boolean(d.featured),
    enabled: Boolean(d.enabled),
    created_at: d.created_at instanceof Timestamp ? d.created_at : null,
    updated_at: d.updated_at instanceof Timestamp ? d.updated_at : null,
  };
}

export async function loadCatalog(): Promise<CatalogDoc[]> {
  try {
    const q = query(
      collection(db, 'catalog'),
      orderBy('updated_at', 'desc'),
      limit(100),
    );
    const snap = await getDocs(q);
    return snap.docs.map(mapCatalog);
  } catch (error) {
    handleFirestoreError(error, OperationType.LIST, 'catalog');
  }
}

export async function saveCatalogItem(
  input: CatalogInput,
  existingCreatedAt?: Timestamp | null,
): Promise<void> {
  const err = validateCatalogInput(input);
  if (err) {
    throw new Error(err);
  }
  const id = input.id.trim();
  const path = `catalog/${id}`;
  const cleanTags = input.tags
    .map((t) => t.trim().slice(0, 24))
    .filter((t) => t.length > 0)
    .slice(0, SCHEMA_LIMITS.MAX_CATALOG_TAGS);
  try {
    const ref = doc(db, 'catalog', id);
    let preservedCreatedAt = existingCreatedAt ?? null;
    if (!preservedCreatedAt) {
      const existingSnap = await getDoc(ref);
      if (existingSnap.exists()) {
        const raw = existingSnap.data()?.created_at;
        if (raw instanceof Timestamp) {
          preservedCreatedAt = raw;
        }
      }
    }
    if (preservedCreatedAt) {
      await updateDoc(ref, {
        title: input.title.trim(),
        kind: input.kind,
        platform: input.platform,
        resolution: input.resolution.trim(),
        size_bytes: input.size_bytes,
        sha256: input.sha256.trim().toLowerCase(),
        download_url: input.download_url.trim(),
        thumb_url: input.thumb_url.trim(),
        tags: cleanTags,
        featured: input.featured,
        enabled: input.enabled,
        created_at: preservedCreatedAt,
        updated_at: serverTimestamp(),
      });
    } else {
      await setDoc(ref, {
        title: input.title.trim(),
        kind: input.kind,
        platform: input.platform,
        resolution: input.resolution.trim(),
        size_bytes: input.size_bytes,
        sha256: input.sha256.trim().toLowerCase(),
        download_url: input.download_url.trim(),
        thumb_url: input.thumb_url.trim(),
        tags: cleanTags,
        featured: input.featured,
        enabled: input.enabled,
        created_at: serverTimestamp(),
        updated_at: serverTimestamp(),
      });
    }
  } catch (error) {
    handleFirestoreError(error, OperationType.WRITE, path);
  }
}

export async function deleteCatalogItem(id: string): Promise<void> {
  const path = `catalog/${id}`;
  try {
    await deleteDoc(doc(db, 'catalog', id));
  } catch (error) {
    handleFirestoreError(error, OperationType.DELETE, path);
  }
}
