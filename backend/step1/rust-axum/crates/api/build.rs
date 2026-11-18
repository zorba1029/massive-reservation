// 마이그레이션 파일이 바뀌면 다시 빌드한다(sqlx 매크로가 컴파일 시점에 파일을 읽는다).
fn main() {
    println!("cargo:rerun-if-changed=../../../../common/rust/migrations");
}
