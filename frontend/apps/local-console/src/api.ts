export interface MemoryUnit {
  id: string;
  pool: 'L1-Personal' | 'L1-Repo' | 'L2-Repo' | 'L2-Team' | 'L3-Org';
  memoryType: string;
  title: string;
  problem: string;
  rootCause?: string;
  solution: string;
  antiPattern?: string;
  tags: string[];
  scope: {
    userId: string;
    repoId?: string;
    pathGlobs: string[];
    symbols: string[];
    errorCodes: string[];
    techStack: string[];
  };
  trust: string;
  state: string;
  priority: string;
  version: number;
  hitCount: number;
  positiveFeedback: number;
  negativeFeedback: number;
  createdAt: string;
  updatedAt: string;
}

export interface DashboardPayload {
  brand: { nameZh: string; nameEn: string; slogan: string; philosophy: string };
  stats: {
    l1PersonalCount: number;
    l1RepoCount: number;
    newThisWeek: number;
    hitsThisWeek: number;
    pendingPromotions: number;
    l0EventsCount: number;
    vectorCount: number;
    dbSizeBytes: number;
    effectiveRate: number;
  };
  embedding: Record<string, unknown>;
  serverConnected: boolean;
}

const TOKEN_KEY = 'memoria_token';

export function bootstrapToken(): string {
  const m = window.location.hash.match(/token=([^&]+)/);
  if (m) {
    const tok = decodeURIComponent(m[1]);
    sessionStorage.setItem(TOKEN_KEY, tok);
    window.history.replaceState(null, '', window.location.pathname);
    return tok;
  }
  return sessionStorage.getItem(TOKEN_KEY) || '';
}

export function setStoredToken(token: string) {
  sessionStorage.setItem(TOKEN_KEY, token.trim());
}

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const token = sessionStorage.getItem(TOKEN_KEY) || '';
  const res = await fetch(`/local/v1${path}`, {
    ...init,
    headers: {
      'Content-Type': 'application/json',
      Authorization: `Bearer ${token}`,
      ...(init?.headers || {}),
    },
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error(data.error || `HTTP ${res.status}`);
  }
  return data as T;
}
