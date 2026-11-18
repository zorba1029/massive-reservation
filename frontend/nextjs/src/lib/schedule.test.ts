import { describe, expect, it } from "vitest";
import { clockOffsetMs, formatCountdown, formatDays, formatTime } from "./schedule";

describe("formatDays", () => {
  it("띄엄띄엄 있는 요일은 가운뎃점으로 잇는다", () => {
    expect(formatDays(0b0001010)).toBe("화·목");
    expect(formatDays(0b0010101)).toBe("월·수·금");
  });

  it("사흘 이상 이어지는 요일은 범위로 쓴다", () => {
    expect(formatDays(0b0011111)).toBe("월~금");
    expect(formatDays(0b1111111)).toBe("월~일");
  });

  it("하루, 이틀은 그대로 쓴다", () => {
    expect(formatDays(0b0000001)).toBe("월");
    expect(formatDays(0b1100000)).toBe("토·일");
  });

  it("범위와 떨어진 요일이 섞이면 가운뎃점으로 잇는다", () => {
    expect(formatDays(0b1000111)).toBe("월·화·수·일");
  });
});

describe("formatTime", () => {
  it("10분 칸 번호를 시각으로 바꾼다", () => {
    expect(formatTime(60, 6)).toBe("10:00~11:00");
    expect(formatTime(65, 5)).toBe("10:50~11:40");
    expect(formatTime(0, 6)).toBe("00:00~01:00");
  });

  it("자정에 끝나는 수업은 24:00으로 쓴다", () => {
    expect(formatTime(138, 6)).toBe("23:00~24:00");
  });
});

describe("formatCountdown", () => {
  it("남은 시간을 사람이 읽는 말로 바꾼다", () => {
    expect(formatCountdown(65_000)).toBe("1분 5초");
    expect(formatCountdown(5_000)).toBe("5초");
    expect(formatCountdown(3_600_000 + 120_000)).toBe("1시간 2분");
  });

  it("1초 미만으로 남았어도 0초가 아니라 1초로 보여 준다", () => {
    expect(formatCountdown(300)).toBe("1초");
  });

  it("시각이 지났으면 오픈이다", () => {
    expect(formatCountdown(0)).toBe("오픈");
    expect(formatCountdown(-5)).toBe("오픈");
  });
});

describe("clockOffsetMs", () => {
  it("요청을 보낸 시각과 응답을 받은 시각의 가운데를 서버 시각과 비교한다", () => {
    // 기기 시계로 1000에 보내 1200에 받았고, 서버는 그 사이에 5100이라고 답했다.
    expect(clockOffsetMs(1000, 1200, 5100)).toBe(4000);
  });

  it("기기 시계가 서버보다 빠르면 음수다", () => {
    expect(clockOffsetMs(10_000, 10_000, 9_000)).toBe(-1000);
  });
});
