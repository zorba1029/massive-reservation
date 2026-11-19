//! 식별자 새 타입. 서로 다른 종류의 ID를 섞어 쓰는 실수를 컴파일 시점에 막는다.

use serde::{Deserialize, Serialize};

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);
    };
}

id_type!(
    /// 단지 ID.
    ComplexId
);
id_type!(
    /// 입주민 ID.
    UserId
);
id_type!(
    /// 반 ID.
    ClassId
);
id_type!(
    /// 회차 ID.
    RoundId
);
