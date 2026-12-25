import type { Timestamp } from 'firebase/firestore';

export const PLATFORMS = ['windows', 'linux', 'android'] as const;
export type Platform = (typeof PLATFORMS)[number];
export type PlatformFilter = 'all' | Platform;

export const SEVERITIES = ['PANIC', 'ERROR', 'WARN'] as const;
export type Severity = (typeof SEVERITIES)[number];

export const CRASH_STATUSES = ['open', 'resolved', 'ignored'] as const;
export type CrashStatus = (typeof CRASH_STATUSES)[number];

export const CRASH_SOURCES = ['daemon', 'studio', 'android', 'linux'] as const;
export type CrashSource = (typeof CRASH_SOURCES)[number];

export const GPU_VENDORS = [
  'nvidia',
  'amd',
  'intel',
  'qualcomm',
  'arm_mali',
  'apple',
  'software',
  'other',
  'unknown',
] as const;
export type GpuVendor = (typeof GPU_VENDORS)[number];

export const GPU_BACKENDS = [
  'dx12',
  'vulkan',
  'gles',
  'warp',
  'other',
  'unknown',
] as const;
export type GpuBackend = (typeof GPU_BACKENDS)[number];

export const ARCHES = ['x86_64', 'aarch64', 'x86', 'arm', 'unknown'] as const;
export type Arch = (typeof ARCHES)[number];

export const CATALOG_KINDS = ['video', 'shader'] as const;
export type CatalogKind = (typeof CATALOG_KINDS)[number];

export const CATALOG_PLATFORMS = [
  'all',
  'desktop',
  'windows',
  'linux',
  'android',
  'mobile',
] as const;
export type CatalogPlatform = (typeof CATALOG_PLATFORMS)[number];

export function catalogPlatformLabel(platform: CatalogPlatform): string {
  switch (platform) {
    case 'all':
      return 'All Devices';
    case 'desktop':
      return 'Desktop (Win + Linux)';
    case 'windows':
      return 'Windows Only';
    case 'linux':
      return 'Linux Only';
    case 'android':
      return 'Android Only';
    case 'mobile':
      return 'Android (Mobile)';
  }
}

export const FPS_MODES = ['auto', '30', '60', 'unknown'] as const;
export type FpsMode = (typeof FPS_MODES)[number];

export const SCALING_MODES = [
  'fill',
  'fit',
  'stretch',
  'span',
  'unknown',
] as const;
export type ScalingMode = (typeof SCALING_MODES)[number];

// Verbatim limits mirrored from firebase-blueprint.json & firestore.rules.
export const SCHEMA_LIMITS = {
  MAX_BANNER_TEXT: 140,
  MAX_CRASH_MESSAGE: 400,
  MAX_NOTES_SUMMARY: 280,
  MAX_RELEASE_URL: 200,
  MAX_VERSION: 16,
  MAX_CATALOG_TITLE: 80,
  MAX_CATALOG_RES: 24,
  MAX_CATALOG_URL: 300,
  MAX_CATALOG_BYTES: 262_144_000,
  MAX_CATALOG_TAGS: 8,
  PAGE_SIZE: 50,
  MAX_INSIGHTS_SAMPLE: 250,
} as const;

export const OPTIONAL_SEMVER_REGEX = /^([0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3})?$/;
export const RELEASE_URL_REGEX =
  /^(https:\/\/github\.com\/aamir-dev7\/M7Wall(\/.*)?)?$/;
export const CATALOG_RESOLUTION_REGEX = /^(unknown|[0-9]{1,5}x[0-9]{1,5})$/;
export const SHA256_HEX_REGEX = /^[a-f0-9]{64}$/;
export const CATALOG_DOWNLOAD_URL_REGEX =
  /^https:\/\/[a-z0-9-]+\.public\.blob\.vercel-storage\.com\/.+$/;
export const CATALOG_THUMB_URL_REGEX =
  /^(|https:\/\/[a-z0-9-]+\.public\.blob\.vercel-storage\.com\/.+)$/;
export const CATALOG_ID_REGEX = /^[a-zA-Z0-9_-]{1,128}$/;

