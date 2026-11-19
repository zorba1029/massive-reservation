"use client";

import { useRef, useState } from "react";
import { ApiError, messageFor, newIdempotencyKey } from "@/lib/api";

/** 결과를 확인하지 못한 경우의 코드. 같은 키로 한 번 다시 보낸다. */
const RETRYABLE_CODES = ["UNKNOWN", "NETWORK"];

type Props = {
  /** 멱등 키를 받아 예약 요청을 보낸다. 실패하면 ApiError를 던진다. */
  reserve: (idemKey: string) => Promise<unknown>;
  /** 최종 결과 코드를 알린다. */
  onDone?: (code: string) => void;
};

function codeOf(error: unknown): string {
  return error instanceof ApiError ? error.code : "NETWORK";
}

export function ReserveButton({ reserve, onDone }: Props) {
  const [pending, setPending] = useState(false);
  const [message, setMessage] = useState("");
  // 화면이 다시 그려지기 전에 들어온 두 번째 클릭을 막는다.
  const inFlight = useRef(false);

  async function handleClick() {
    if (inFlight.current) return;
    inFlight.current = true;
    setPending(true);
    setMessage("");

    let code = "CONFIRMED";
    try {
      // 누를 때마다 새 키를 만든다. 다시 보낼 때는 같은 키를 쓴다.
      const idemKey = newIdempotencyKey();
      await attempt(idemKey);
    } catch (failure) {
      code = codeOf(failure);
    }

    setMessage(messageFor(code));
    setPending(false);
    inFlight.current = false;
    onDone?.(code);
  }

  /** 요청을 보낸다. 결과를 확인하지 못하면 같은 키로 한 번 다시 보낸다. */
  async function attempt(idemKey: string) {
    try {
      await reserve(idemKey);
    } catch (first) {
      if (!RETRYABLE_CODES.includes(codeOf(first))) throw first;
      await reserve(idemKey);
    }
  }

  return (
    <span className="reserve">
      <button type="button" onClick={handleClick} disabled={pending}>
        {pending ? "처리 중" : "예약"}
      </button>
      {message && <span className="reserve-message">{message}</span>}
    </span>
  );
}
