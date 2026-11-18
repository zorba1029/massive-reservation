"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import type { Session } from "@/lib/session";
import { signOut } from "@/lib/useSession";

export function Nav({ session }: { session: Session }) {
  const router = useRouter();
  return (
    <nav className="nav">
      <strong>강좌 예약</strong>
      <Link href="/">강좌 목록</Link>
      <Link href="/me">내 예약</Link>
      {session.isAdmin && <Link href="/admin">관리</Link>}
      <span className="nav-user">
        {session.name} (단지 {session.complexId})
      </span>
      <button
        type="button"
        onClick={() => {
          signOut();
          router.push("/login");
        }}
      >
        로그아웃
      </button>
    </nav>
  );
}
