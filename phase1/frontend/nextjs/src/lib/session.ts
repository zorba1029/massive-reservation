// 로그인 상태. 브라우저의 세션 저장소에 둔다.
// 실험용 선택이다. 운영에서는 스크립트가 읽을 수 없는 쿠키(HttpOnly)를 권고한다.

const STORAGE_KEY = "reservation.session";

export type Session = {
  token: string;
  userId: number;
  complexId: number;
  name: string;
  isAdmin: boolean;
};

export function saveSession(session: Session): void {
  window.sessionStorage.setItem(STORAGE_KEY, JSON.stringify(session));
}

export function loadSession(): Session | null {
  if (typeof window === "undefined") return null;
  const raw = window.sessionStorage.getItem(STORAGE_KEY);
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as Partial<Session>;
    if (typeof parsed.token !== "string" || typeof parsed.userId !== "number") return null;
    return parsed as Session;
  } catch {
    return null;
  }
}

export function clearSession(): void {
  window.sessionStorage.removeItem(STORAGE_KEY);
}
