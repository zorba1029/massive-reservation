// 예약 API 호출. 브라우저가 API 서버를 직접 호출한다(Next.js 서버를 거치지 않는다).

import type { Session } from "./session";

export const API_BASE_URL = process.env.NEXT_PUBLIC_API_BASE_URL ?? "http://localhost:8080";

/** 서버가 부하의 종류를 구분해 지표를 남길 수 있게 알려 주는 값. */
type Traffic = "browse" | "reserve";

/** 응답을 받지 못했거나 본문을 읽을 수 없을 때의 코드. */
const NETWORK_ERROR = "NETWORK";

export class ApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

const MESSAGES: Record<string, string> = {
  CONFIRMED: "예약되었습니다.",
  CANCELLED: "취소되었습니다.",
  SOLD_OUT: "마감되었습니다.",
  DUPLICATE: "이미 예약한 강좌입니다.",
  LIMIT_EXCEEDED: "예약할 수 있는 강좌 수를 넘었습니다.",
  TIME_CONFLICT: "이미 예약한 강좌와 시간이 겹칩니다.",
  NOT_OPEN: "아직 예약 오픈 전입니다.",
  CLOSED: "예약이 마감되었습니다.",
  BUSY: "요청이 많습니다. 잠시 후 다시 시도해 주세요.",
  UNKNOWN: "결과를 확인하지 못했습니다. 내 예약에서 확인해 주세요.",
  IDEMPOTENCY_KEY_REUSED: "이미 처리된 요청입니다. 화면을 새로 고친 뒤 다시 시도해 주세요.",
  BAD_REQUEST: "요청이 올바르지 않습니다.",
  UNAUTHORIZED: "로그인이 필요하거나 로그인 정보가 올바르지 않습니다.",
  FORBIDDEN: "접근할 수 없는 대상입니다.",
  NOT_FOUND: "대상을 찾을 수 없습니다.",
  INTERNAL: "처리 중 오류가 발생했습니다.",
  NETWORK: "서버에 연결하지 못했습니다. 잠시 후 다시 시도해 주세요.",
};

/** 응답 코드를 화면 문구로 바꾼다. */
export function messageFor(code: string): string {
  return MESSAGES[code] ?? "처리하지 못했습니다. 잠시 후 다시 시도해 주세요.";
}

/** 요청마다 새로 만드는 멱등 키. 같은 요청을 다시 보낼 때는 같은 키를 써야 한다. */
export function newIdempotencyKey(): string {
  return crypto.randomUUID();
}

type RequestOptions = {
  token?: string;
  idemKey?: string;
  body?: unknown;
  traffic?: Traffic;
};

async function request<T>(method: string, path: string, options: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = {};
  if (options.token) headers["Authorization"] = `Bearer ${options.token}`;
  if (options.idemKey) headers["Idempotency-Key"] = options.idemKey;
  if (options.traffic) headers["X-Traffic-Kind"] = options.traffic;
  if (options.body !== undefined) headers["Content-Type"] = "application/json";

  let response: Response;
  try {
    response = await fetch(`${API_BASE_URL}${path}`, {
      method,
      headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
    });
  } catch {
    throw new ApiError(0, NETWORK_ERROR, messageFor(NETWORK_ERROR));
  }

  let payload: unknown;
  try {
    payload = await response.json();
  } catch {
    throw new ApiError(response.status, NETWORK_ERROR, messageFor(NETWORK_ERROR));
  }
  if (!response.ok) {
    const code = (payload as { code?: unknown }).code;
    const known = typeof code === "string" ? code : NETWORK_ERROR;
    throw new ApiError(response.status, known, messageFor(known));
  }
  return payload as T;
}

export type Round = {
  round_id: number;
  target_month: string;
  open_at_ms: number;
  close_at_ms: number;
  max_per_user: number;
  server_time_ms: number;
};

export type ClassInfo = {
  class_id: number;
  course_name: string;
  instructor_name: string;
  days_mask: number;
  start_block: number;
  block_count: number;
  capacity: number;
};

export type Availability = {
  as_of_ms: number;
  classes: { class_id: number; remaining: number }[];
};

export type Reservation = Omit<ClassInfo, "capacity"> & { reservation_id: number; status: string };

export type ReserveResponse = { code: string; reservation_id: number; request_id: string };

export type AdminStatus = {
  round_id: number;
  open_at_ms: number;
  close_at_ms: number;
  classes: { class_id: number; course_name: string; capacity: number; reserved: number }[];
};

export async function login(loginName: string, password: string): Promise<Session> {
  const body = await request<{ token: string; user_id: number; complex_id: number; name: string; is_admin: boolean }>(
    "POST",
    "/api/v1/auth/login",
    { body: { login: loginName, password } },
  );
  return {
    token: body.token,
    userId: body.user_id,
    complexId: body.complex_id,
    name: body.name,
    isAdmin: body.is_admin,
  };
}

export function currentRound(token: string): Promise<Round> {
  return request("GET", "/api/v1/rounds/current", { token, traffic: "browse" });
}

export async function classes(token: string, roundId: number): Promise<ClassInfo[]> {
  const body = await request<{ classes: ClassInfo[] }>("GET", `/api/v1/rounds/${roundId}/classes`, {
    token,
    traffic: "browse",
  });
  return body.classes;
}

export function availability(token: string, roundId: number): Promise<Availability> {
  return request("GET", `/api/v1/rounds/${roundId}/availability`, { token, traffic: "browse" });
}

export function reserve(token: string, roundId: number, classId: number, idemKey: string): Promise<ReserveResponse> {
  return request("POST", `/api/v1/rounds/${roundId}/classes/${classId}/reservations`, {
    token,
    idemKey,
    traffic: "reserve",
  });
}

export function cancel(token: string, reservationId: number, idemKey: string): Promise<{ code: string }> {
  return request("DELETE", `/api/v1/reservations/${reservationId}`, { token, idemKey, traffic: "reserve" });
}

export async function myReservations(token: string): Promise<Reservation[]> {
  const body = await request<{ reservations: Reservation[] }>("GET", "/api/v1/me/reservations", {
    token,
    traffic: "reserve",
  });
  return body.reservations;
}

export function adminStatus(token: string, roundId: number): Promise<AdminStatus> {
  return request("GET", `/api/v1/admin/rounds/${roundId}/status`, { token });
}

export function adminSetSchedule(token: string, roundId: number, openAtMs: number, closeAtMs: number): Promise<unknown> {
  return request("PUT", `/api/v1/admin/rounds/${roundId}/schedule`, {
    token,
    body: { open_at_ms: openAtMs, close_at_ms: closeAtMs },
  });
}
