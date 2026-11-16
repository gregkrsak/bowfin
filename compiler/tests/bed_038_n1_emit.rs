// Compile the actual compiler source as this private test crate so cfg(test)
// instrumentation and original private approval remain in the same crate.
include!("../lib.rs");

#[test]
fn bed_038_n1_emit() {
    execution::n1_emit_test().expect("N1 emission readiness failed");
}
