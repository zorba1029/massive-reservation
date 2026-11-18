"use client";

import { useCallback, useEffect, useState } from "react";
import { RequireSession } from "@/components/RequireSession";
import { ApiError, cancel, messageFor, myReservations, newIdempotencyKey, type Reservation } from "@/lib/api";
import { formatDays, formatTime } from "@/lib/schedule";
import type { Session } from "@/lib/session";
import { signOut } from "@/lib/useSession";

/** 오류 코드를 문구로 바꾼다. 토큰이 만료됐으면 로그인 화면으로 보낸다. */
function describe(cause: unknown): string {
  const code = cause instanceof ApiError ? cause.code : "NETWORK";
  if (code === "UNAUTHORIZED") signOut();
  return messageFor(code);
}

function MyReservations({ session }: { session: Session }) {
  const [list, setList] = useState<Reservation[] | null>(null);
  const [message, setMessage] = useState("");
  const [cancelling, setCancelling] = useState<number | null>(null);

  const load = useCallback(async () => {
    try {
      setList(await myReservations(session.token));
    } catch (cause) {
      setMessage(describe(cause));
    }
  }, [session.token]);

  useEffect(() => {
    let cancelled = false;
    myReservations(session.token)
      .then((result) => {
        if (!cancelled) setList(result);
      })
      .catch((cause) => {
        if (!cancelled) setMessage(describe(cause));
      });
    return () => {
      cancelled = true;
    };
  }, [session.token]);

  async function handleCancel(reservationId: number) {
    setCancelling(reservationId);
    setMessage("");
    try {
      await cancel(session.token, reservationId, newIdempotencyKey());
      setMessage(messageFor("CANCELLED"));
    } catch (cause) {
      setMessage(describe(cause));
    } finally {
      setCancelling(null);
      await load();
    }
  }

  return (
    <>
      <h1>내 예약</h1>
      {message && <p className="notice">{message}</p>}
      {list === null && <p>불러오는 중입니다.</p>}
      {list !== null && list.length === 0 && <p>예약한 강좌가 없습니다.</p>}
      {list !== null && list.length > 0 && (
        <table>
          <thead>
            <tr>
              <th>강좌</th>
              <th>강사</th>
              <th>요일</th>
              <th>시간</th>
              <th>취소</th>
            </tr>
          </thead>
          <tbody>
            {list.map((item) => (
              <tr key={item.reservation_id}>
                <td>{item.course_name}</td>
                <td>{item.instructor_name}</td>
                <td>{formatDays(item.days_mask)}</td>
                <td>{formatTime(item.start_block, item.block_count)}</td>
                <td>
                  <button
                    type="button"
                    disabled={cancelling !== null}
                    onClick={() => handleCancel(item.reservation_id)}
                  >
                    {cancelling === item.reservation_id ? "처리 중" : "취소"}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </>
  );
}

export default function MePage() {
  return <RequireSession>{(session) => <MyReservations session={session} />}</RequireSession>;
}
