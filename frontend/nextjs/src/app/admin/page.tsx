"use client";

import { useCallback, useEffect, useState } from "react";
import { RequireSession } from "@/components/RequireSession";
import { adminSetSchedule, adminStatus, ApiError, currentRound, messageFor, type AdminStatus } from "@/lib/api";
import type { Session } from "@/lib/session";

const MINUTE_MS = 60_000;
const DAY_MS = 24 * 60 * MINUTE_MS;

/** 현재 회차의 현황과 서버 시각을 읽는다. */
async function fetchStatus(token: string): Promise<{ status: AdminStatus; serverNowMs: number }> {
  const round = await currentRound(token);
  return { status: await adminStatus(token, round.round_id), serverNowMs: round.server_time_ms };
}

function AdminPanel({ session }: { session: Session }) {
  const [status, setStatus] = useState<AdminStatus | null>(null);
  const [serverNowMs, setServerNowMs] = useState(0);
  const [message, setMessage] = useState("");

  const load = useCallback(async () => {
    const result = await fetchStatus(session.token);
    setServerNowMs(result.serverNowMs);
    setStatus(result.status);
  }, [session.token]);

  useEffect(() => {
    let cancelled = false;
    fetchStatus(session.token)
      .then((result) => {
        if (cancelled) return;
        setServerNowMs(result.serverNowMs);
        setStatus(result.status);
      })
      .catch((cause) => {
        if (!cancelled) setMessage(messageFor(cause instanceof ApiError ? cause.code : "NETWORK"));
      });
    return () => {
      cancelled = true;
    };
  }, [session.token]);

  async function changeSchedule(openAtMs: number, closeAtMs: number) {
    if (!status) return;
    setMessage("");
    try {
      await adminSetSchedule(session.token, status.round_id, openAtMs, closeAtMs);
      setMessage("오픈·마감 시각을 바꿨습니다.");
      await load();
    } catch (cause) {
      setMessage(messageFor(cause instanceof ApiError ? cause.code : "NETWORK"));
    }
  }

  if (!session.isAdmin) return <p className="error">관리자만 볼 수 있습니다.</p>;
  if (!status) return <p>{message || "불러오는 중입니다."}</p>;

  const totalCapacity = status.classes.reduce((sum, item) => sum + item.capacity, 0);
  const totalReserved = status.classes.reduce((sum, item) => sum + item.reserved, 0);

  return (
    <>
      <h1>회차 관리</h1>
      {message && <p className="notice">{message}</p>}
      <p>
        오픈: {new Date(status.open_at_ms).toLocaleString("ko-KR")} · 마감:{" "}
        {new Date(status.close_at_ms).toLocaleString("ko-KR")}
      </p>
      <p className="actions">
        <button type="button" onClick={() => changeSchedule(serverNowMs - 1000, serverNowMs + 7 * DAY_MS)}>
          지금 오픈
        </button>
        <button type="button" onClick={() => changeSchedule(serverNowMs + MINUTE_MS, serverNowMs + 7 * DAY_MS)}>
          1분 뒤 오픈
        </button>
        <button type="button" onClick={() => load()}>
          새로 고침
        </button>
      </p>
      <p>
        확정 {totalReserved} / 정원 {totalCapacity}
      </p>
      <table>
        <thead>
          <tr>
            <th>반</th>
            <th>강좌</th>
            <th>확정</th>
            <th>정원</th>
          </tr>
        </thead>
        <tbody>
          {status.classes.map((item) => (
            <tr key={item.class_id}>
              <td>{item.class_id}</td>
              <td>{item.course_name}</td>
              <td>{item.reserved}</td>
              <td>{item.capacity}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

export default function AdminPage() {
  return <RequireSession>{(session) => <AdminPanel session={session} />}</RequireSession>;
}
