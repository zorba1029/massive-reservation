import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, availability, cancel, login, messageFor, newIdempotencyKey, reserve } from "./api";

const fetchMock = vi.fn();

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
}

function lastRequest(): { url: string; init: RequestInit; headers: Headers } {
  const [url, init] = fetchMock.mock.calls.at(-1) as [string, RequestInit];
  return { url, init, headers: new Headers(init.headers) };
}

beforeEach(() => {
  fetchMock.mockReset();
  vi.stubGlobal("fetch", fetchMock);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("요청", () => {
  it("예약 요청에 토큰, 멱등 키, 부하 종류를 붙인다", async () => {
    fetchMock.mockResolvedValue(jsonResponse(201, { code: "CONFIRMED", reservation_id: 7, request_id: "key-1" }));
    const result = await reserve("token-abc", 1, 5, "key-1");

    expect(result.reservation_id).toBe(7);
    const { url, init, headers } = lastRequest();
    expect(url).toMatch(/\/api\/v1\/rounds\/1\/classes\/5\/reservations$/);
    expect(init.method).toBe("POST");
    expect(headers.get("Authorization")).toBe("Bearer token-abc");
    expect(headers.get("Idempotency-Key")).toBe("key-1");
    expect(headers.get("X-Traffic-Kind")).toBe("reserve");
  });

  it("조회 요청은 부하 종류가 browse이고 멱등 키가 없다", async () => {
    fetchMock.mockResolvedValue(jsonResponse(200, { as_of_ms: 1, classes: [] }));
    await availability("token-abc", 1);
    const { headers, init } = lastRequest();
    expect(init.method).toBe("GET");
    expect(headers.get("X-Traffic-Kind")).toBe("browse");
    expect(headers.get("Idempotency-Key")).toBeNull();
  });

  it("취소는 DELETE로 보낸다", async () => {
    fetchMock.mockResolvedValue(jsonResponse(200, { code: "CANCELLED", request_id: "c-1" }));
    await cancel("token-abc", 9, "c-1");
    const { url, init, headers } = lastRequest();
    expect(url).toMatch(/\/api\/v1\/reservations\/9$/);
    expect(init.method).toBe("DELETE");
    expect(headers.get("Idempotency-Key")).toBe("c-1");
  });

  it("로그인은 토큰 없이 보내고 응답을 세션 모양으로 바꾼다", async () => {
    fetchMock.mockResolvedValue(
      jsonResponse(200, { token: "t", user_id: 2, complex_id: 1, name: "입주민 2", is_admin: false }),
    );
    const session = await login("c1_u2", "pw");
    expect(session).toEqual({ token: "t", userId: 2, complexId: 1, name: "입주민 2", isAdmin: false });
    const { headers, init } = lastRequest();
    expect(headers.get("Authorization")).toBeNull();
    expect(JSON.parse(init.body as string)).toEqual({ login: "c1_u2", password: "pw" });
  });
});

describe("오류", () => {
  it("거절 응답은 본문의 코드를 가진 ApiError다", async () => {
    fetchMock.mockResolvedValue(jsonResponse(409, { code: "SOLD_OUT", message: "마감되었습니다." }));
    const error = await reserve("t", 1, 5, "k").catch((e) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(error.status).toBe(409);
    expect(error.code).toBe("SOLD_OUT");
  });

  it("본문이 JSON이 아닌 오류 응답은 NETWORK다", async () => {
    fetchMock.mockResolvedValue(new Response("<html>502</html>", { status: 502 }));
    const error = await reserve("t", 1, 5, "k").catch((e) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(error.code).toBe("NETWORK");
    expect(error.status).toBe(502);
  });

  it("요청 자체가 실패하면 NETWORK다", async () => {
    fetchMock.mockRejectedValue(new TypeError("Failed to fetch"));
    const error = await reserve("t", 1, 5, "k").catch((e) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(error.code).toBe("NETWORK");
    expect(error.status).toBe(0);
  });
});

describe("messageFor", () => {
  it("서버가 돌려주는 모든 코드에 문구가 있다", () => {
    const codes = [
      "CONFIRMED", "CANCELLED", "SOLD_OUT", "DUPLICATE", "LIMIT_EXCEEDED", "TIME_CONFLICT", "NOT_OPEN", "CLOSED",
      "BUSY", "UNKNOWN", "IDEMPOTENCY_KEY_REUSED", "BAD_REQUEST", "UNAUTHORIZED", "FORBIDDEN", "NOT_FOUND",
      "INTERNAL", "NETWORK",
    ];
    for (const code of codes) {
      expect(messageFor(code), code).not.toBe("");
    }
    expect(messageFor("SOLD_OUT")).toBe("마감되었습니다.");
    expect(messageFor("BUSY")).toBe("요청이 많습니다. 잠시 후 다시 시도해 주세요.");
  });

  it("모르는 코드에도 문구를 돌려준다", () => {
    expect(messageFor("SOMETHING_NEW")).not.toBe("");
  });
});

describe("newIdempotencyKey", () => {
  it("서버가 받는 형식(1~64자, 영숫자와 -, _)의 서로 다른 값을 만든다", () => {
    const a = newIdempotencyKey();
    const b = newIdempotencyKey();
    expect(a).not.toBe(b);
    expect(a).toMatch(/^[A-Za-z0-9_-]{1,64}$/);
  });
});
