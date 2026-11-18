"use client";

import Link from "next/link";
import type { ReactNode } from "react";
import type { Session } from "@/lib/session";
import { useSession } from "@/lib/useSession";
import { Nav } from "./Nav";

/** 로그인한 사용자에게만 내용을 보여 준다. */
export function RequireSession({ children }: { children: (session: Session) => ReactNode }) {
  const session = useSession();
  if (!session) {
    return (
      <main className="page">
        <p>
          로그인이 필요합니다. <Link href="/login">로그인하기</Link>
        </p>
      </main>
    );
  }
  return (
    <>
      <Nav session={session} />
      <main className="page">{children(session)}</main>
    </>
  );
}