export interface HeartbeatDoc {
  id: string;
  install_hash: string;
  platform: Platform;
  version: string;
  os_family: string;
  os_build: string;
  arch: Arch;
  gpu_vendor: GpuVendor;
  gpu_backend: GpuBackend;
  display_count: number;
  primary_res: string;
  fps_mode: FpsMode;
  scaling_mode: ScalingMode;
  audio_reactive: boolean;
  has_video: boolean;
  has_shader: boolean;
  created_at: Timestamp | null;
}

export interface CrashDoc {
  id: string;
  signature_hash: string;
  platform: Platform;
  version: string;
  severity: Severity;
  source: CrashSource;
  message: string;
  os_build: string;
  gpu_vendor: GpuVendor;
  gpu_backend: GpuBackend;
  display_count: number;
  status: CrashStatus;
  created_at: Timestamp | null;
}

export interface RemoteConfigDoc {
  banner_enabled: boolean;
  banner_text: string;
  pause_auto_update: boolean;
  recommended_version: string;
  disable_acrylic_default: boolean;
  updated_at: Timestamp | null;
}

export interface ReleaseDoc {
  platform: Platform;
  latest_version: string;
  release_url: string;
  notes_summary: string;
  updated_at: Timestamp | null;
}

export interface CatalogDoc {
  id: string;
  title: string;
  kind: CatalogKind;
  platform: CatalogPlatform;
  resolution: string;
  size_bytes: number;
  sha256: string;
  download_url: string;
  thumb_url: string;
  tags: string[];
  featured: boolean;
  enabled: boolean;
  created_at: Timestamp | null;
  updated_at: Timestamp | null;
}

export interface CatalogInput {
  id: string;
  title: string;
  kind: CatalogKind;
  platform: CatalogPlatform;
  resolution: string;
  size_bytes: number;
  sha256: string;
  download_url: string;
  thumb_url: string;
  tags: string[];
  featured: boolean;
  enabled: boolean;
}

export const DEFAULT_REMOTE_CONFIG: RemoteConfigDoc = {
  banner_enabled: false,
  banner_text: '',
  pause_auto_update: false,
  recommended_version: '',
  disable_acrylic_default: false,
  updated_at: null,
};

export function emptyRelease(platform: Platform): ReleaseDoc {
  return {
    platform,
    latest_version: '',
    release_url: '',
    notes_summary: '',
    updated_at: null,
  };
}

export function platformLabel(platform: Platform | PlatformFilter): string {
  switch (platform) {
    case 'all':
      return 'All Platforms';
    case 'windows':
      return 'Windows';
    case 'linux':
      return 'Linux';
    case 'android':
      return 'Android';
  }
}

export function formatTimestamp(ts: Timestamp | null): string {
  if (!ts) return '—';
  const date = ts.toDate();
  return date.toISOString().replace('T', ' ').slice(0, 16) + ' UTC';
}

export function formatRelativeTime(ts: Timestamp | null): string {
  if (!ts) return '—';
  const diffSec = Math.max(0, Math.floor((Date.now() - ts.toMillis()) / 1000));
  if (diffSec < 60) return `${diffSec}s ago`;
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 48) return `${diffHr}h ago`;
  return `${Math.floor(diffHr / 24)}d ago`;
}

export function validateRemoteConfigInput(input: {
  banner_enabled: boolean;
  banner_text: string;
  pause_auto_update: boolean;
  recommended_version: string;
  disable_acrylic_default: boolean;
}): string | null {
  if (input.banner_text.length > SCHEMA_LIMITS.MAX_BANNER_TEXT) {
    return `Banner text must be ${SCHEMA_LIMITS.MAX_BANNER_TEXT} characters or fewer.`;
  }
  if (input.banner_enabled && input.banner_text.trim().length === 0) {
    return 'Enter banner text before enabling the banner.';
  }
  if (
    input.recommended_version.length > SCHEMA_LIMITS.MAX_VERSION ||
    !OPTIONAL_SEMVER_REGEX.test(input.recommended_version)
  ) {
    return 'Recommended version must be empty or strict semver (e.g. 0.1.5).';
  }
  return null;
}

