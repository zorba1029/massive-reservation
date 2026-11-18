"use client";

import { useCallback, useEffect, useState } from "react";
import { Countdown } from "@/components/Countdown";
import { RequireSession } from "@/components/RequireSession";
import { ReserveButton } from "@/components/ReserveButton";
import {
  ApiError,
  availability,
  classes as fetchClasses,
  currentRound,
  messageFor,
  reserve,
  type ClassInfo,
  type Round,
} from "@/lib/api";
import { clockOffsetMs as computeClockOffsetMs, formatDays, formatTime } from "@/lib/schedule";
import type { Session } from "@/lib/session";
import { signOut } from "@/lib/useSession";

/** 잔여석을 다시 읽는 간격. */
const AVAILABILITY_REFRESH_MS = 5000;

type Remaining = { asOfMs: number; byClass: Map<number, number> };

function ClassList({ session }: { session: Session }) {
  const [round, setRound] = useState<Round | null>(null);
  const [clockOffsetMs, setClockOffsetMs] = useState(0);
  const [classList, setClassList] = useState<ClassInfo[]>([]);
  const [remaining, setRemaining] = useState<Remaining | null>(null);
  const [error, setError] = useState("");

  const refreshAvailability = useCallback(
    async (roundId: number) => {
      try {
        const result = await availability(session.token, roundId);
        // 응답이 뒤바뀌어 도착해도 더 오래된 값으로 덮어쓰지 않는다.
        setRemaining((previous) =>
          previous && previous.asOfMs > result.as_of_ms
            ? previous
            : {
                asOfMs: result.as_of_ms,
                byClass: new Map(result.classes.map((item) => [item.class_id, item.remaining])),
              },
        );
      } catch {
        // 잔여석 표시는 참고용이다. 다음 주기에 다시 읽는다.
      }
    },
    [session.token],
  );

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const requestedAt = Date.now();
        const current = await currentRound(session.token);
        // 받은 시각은 이 응답 직후에 잰다. 뒤의 요청에 걸린 시간이 섞이면 카운트다운이 늦어진다.
        const receivedAt = Date.now();
        const list = await fetchClasses(session.token, current.round_id);
        if (cancelled) return;
        setClockOffsetMs(computeClockOffsetMs(requestedAt, receivedAt, current.server_time_ms));
        setRound(current);
        setClassList(list);
        await refreshAvailability(current.round_id);
      } catch (cause) {
        if (cancelled) return;
        const code = cause instanceof ApiError ? cause.code : "NETWORK";
        // 토큰이 만료됐으면 로그인 화면으로 보낸다.
        if (code === "UNAUTHORIZED") signOut();
        setError(messageFor(code));
      }
    }
    load();
    return () => {
      cancelled = true;
    };
  }, [session.token, refreshAvailability]);

  useEffect(() => {
    if (!round) return;
    const timer = window.setInterval(() => refreshAvailability(round.round_id), AVAILABILITY_REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [round, refreshAvailability]);

  if (error) return <p className="error">{error}</p>;
  if (!round) return <p>불러오는 중입니다.</p>;

  return (
    <>
      <h1>{round.target_month} 강좌</h1>
      <Countdown openAtMs={round.open_at_ms} clockOffsetMs={clockOffsetMs} />
      <p className="hint">
        한 사람이 {round.max_per_user}개까지 예약할 수 있습니다.
        {remaining && ` 잔여석 기준 시각: ${new Date(remaining.asOfMs).toLocaleTimeString("ko-KR")}`}
      </p>
      <table>
        <thead>
          <tr>
            <th>강좌</th>
            <th>강사</th>
            <th>요일</th>
            <th>시간</th>
            <th>잔여석</th>
            <th>예약</th>
          </tr>
        </thead>
        <tbody>
          {classList.map((item) => (
            <tr key={item.class_id}>
              <td>{item.course_name}</td>
              <td>{item.instructor_name}</td>
              <td>{formatDays(item.days_mask)}</td>
              <td>{formatTime(item.start_block, item.block_count)}</td>
              <td>
                {remaining?.byClass.get(item.class_id) ?? "-"} / {item.capacity}
              </td>
              <td>
                <ReserveButton
                  reserve={(idemKey) => reserve(session.token, round.round_id, item.class_id, idemKey)}
                  onDone={() => refreshAvailability(round.round_id)}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

export default function HomePage() {
  return <RequireSession>{(session) => <ClassList session={session} />}</RequireSession>;
}
