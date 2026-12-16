//! Fixed one-dimensional matrix descriptors; these are expectations, not traces.
use super::ledger::{self, Outcome};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controls {
    pub fuel: u64,
    pub call_depth: u32,
    pub expression_depth: u32,
    pub logical_storage: u64,
    pub slots: u32,
    pub events: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    PreEntry,
    Semantic,
    EvidenceExhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Case {
    pub root: &'static str,
    pub dimension: &'static str,
    pub controls: Controls,
    pub boundary: Boundary,
    pub primary: Outcome,
    /// A required root-local value when Some; None does not assert absence.
    pub required_retained_state: Option<(i64, i64)>,
}

impl Case {
    /// Independently fixed FA4 focused expectation, when this exact matrix
    /// endpoint is one of the explicitly enumerated discriminators. This
    /// never reads an engine's header or borrows a peer's result.
    pub fn focused_depth_expectation(self) -> Option<ledger::DepthExpectation> {
        if self.boundary != Boundary::Semantic {
            return None;
        }
        let endpoint = match self.dimension {
            "call_depth" => u64::from(self.controls.call_depth),
            "expression_depth" => u64::from(self.controls.expression_depth),
            "fuel" => self.controls.fuel,
            "storage" | "storage_control" => self.controls.logical_storage,
            _ => return None,
        };
        if self == fa4_wide_719_control() {
            return Some(ledger::FA4_WIDE_719_CONTROL);
        }
        ledger::FA4_DEPTH_EXPECTATIONS.iter().copied().find(|row| {
            row.root == self.root && row.dimension == self.dimension && row.endpoint == endpoint
        })
    }
    /// A successful root return must deliver; an attempted trap or limit may
    /// retain values but must never be relabeled as a delivered result.
    pub fn delivery_expected(self) -> bool {
        matches!(
            self.primary,
            Outcome::ReturnState { .. } | Outcome::ReturnBool(_)
        )
    }

    /// Frozen checked-range identity and exact mathematical trap, when this
    /// row's primary is a range trap. The type is selected from the fixed
    /// root, never inferred from the numeric magnitude or a peer engine.
    pub fn expected_trap(self) -> Option<(u32, i128)> {
        let Outcome::RangeTrap(value) = self.primary else {
            return None;
        };
        let nominal = match self.root {
            "trap" => 0,
            "wide_trap" => 2,
            _ => return None,
        };
        Some((nominal, value))
    }
}

/// Separate FA4 discriminator, not an additional FC6 matrix row. The left
/// wide call's expression-depth 2 and callee call-depth 2 gates pass, then the
/// combined frame reservation fails 632 -> 720 before activation entry.
pub fn fa4_wide_719_control() -> Case {
    Case {
        root: "wide_trap",
        dimension: "storage_control",
        controls: Controls {
            fuel: 8,
            call_depth: 2,
            expression_depth: 2,
            logical_storage: 719,
            slots: ledger::SLOT_CAPACITY,
            events: ledger::EVENT_CAPACITY,
        },
        boundary: Boundary::Semantic,
        primary: Outcome::WorkingStorageLimit,
        required_retained_state: None,
    }
}

/// Every row varies one control with the other five held at the FC6 §4.2
/// values. Event capacity one is a deliberately exhausted observation budget;
/// its true semantic primary must still be retained and its comparison is
/// Inconclusive. These descriptors cannot establish the necessary EV2 history.
pub fn rows(root: &'static str) -> Option<Vec<Case>> {
    let nominal = ledger::NOMINAL.iter().find(|n| n.root == root)?;
    let fixed = Controls {
        fuel: nominal.fuel,
        call_depth: 2,
        expression_depth: 2,
        logical_storage: nominal.logical_storage,
        slots: ledger::SLOT_CAPACITY,
        events: ledger::EVENT_CAPACITY,
    };
    let mut cases = Vec::new();
    cases.try_reserve_exact(17).ok()?;
    for dim in [
        "zero_fuel",
        "zero_call_depth",
        "zero_expression_depth",
        "zero_storage",
    ] {
        let mut controls = fixed;
        match dim {
            "zero_fuel" => controls.fuel = 0,
            "zero_call_depth" => controls.call_depth = 0,
            "zero_expression_depth" => controls.expression_depth = 0,
            "zero_storage" => controls.logical_storage = 0,
            _ => return None,
        }
        cases.push(Case {
            root,
            dimension: dim,
            controls,
            boundary: Boundary::PreEntry,
            primary: Outcome::InvalidLimit,
            required_retained_state: None,
        });
    }
    for depth in [1, 2] {
        let mut controls = fixed;
        controls.call_depth = depth;
        let primary = if depth == 1 && root != "short" {
            Outcome::CallDepthLimit
        } else {
            nominal.outcome
        };
        cases.push(Case {
            root,
            dimension: "call_depth",
            controls,
            boundary: Boundary::Semantic,
            primary,
            required_retained_state: None,
        });
    }
    for depth in [1, 2] {
        let mut controls = fixed;
        controls.expression_depth = depth;
        let primary = if depth == 1 {
            Outcome::ExpressionDepthLimit
        } else {
            nominal.outcome
        };
        cases.push(Case {
            root,
            dimension: "expression_depth",
            controls,
            boundary: Boundary::Semantic,
            primary,
            required_retained_state: None,
        });
    }
    for neighbor in ledger::FUEL_NEIGHBORS.iter().filter(|n| n.root == root) {
        let mut controls = fixed;
        controls.fuel = neighbor.fuel;
        cases.push(Case {
            root,
            dimension: "fuel",
            controls,
            boundary: Boundary::Semantic,
            primary: neighbor.outcome,
            required_retained_state: neighbor.retained_state,
        });
    }
    for neighbor in ledger::STORAGE_NEIGHBORS.iter().filter(|n| n.root == root) {
        let mut controls = fixed;
        controls.logical_storage = neighbor.limit;
        cases.push(Case {
            root,
            dimension: "storage",
            controls,
            boundary: Boundary::Semantic,
            primary: neighbor.outcome,
            required_retained_state: neighbor.retained_state,
        });
    }
    let mut controls = fixed;
    controls.events = 1;
    cases.push(Case {
        root,
        dimension: "event_exhaustion",
        controls,
        boundary: Boundary::EvidenceExhausted,
        primary: nominal.outcome,
        required_retained_state: None,
    });
    Some(cases)
}
