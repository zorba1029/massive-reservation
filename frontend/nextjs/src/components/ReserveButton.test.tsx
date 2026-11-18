import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "@/lib/api";
import { ReserveButton } from "./ReserveButton";

/** 바깥에서 끝낼 수 있는 약속. 응답을 기다리는 동안의 화면을 보기 위해 쓴다. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("ReserveButton", () => {
  it("응답을 기다리는 동안 비활성이고, 빠르게 두 번 눌러도 요청은 한 번이다", async () => {
    const pending = deferred<void>();
    const reserve = vi.fn(() => pending.promise);
    render(<ReserveButton reserve={reserve} />);
    const button = screen.getByRole("button", { name: "예약" });

    await userEvent.dblClick(button);
    expect(reserve).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button")).toBeDisabled();

    pending.resolve();
    await screen.findByText("예약되었습니다.");
    expect(reserve).toHaveBeenCalledTimes(1);
  });

  it("화면이 다시 그려지기 전에 들어온 두 번째 클릭도 요청을 만들지 않는다", async () => {
    const pending = deferred<void>();
    const reserve = vi.fn(() => pending.promise);
    render(<ReserveButton reserve={reserve} />);
    const button = screen.getByRole("button", { name: "예약" });

    // 같은 순간의 두 클릭. 버튼이 아직 비활성으로 바뀌기 전이다.
    fireEvent.click(button);
    fireEvent.click(button);
    expect(reserve).toHaveBeenCalledTimes(1);

    pending.resolve();
    await screen.findByText("예약되었습니다.");
  });

  it("결과를 확인하지 못하면 같은 키로 한 번 다시 보낸다", async () => {
    const reserve = vi
      .fn<(key: string) => Promise<void>>()
      .mockRejectedValueOnce(new ApiError(503, "UNKNOWN", ""))
      .mockResolvedValueOnce();
    render(<ReserveButton reserve={reserve} />);

    await userEvent.click(screen.getByRole("button", { name: "예약" }));
    await screen.findByText("예약되었습니다.");
    expect(reserve).toHaveBeenCalledTimes(2);
    expect(reserve.mock.calls[1][0]).toBe(reserve.mock.calls[0][0]);
  });

  it("네트워크 오류가 두 번 이어지면 더 보내지 않고 문구를 보여 준다", async () => {
    const reserve = vi.fn<(key: string) => Promise<void>>().mockRejectedValue(new ApiError(0, "NETWORK", ""));
    render(<ReserveButton reserve={reserve} />);

    await userEvent.click(screen.getByRole("button", { name: "예약" }));
    await screen.findByText("서버에 연결하지 못했습니다. 잠시 후 다시 시도해 주세요.");
    expect(reserve).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("button", { name: "예약" })).toBeEnabled();
  });

  it("거절은 다시 보내지 않고 사유를 보여 준다", async () => {
    const reserve = vi.fn<(key: string) => Promise<void>>().mockRejectedValue(new ApiError(409, "SOLD_OUT", ""));
    const onDone = vi.fn();
    render(<ReserveButton reserve={reserve} onDone={onDone} />);

    await userEvent.click(screen.getByRole("button", { name: "예약" }));
    await screen.findByText("마감되었습니다.");
    expect(reserve).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(onDone).toHaveBeenCalledWith("SOLD_OUT"));
  });

  it("다시 누르면 새 키를 쓴다", async () => {
    const reserve = vi
      .fn<(key: string) => Promise<void>>()
      .mockRejectedValueOnce(new ApiError(409, "SOLD_OUT", ""))
      .mockResolvedValueOnce();
    render(<ReserveButton reserve={reserve} />);

    await userEvent.click(screen.getByRole("button", { name: "예약" }));
    await screen.findByText("마감되었습니다.");
    await userEvent.click(screen.getByRole("button", { name: "예약" }));
    await screen.findByText("예약되었습니다.");
    expect(reserve.mock.calls[1][0]).not.toBe(reserve.mock.calls[0][0]);
  });
});
