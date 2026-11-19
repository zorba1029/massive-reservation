"use client";

import { useEffect, useState } from "react";
import { formatCountdown } from "@/lib/schedule";

type Props = {
  /** 오픈 시각(서버 시계, ms). */
  openAtMs: number;
  /** 서버 시각 − 이 기기의 시각(ms). 기기의 시계가 틀려도 서버 기준으로 센다. */
  clockOffsetMs: number;
};

export function Countdown({ openAtMs, clockOffsetMs }: Props) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, []);
  const remaining = openAtMs - (now + clockOffsetMs);
  return (
    <p className="countdown">
      {remaining > 0 ? `오픈까지 ${formatCountdown(remaining)}` : "예약이 열려 있습니다."}
    </p>
  );
}