export function validateReleaseInput(input: {
  latest_version: string;
  release_url: string;
  notes_summary: string;
}): string | null {
  if (
    input.latest_version.length > SCHEMA_LIMITS.MAX_VERSION ||
    !OPTIONAL_SEMVER_REGEX.test(input.latest_version)
  ) {
    return 'Latest version must be empty or strict semver (e.g. 0.1.5).';
  }
  if (
    input.release_url.length > SCHEMA_LIMITS.MAX_RELEASE_URL ||
    !RELEASE_URL_REGEX.test(input.release_url)
  ) {
    return 'Release URL must be empty or point to https://github.com/aamir-dev7/M7Wall/...';
  }
  if (input.notes_summary.length > SCHEMA_LIMITS.MAX_NOTES_SUMMARY) {
    return `Notes summary must be ${SCHEMA_LIMITS.MAX_NOTES_SUMMARY} characters or fewer.`;
  }
  return null;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function validateCatalogInput(input: CatalogInput): string | null {
  const id = input.id.trim();
  if (!CATALOG_ID_REGEX.test(id)) {
    return 'ID must be 1–128 characters using letters, numbers, "-" or "_".';
  }
  const title = input.title.trim();
  if (title.length < 1 || title.length > SCHEMA_LIMITS.MAX_CATALOG_TITLE) {
    return `Title must be 1–${SCHEMA_LIMITS.MAX_CATALOG_TITLE} characters.`;
  }
  if (!CATALOG_KINDS.includes(input.kind)) {
    return 'Kind must be video or shader.';
  }
  if (!CATALOG_PLATFORMS.includes(input.platform)) {
    return 'Platform must be all, desktop, windows, linux, android, or mobile.';
  }
  const res = input.resolution.trim();
  if (
    res.length < 1 ||
    res.length > SCHEMA_LIMITS.MAX_CATALOG_RES ||
    !CATALOG_RESOLUTION_REGEX.test(res)
  ) {
    return 'Resolution must be "unknown" or WxH (e.g. 1920x1080).';
  }
  if (
    !Number.isInteger(input.size_bytes) ||
    input.size_bytes < 1 ||
    input.size_bytes > SCHEMA_LIMITS.MAX_CATALOG_BYTES
  ) {
    return `Size must be between 1 and ${SCHEMA_LIMITS.MAX_CATALOG_BYTES} bytes (250 MB max).`;
  }
  const hash = input.sha256.trim().toLowerCase();
  if (!SHA256_HEX_REGEX.test(hash)) {
    return 'SHA-256 must be exactly 64 hex characters.';
  }
  const dl = input.download_url.trim();
  if (dl.length > SCHEMA_LIMITS.MAX_CATALOG_URL || !CATALOG_DOWNLOAD_URL_REGEX.test(dl)) {
    return 'Download URL must point to Vercel Blob storage.';
  }
  const thumb = input.thumb_url.trim();
  if (thumb.length > SCHEMA_LIMITS.MAX_CATALOG_URL || !CATALOG_THUMB_URL_REGEX.test(thumb)) {
    return 'Thumbnail URL must be empty or point to Vercel Blob storage.';
  }
  if (input.tags.length > SCHEMA_LIMITS.MAX_CATALOG_TAGS) {
    return `Maximum ${SCHEMA_LIMITS.MAX_CATALOG_TAGS} tags allowed.`;
  }
  return null;
}

export function buildGitHubIssueMarkdown(crash: CrashDoc): string {
  return [
    `### [${crash.severity}] ${crash.platform} v${crash.version} (${crash.source})`,
    '',
    `- **Signature:** \`${crash.signature_hash.slice(0, 16)}\``,
    `- **OS Build:** \`${crash.os_build}\``,
    `- **GPU:** \`${crash.gpu_vendor}\` / \`${crash.gpu_backend}\``,
    `- **Displays:** ${crash.display_count}`,
    `- **First Seen:** ${formatTimestamp(crash.created_at)}`,
    '',
    '#### Redacted Message',
    '```text',
    crash.message,
    '```',
  ].join('\n');
}
