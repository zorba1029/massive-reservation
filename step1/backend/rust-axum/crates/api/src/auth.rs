//! 로그인과 토큰 인증. 토큰은 서명과 만료만 검증하며, 요청마다 DB를 조회하지 않는다.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequestParts, State};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::error::ApiError;

const BEARER_PREFIX: &str = "Bearer ";

/// 토큰에서 읽은 사용자. 예약 경로는 이 값만으로 사용자와 단지를 안다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthUser {
    pub user_id: u64,
    pub complex_id: u64,
    pub is_admin: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    /// 사용자 ID
    sub: u64,
    /// 단지 ID
    cid: u64,
    /// 관리자 여부
    adm: bool,
    /// 만료 시각(초)
    exp: u64,
}

/// 토큰 서명·검증 키.
pub struct TokenKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
    ttl_sec: u64,
}

impl TokenKeys {
    pub fn new(secret: &str, ttl_sec: u64) -> Self {
        let mut validation = Validation::new(Algorithm::HS256);
        // 만료 시각을 넘긴 토큰은 여유 없이 거절한다.
        validation.leeway = 0;
        Self {
            encoding: EncodingKey::from_secret(secret.as_bytes()),
            decoding: DecodingKey::from_secret(secret.as_bytes()),
            validation,
            ttl_sec,
        }
    }

    /// 지금부터 유효 시간 동안 쓸 수 있는 토큰을 발급한다.
    pub fn issue(&self, user_id: u64, complex_id: u64, is_admin: bool) -> Result<String, ApiError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ApiError::Internal)?
            .as_secs();
        self.issue_expiring_at(user_id, complex_id, is_admin, now + self.ttl_sec)
    }

    /// 만료 시각(초)을 직접 정해 발급한다.
    pub fn issue_expiring_at(
        &self,
        user_id: u64,
        complex_id: u64,
        is_admin: bool,
        exp: u64,
    ) -> Result<String, ApiError> {
        let claims = Claims {
            sub: user_id,
            cid: complex_id,
            adm: is_admin,
            exp,
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
            .map_err(|_| ApiError::Internal)
    }

    /// 서명과 만료를 검증한다.
    pub fn verify(&self, token: &str) -> Result<AuthUser, ApiError> {
        let data = decode::<Claims>(token, &self.decoding, &self.validation)
            .map_err(|_| ApiError::Unauthorized)?;
        Ok(AuthUser {
            user_id: data.claims.sub,
            complex_id: data.claims.cid,
            is_admin: data.claims.adm,
        })
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix(BEARER_PREFIX))
            .ok_or(ApiError::Unauthorized)?;
        state.auth.verify(token)
    }
}

/// 관리자만 통과시키는 추출기.
#[derive(Debug, Clone, Copy)]
pub struct AdminUser(pub AuthUser);

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if user.is_admin {
            Ok(Self(user))
        } else {
            Err(ApiError::Forbidden)
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    login: String,
    password: String,
}

/// 없는 계정으로 로그인해도 비밀번호 검증과 같은 시간이 걸리도록 쓰는 해시.
fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        SaltString::encode_b64(b"dummy-salt-value")
            .ok()
            .and_then(|salt| {
                Argon2::default()
                    .hash_password(b"dummy-password", &salt)
                    .ok()
                    .map(|h| h.to_string())
            })
            .unwrap_or_default()
    })
}

fn password_matches(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash)
        .map(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
        })
        .unwrap_or(false)
}

/// `POST /api/v1/auth/login`
pub async fn login(
    State(state): State<AppState>,
    body: Result<Json<LoginRequest>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let Json(request) = body.map_err(|_| {
        ApiError::BadRequest("login과 password를 JSON으로 보내야 합니다.".to_string())
    })?;

    // 해시를 계산하는 동안 연결을 붙들지 않도록, 조회가 끝나면 바로 돌려준다.
    let mut conn = crate::db::acquire(&state).await?;
    let user = sqlx::query!(
        "SELECT id AS `id!: u64`, complex_id AS `complex_id!: u64`, password_hash AS `password_hash!: String`, \
                name AS `name!: String`, is_admin AS `is_admin!: bool` \
         FROM users WHERE login = ?",
        request.login
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(crate::handlers::internal)?;
    drop(conn);

    // 비밀번호 해시는 CPU를 많이 쓰므로 비동기 실행기 밖에서 계산한다.
    let hash = user
        .as_ref()
        .map(|u| u.password_hash.clone())
        .unwrap_or_else(|| dummy_hash().to_string());
    let password = request.password;
    // 해시 계산은 메모리와 CPU를 많이 쓴다. 동시에 도는 수를 묶어, 로그인이 몰려도
    // 메모리가 바닥나거나 다른 요청이 굶지 않게 한다. 넘치는 로그인은 차례를 기다린다.
    let _permit = state
        .login_hash_limiter
        .acquire()
        .await
        .map_err(|_| ApiError::Internal)?;
    let matches = tokio::task::spawn_blocking(move || password_matches(&hash, &password))
        .await
        .map_err(|_| ApiError::Internal)?;

    match user {
        Some(user) if matches => {
            let token = state.auth.issue(user.id, user.complex_id, user.is_admin)?;
            Ok(Json(json!({
                "token": token,
                "user_id": user.id,
                "complex_id": user.complex_id,
                "name": user.name,
                "is_admin": user.is_admin,
            })))
        }
        _ => Err(ApiError::Unauthorized),
    }
}
