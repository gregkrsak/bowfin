//! Sealed association of the exact frozen N1 source with its original approval.
//! A digest checks bytes; it is never an approval or a replacement for one.
use super::super::{prepare_execution, AdmissionLimits, CheckedExecutable, ExecutionError};
mod attempt;
#[cfg_attr(not(test), allow(unused_imports))] // The request ingress remains dormant.
pub(super) use attempt::Request;
#[cfg(test)]
pub(super) use attempt::{run_accounted_slice, TrapRequest};
#[cfg(test)]
pub(in crate::execution) use attempt::{Attempt, CleanupScope};

const FIXTURE: &[u8] = include_bytes!("../../tests/bed_038_n1_data/computational.bow");
const EXPECTED_DIGEST: [u8; 32] = [
    0x1c, 0x9a, 0x86, 0x39, 0x81, 0xec, 0x28, 0x46, 0x7d, 0xe4, 0xf1, 0x85, 0x0b, 0xa7, 0x97, 0xa6,
    0xad, 0x19, 0x65, 0x2f, 0xb6, 0x61, 0x38, 0x97, 0xd9, 0x4c, 0xea, 0xe4, 0x02, 0xd4, 0xfe, 0x42,
];
const EMPTY_DIGEST: [u8; 32] = [
    0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9, 0x24,
    0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52, 0xb8, 0x55,
];
const ABC_DIGEST: [u8; 32] = [
    0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
    0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
];

/// Private fields prevent pairing a separately compiled approval with the
/// frozen source identity. All admission starts from this retained object.
pub(super) struct Fixture {
    executable: CheckedExecutable,
}

impl Fixture {
    // Retained frontend preparation precedes issuance of a construction attempt.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn prepare(bytes: &[u8]) -> Result<Self, ExecutionError> {
        let fail = || ExecutionError::integrity("N1 fixture identity");
        if super::sha256::digest(b"") != Some(EMPTY_DIGEST)
            || super::sha256::digest(b"abc") != Some(ABC_DIGEST)
            || bytes.len() != 947
            || bytes != FIXTURE
            || super::sha256::digest(bytes) != Some(EXPECTED_DIGEST)
        {
            return Err(fail());
        }
        let source = std::str::from_utf8(bytes).map_err(|_| fail())?;
        let executable = prepare_execution(source, AdmissionLimits::default())?;
        Ok(Self { executable })
    }

    pub(super) fn executable(&self) -> &CheckedExecutable {
        &self.executable
    }
    #[cfg(test)]
    pub(super) fn frozen_bytes() -> &'static [u8] {
        FIXTURE
    }
}
