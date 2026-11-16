// Separate crate-root test avoids linking matrix objects into the emitter.
include!("../lib.rs");

#[test]
fn bed_038_n1_matrix() {
    execution::n1_matrix_test().expect("N1 matrix readiness failed");
}
