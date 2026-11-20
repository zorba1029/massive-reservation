//! Prometheus 지표. 지표 이름은 모든 phase가 그대로 쓴다.
//! 인스턴스마다 자기 레지스트리를 가져서 전역 상태가 없다.

use std::time::Duration;

use prometheus::{
    HistogramOpts, HistogramVec, IntCounterVec, IntGauge, IntGaugeVec, Opts, Registry, TextEncoder,
};

use crate::config::AppConfig;

/// 응답 시간 구간(초). 부하 테스트가 판정하는 기준(0.05, 0.2, 0.5, 1초 등)을 경계로 넣어
/// 지표에서도 같은 기준을 구분할 수 있게 한다. 구간을 바꾸면 phase 간 비교가 깨지므로 바꾸지 않는다.
const DURATION_BUCKETS: [f64; 12] = [
    0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.2, 0.3, 0.5, 1.0, 2.0, 3.0,
];
/// 판정 트랜잭션이 연결을 쥔 시간의 구간(초). 외부 응답을 기다리며 연결을 쥐는 구성에서는
/// 수십 초까지 갈 수 있어, 응답 시간 구간에 긴 구간을 더한다.
const TX_DURATION_BUCKETS: [f64; 15] = [
    0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.2, 0.3, 0.5, 1.0, 2.0, 3.0, 5.0, 10.0, 30.0,
];

/// 판정 결과 지표를 미리 만들어 둘 (작업, 결과) 조합.
const RESERVE_OUTCOMES: [&str; 14] = [
    "CONFIRMED",
    "REPLAYED",
    "SOLD_OUT",
    "DUPLICATE",
    "LIMIT_EXCEEDED",
    "TIME_CONFLICT",
    "NOT_OPEN",
    "CLOSED",
    "BUSY",
    "UNKNOWN",
    "IDEMPOTENCY_KEY_REUSED",
    "NOT_FOUND",
    "FORBIDDEN",
    "INTERNAL",
];
const CANCEL_OUTCOMES: [&str; 9] = [
    "CANCELLED",
    "REPLAYED",
    "CLOSED",
    "BUSY",
    "UNKNOWN",
    "IDEMPOTENCY_KEY_REUSED",
    "NOT_FOUND",
    "FORBIDDEN",
    "INTERNAL",
];
const OP_RESERVE: &str = "reserve";
const OP_CANCEL: &str = "cancel";
/// 판정이 다시 시도한 이유.
const RETRY_REASONS: [&str; 3] = ["deadlock", "lock_wait", "idem"];

pub struct Metrics {
    registry: Registry,
    http_requests: IntCounterVec,
    http_duration: HistogramVec,
    http_in_flight: IntGauge,
    /// 예약·취소 응답 종류별 건수. `op`는 `reserve` 또는 `cancel`이다.
    pub reservation_outcomes: IntCounterVec,
    db_pool_acquire: HistogramVec,
    db_pool_connections: IntGaugeVec,
    judge_tx_duration: HistogramVec,
    judge_retries: IntCounterVec,
    app_config_info: IntGaugeVec,
}

/// 처리 중인 요청 수를 내리는 가드. 처리기가 중간에 버려져도(연결 끊김 등) 내려간다.
pub struct InFlightGuard(IntGauge);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.dec();
    }
}

impl Metrics {
    pub fn new() -> Result<Self, prometheus::Error> {
        let registry = Registry::new();
        let http_requests = IntCounterVec::new(
            Opts::new("http_requests_total", "HTTP 요청 수"),
            &["method", "route", "status", "traffic"],
        )?;
        let http_duration = HistogramVec::new(
            HistogramOpts::new("http_request_duration_seconds", "HTTP 응답 시간(초)")
                .buckets(DURATION_BUCKETS.to_vec()),
            &["method", "route", "traffic"],
        )?;
        let http_in_flight = IntGauge::new("http_in_flight_requests", "지금 처리 중인 요청 수")?;
        let reservation_outcomes = IntCounterVec::new(
            Opts::new("reservation_outcomes_total", "예약 응답 종류별 건수"),
            &["op", "outcome"],
        )?;
        let db_pool_acquire = HistogramVec::new(
            HistogramOpts::new(
                "db_pool_acquire_duration_seconds",
                "DB 연결을 얻기까지 기다린 시간(초)",
            )
            .buckets(DURATION_BUCKETS.to_vec()),
            &["pool"],
        )?;
        let db_pool_connections = IntGaugeVec::new(
            Opts::new(
                "db_pool_connections",
                "연결 풀의 연결 수 (사용 중, 쉬는 중)",
            ),
            &["pool", "state"],
        )?;
        let judge_tx_duration = HistogramVec::new(
            HistogramOpts::new(
                "judge_tx_duration_seconds",
                "판정 트랜잭션이 연결을 쥔 시간(초)",
            )
            .buckets(TX_DURATION_BUCKETS.to_vec()),
            &["op"],
        )?;
        let judge_retries = IntCounterVec::new(
            Opts::new("judge_retries_total", "판정을 다시 시도한 횟수"),
            &["op", "reason"],
        )?;
        let app_config_info = IntGaugeVec::new(
            Opts::new("app_config_info", "이 서버가 쓰고 있는 설정 (값은 항상 1)"),
            &[
                "judge",
                "upstream_delay_ms",
                "upstream_in_tx",
                "availability",
                "db_max_connections",
                "db_acquire_timeout_ms",
            ],
        )?;
        registry.register(Box::new(http_requests.clone()))?;
        registry.register(Box::new(http_duration.clone()))?;
        registry.register(Box::new(http_in_flight.clone()))?;
        registry.register(Box::new(reservation_outcomes.clone()))?;
        registry.register(Box::new(db_pool_acquire.clone()))?;
        registry.register(Box::new(db_pool_connections.clone()))?;
        registry.register(Box::new(judge_tx_duration.clone()))?;
        registry.register(Box::new(judge_retries.clone()))?;
        registry.register(Box::new(app_config_info.clone()))?;
        Ok(Self {
            registry,
            http_requests,
            http_duration,
            http_in_flight,
            reservation_outcomes,
            db_pool_acquire,
            db_pool_connections,
            judge_tx_duration,
            judge_retries,
            app_config_info,
        })
    }

