"use client";

import { useRouter } from "next/navigation";
import { useState, type FormEvent } from "react";
import { ApiError, login, messageFor } from "@/lib/api";
import { signIn } from "@/lib/useSession";

export default function LoginPage() {
  const router = useRouter();
  const [loginName, setLoginName] = useState("");
  const [password, setPassword] = useState("");
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState(false);

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setPending(true);
    setMessage("");
    try {
      signIn(await login(loginName, password));
      router.push("/");
    } catch (error) {
      setMessage(messageFor(error instanceof ApiError ? error.code : "NETWORK"));
    } finally {
      setPending(false);
    }
  }

  return (
    <main className="page narrow">
      <h1>로그인</h1>
      <form onSubmit={handleSubmit} className="form">
        <label>
          아이디
          <input value={loginName} onChange={(e) => setLoginName(e.target.value)} autoComplete="username" required />
        </label>
        <label>
          비밀번호
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
            required
          />
        </label>
        <button type="submit" disabled={pending}>
          {pending ? "확인 중" : "로그인"}
        </button>
        {message && <p className="error">{message}</p>}
      </form>
      <p className="hint">가상 계정: c1_u2 (관리자는 c1_u1), 비밀번호 test-password</p>
    </main>
  );
}
