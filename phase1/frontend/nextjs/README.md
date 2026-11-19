# 화면 (Next.js)

강좌 예약의 기능 확인용 화면이다. 브라우저가 예약 API를 직접 호출한다(Next.js 서버는 예약 경로에 끼지 않는다).

- 실행: 저장소 최상위나 `phase1/`에서 `make web` → 주소는 `make ports`로 확인(phase1은 http://localhost:3000)
- 테스트: `make web-test`, 검사: `make web-lint`
- 모든 명령은 Docker의 Node 컨테이너에서 돈다. 호스트에 node를 설치하지 않는다.
- API 주소는 `NEXT_PUBLIC_API_BASE_URL`(기본 `http://localhost:8080`).

로그인 토큰은 브라우저의 세션 저장소에 둔다. 실험용 선택이며, 운영에서는 스크립트가 읽을 수 없는 쿠키(HttpOnly)를 권고한다.

화면 디자인은 하지 않았다. 표와 버튼의 기본 모양만 있다.