    /// 요청이 오기 전에 지표를 0으로 만들어 둔다.
    ///
    /// Prometheus는 새로 생긴 지표의 첫 값을 증가분으로 세지 않는다. 오픈 순간의 폭주는 첫 1초에
    /// 몰리므로, 지표가 첫 요청과 함께 생기면 폭주의 대부분이 속도·분위수 계산에서 빠진다.
    pub fn preregister(&self, routes: &[(&str, &str)], traffic_kinds: &[&str]) {
        for (method, route) in routes {
            for traffic in traffic_kinds {
                self.http_duration
                    .with_label_values(&[method, route, traffic]);
            }
        }
        for outcome in RESERVE_OUTCOMES {
            self.reservation_outcomes
                .with_label_values(&[OP_RESERVE, outcome]);
        }
        for outcome in CANCEL_OUTCOMES {
            self.reservation_outcomes
                .with_label_values(&[OP_CANCEL, outcome]);
        }
        for op in [OP_RESERVE, OP_CANCEL] {
            self.judge_tx_duration.with_label_values(&[op]);
            for reason in RETRY_REASONS {
                self.judge_retries.with_label_values(&[op, reason]);
            }
        }
    }

    /// 이 서버가 쓰는 설정을 지표로 남긴다. 측정 보고서가 "실제로 어떤 구성으로 쟀는가"를 여기서 읽는다.
    pub fn set_config_info(&self, config: &AppConfig) {
        let in_tx = if config.upstream_in_tx { "on" } else { "off" };
        self.app_config_info
            .with_label_values(&[
                config.judge_mode.as_str(),
                config.upstream_delay_ms.to_string().as_str(),
                in_tx,
                config.availability_mode.as_str(),
                config.db_max_connections.to_string().as_str(),
                config.db_acquire_timeout_ms.to_string().as_str(),
            ])
            .set(1);
    }

    pub fn observe_http(
        &self,
        method: &str,
        route: &str,
        status: u16,
        traffic: &str,
        elapsed: Duration,
    ) {
        self.http_requests
            .with_label_values(&[method, route, status.to_string().as_str(), traffic])
            .inc();
        self.http_duration
            .with_label_values(&[method, route, traffic])
            .observe(elapsed.as_secs_f64());
    }

    /// 처리 중인 요청 수를 하나 올리고, 돌려받은 가드가 사라질 때 내린다.
    pub fn in_flight(&self) -> InFlightGuard {
        self.http_in_flight.inc();
        InFlightGuard(self.http_in_flight.clone())
    }

    pub fn observe_pool_acquire(&self, pool: &str, elapsed: Duration) {
        self.db_pool_acquire
            .with_label_values(&[pool])
            .observe(elapsed.as_secs_f64());
    }

    /// 연결 풀의 지금 상태. 지표를 내보낼 때마다 갱신한다.
    pub fn set_pool_usage(&self, pool: &str, in_use: u32, idle: u32) {
        self.db_pool_connections
            .with_label_values(&[pool, "in_use"])
            .set(i64::from(in_use));
        self.db_pool_connections
            .with_label_values(&[pool, "idle"])
            .set(i64::from(idle));
    }

    /// 판정 트랜잭션이 연결을 쥔 시간(시작부터 커밋·롤백까지).
    pub fn observe_judge_tx(&self, op: &str, elapsed: Duration) {
        self.judge_tx_duration
            .with_label_values(&[op])
            .observe(elapsed.as_secs_f64());
    }

    /// 판정을 다시 시도했다. `reason`은 `deadlock`, `lock_wait`, `idem` 가운데 하나다.
    pub fn count_judge_retry(&self, op: &str, reason: &str) {
        self.judge_retries.with_label_values(&[op, reason]).inc();
    }

    /// Prometheus 텍스트 형식으로 내보낸다.
    pub fn render(&self) -> Result<String, prometheus::Error> {
        TextEncoder::new().encode_to_string(&self.registry.gather())
    }
}
