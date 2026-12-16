//! Test-only observations of the unchanged joined construction account.

use std::cell::Cell;

use super::{
    compute_work_evidence::{TimelineBoundary, TimelineEvent, TimelinePosition},
    fixture::Attempt,
    plan::{SlotAction, Transfer},
};

thread_local! {
    static OBSERVING: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(super) fn observe<T>(verbose: bool, run: impl FnOnce() -> T) -> T {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVING.set(None);
        }
    }

    assert_eq!(OBSERVING.replace(Some(verbose)), None);
    let _restore = Restore;
    run()
}

pub(super) fn phase(label: &str, attempt: &Attempt<'_>) {
    if OBSERVING.get().is_some() {
        let (work, storage, escrow) = attempt.remaining();
        eprintln!("JCA_PHASE\t{label}\t{work}\t{storage}\t{escrow}");
    }
}

pub(super) fn event(event: TimelineEvent<'_>) {
    if OBSERVING.get() != Some(true) {
        return;
    }
    use TimelineBoundary::*;
    match event {
        TimelineEvent::Slot { position, row } => {
            let kind = match (row.slot_action, row.transfer) {
                (Some(SlotAction::Reserve), None) => "Reserve",
                (Some(SlotAction::Partial), None) => "Partial",
                (Some(SlotAction::Available), None) => "Available",
                (Some(SlotAction::Vacate), None) => "Vacate",
                (Some(SlotAction::InPlaceMutation), None) => "Mutation",
                (None, Some(Transfer::Copy)) => "Copy",
                (None, Some(Transfer::Move)) => "Move",
                _ => panic!("checked timeline has an unexpected slot row"),
            };
            let source = row.source_slot.unwrap_or(u16::MAX);
            let destination = row.destination_slot.unwrap_or(u16::MAX);
            let (before, after) = (row.mask_before, row.mask_after);
            let detail = row.detail;
            print_event(
                position,
                kind,
                Some(format_args!(
                    "{source}\t{destination}\t{before}\t{after}\t{detail}"
                )),
            );
        }
        TimelineEvent::Boundary { position, row, cut } => {
            if row.is_none() {
                eprintln!("JCA_INTERNAL\t{position:?}");
                return;
            }
            match position.boundary {
                Cut(meter, site) => {
                    let cut = cut.expect("checked cut metadata").cut;
                    let (before, prospective) = (cut.before, cut.prospective);
                    print_event(
                        position,
                        "Cut",
                        Some(format_args!("{meter:?}\t{before}\t{prospective}\t{site:?}")),
                    );
                }
                Suspend { child, .. } => {
                    print_event(
                        position,
                        "Suspend",
                        Some(format_args!("{}", child.operation)),
                    );
                }
                Reached => print_event(position, "Reached", None),
                Complete => print_event(position, "Complete", None),
                Enter => print_event(position, "Enter", None),
                Leave => print_event(position, "Leave", None),
                Branch => print_event(position, "Branch", None),
                ReturnDeliver => print_event(position, "Deliver", None),
                Terminal => print_event(position, "Terminal", None),
                EntryBody => panic!("unexpected selected entry-body row"),
            }
        }
    }
}

fn print_event(position: TimelinePosition, kind: &str, extra: Option<std::fmt::Arguments<'_>>) {
    let TimelinePosition {
        ordinal,
        diagnostic,
        template_index,
        point,
        ..
    } = position;
    let (work, op, visit, activation, parent, iteration) = (
        point.work,
        point.operation,
        point.occurrence,
        point.activation,
        point.parent_activation,
        point.iteration,
    );
    let extra = extra.map(|extra| format!("\t{extra}")).unwrap_or_default();
    eprintln!(
        "JCA_EVENT\t{ordinal}\t{kind}\t{work}\t{op}\t{visit}\t{activation}\t{parent}\t{iteration}\t{template_index}\t{diagnostic}{extra}"
    );
}

pub(super) fn slot_payload(
    position: TimelinePosition,
    activation: u64,
    subject: u64,
    payload: [u64; 2],
) {
    if OBSERVING.get() == Some(true) {
        let ordinal = position.ordinal;
        let [low, high] = payload;
        eprintln!("JCA_SLOT\t{ordinal}\t{activation}\t{subject}\t{low}\t{high}");
    }
}
