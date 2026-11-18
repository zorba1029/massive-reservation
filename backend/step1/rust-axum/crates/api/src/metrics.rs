//! Prometheus 지표. 지표 이름은 모든 step이 그대로 쓴다.
//! 인스턴스마다 자기 레지스트리를 가져서 전역 상태가 없다.

use std::time::Duration;

use prometheus::{HistogramOpts, HistogramVec, IntCounterVec, Opts, Registry, TextEncoder};

/// 응답 시간 구간(초). 오픈 직후의 짧은 지연부터 시간 초과에 가까운 지연까지 본다.
const DURATION_BUCKETS: [f64; 9] = [0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.3, 1.0, 3.0];

pub struct Metrics {
    registry: Registry,
    http_requests: IntCounterVec,
    http_duration: HistogramVec,
    /// 예약 응답 종류별 건수. Part A에서는 등록만 한다.
    pub reservation_outcomes: IntCounterVec,
    db_pool_acquire: HistogramVec,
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
        let reservation_outcomes = IntCounterVec::new(
            Opts::new("reservation_outcomes_total", "예약 응답 종류별 건수"),
            &["outcome"],
        )?;
        let db_pool_acquire = HistogramVec::new(
            HistogramOpts::new(
                "db_pool_acquire_duration_seconds",
                "DB 연결을 얻기까지 기다린 시간(초)",
            )
            .buckets(DURATION_BUCKETS.to_vec()),
            &["pool"],
        )?;
        registry.register(Box::new(http_requests.clone()))?;
        registry.register(Box::new(http_duration.clone()))?;
        registry.register(Box::new(reservation_outcomes.clone()))?;
        registry.register(Box::new(db_pool_acquire.clone()))?;
        Ok(Self {
            registry,
            http_requests,
            http_duration,
            reservation_outcomes,
            db_pool_acquire,
        })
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

    pub fn observe_pool_acquire(&self, pool: &str, elapsed: Duration) {
        self.db_pool_acquire
            .with_label_values(&[pool])
            .observe(elapsed.as_secs_f64());
    }

    /// Prometheus 텍스트 형식으로 내보낸다.
    pub fn render(&self) -> Result<String, prometheus::Error> {
        TextEncoder::new().encode_to_string(&self.registry.gather())
    }
}
