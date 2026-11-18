"use client";

import { useSyncExternalStore } from "react";
import { clearSession, loadSession, saveSession, type Session } from "./session";

// 세션 저장소의 값을 React가 구독할 수 있게 한다. 같은 내용이면 같은 객체를 돌려줘야 하므로 한 번 읽은 값을 기억한다.
const CHANGE_EVENT = "reservation-session-change";
let cachedRaw: string | null = null;
let cachedSession: Session | null = null;

function subscribe(onChange: () => void): () => void {
  window.addEventListener(CHANGE_EVENT, onChange);
  window.addEventListener("storage", onChange);
  return () => {
    window.removeEventListener(CHANGE_EVENT, onChange);
    window.removeEventListener("storage", onChange);
  };
}

function snapshot(): Session | null {
  const session = loadSession();
  const raw = session ? JSON.stringify(session) : null;
  if (raw !== cachedRaw) {
    cachedRaw = raw;
    cachedSession = session;
  }
  return cachedSession;
}

/** 로그인 상태. 서버에서 그릴 때와 로그인 전에는 null이다. */
export function useSession(): Session | null {
  return useSyncExternalStore(subscribe, snapshot, () => null);
}

export function signIn(session: Session): void {
  saveSession(session);
  window.dispatchEvent(new Event(CHANGE_EVENT));
}

export function signOut(): void {
  clearSession();
  window.dispatchEvent(new Event(CHANGE_EVENT));
}
