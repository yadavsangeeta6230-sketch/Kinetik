import { del } from '@vercel/blob';

const PROJECT_ID = process.env.VITE_FIREBASE_PROJECT_ID || 'gen-lang-client-0098076593';
const DATABASE_ID =
  process.env.VITE_FIREBASE_DATABASE_ID || 'ai-studio-m7wall-c805aa1d-496c-4277-bc4b-68d054047366';
const API_KEY = process.env.VITE_FIREBASE_API_KEY || 'AIzaSyAYMFYgIVSpvqOkblnNnGRF9oB411ZdduI';
const VERCEL_BLOB_REGEX = /^https:\/\/[a-z0-9-]+\.public\.blob\.vercel-storage\.com\/.+$/;

interface SimpleReq {
  method?: string;
  headers: Record<string, string | string[] | undefined>;
  body?: unknown;
}

interface SimpleRes {
  status: (code: number) => SimpleRes;
  json: (data: unknown) => void;
}

async function verifyFirebaseAdmin(authHeader: string | string[] | undefined): Promise<void> {
  const raw = Array.isArray(authHeader) ? authHeader[0] : authHeader;
  const token = raw?.startsWith('Bearer ') ? raw.slice(7).trim() : '';
  if (!token) throw new Error('Missing Firebase auth token');

  const lookupRes = await fetch(
    `https://identitytoolkit.googleapis.com/v1/accounts:lookup?key=${encodeURIComponent(API_KEY)}`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ idToken: token }),
    },
  );
  if (!lookupRes.ok) throw new Error('Invalid or expired sign-in session');
  const lookup = (await lookupRes.json()) as {
    users?: { localId?: string; emailVerified?: boolean }[];
  };
  const user = lookup.users?.[0];
  if (!user?.localId || !user.emailVerified) throw new Error('Verified email required');

  const adminRes = await fetch(
    `https://firestore.googleapis.com/v1/projects/${PROJECT_ID}/databases/${DATABASE_ID}/documents/admins/${encodeURIComponent(user.localId)}`,
    {
      method: 'GET',
      headers: { Authorization: `Bearer ${token}` },
    },
  );
  if (!adminRes.ok) throw new Error('Account is not an authorized admin');
}

export default async function handler(req: SimpleReq, res: SimpleRes): Promise<void> {
  if (req.method !== 'POST') {
    res.status(405).json({ error: 'Method not allowed' });
    return;
  }
  try {
    await verifyFirebaseAdmin(req.headers.authorization);
    const body = (typeof req.body === 'string' ? JSON.parse(req.body) : req.body) as {
      urls?: unknown;
    };
    const rawUrls = Array.isArray(body?.urls) ? body.urls : [];
    const safeUrls = rawUrls
      .filter((u): u is string => typeof u === 'string' && VERCEL_BLOB_REGEX.test(u))
      .slice(0, 4);
    if (safeUrls.length === 0) {
      res.status(200).json({ deleted: 0 });
      return;
    }
    await del(safeUrls);
    res.status(200).json({ deleted: safeUrls.length });
  } catch (err) {
    res.status(400).json({
      error: err instanceof Error ? err.message : 'Blob delete failed',
    });
  }
}
