const JWT_KEY = 'memoria_ent_jwt';

export function getJwt(): string {
  return sessionStorage.getItem(JWT_KEY) || '';
}

export function setJwt(token: string) {
  sessionStorage.setItem(JWT_KEY, token.trim());
}

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`/api/v1${path}`, {
    ...init,
    headers: {
      'Content-Type': 'application/json',
      Authorization: `Bearer ${getJwt()}`,
      ...(init?.headers || {}),
    },
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error(data.error || `HTTP ${res.status}`);
  }
  return data as T;
}
