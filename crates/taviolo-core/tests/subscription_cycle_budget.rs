use std::num::{NonZeroU32, NonZeroU128};
use taviolo_core::subscriptions::{
    CycleAdmissionReceipt, CycleBudget, CycleBudgetError, CycleBudgetSnapshot,
};

#[test]
fn six_logical_items_admit_four_and_rejections_preserve_the_cycle() {
    let mut cycle = CycleBudget::new(NonZeroU128::new(17).unwrap(), NonZeroU32::new(4).unwrap());
    for ordinal in 1..=4 {
        let receipt = cycle.admit_new().unwrap();
        assert_eq!(receipt.cycle, NonZeroU128::new(17).unwrap());
        assert_eq!(receipt.ordinal.get(), ordinal);
        assert_eq!(cycle.snapshot().admitted, ordinal);
    }
    let exhausted = cycle.snapshot();
    for _ in 0..2 {
        assert_eq!(cycle.admit_new(), Err(CycleBudgetError::Exhausted));
        assert_eq!(cycle.snapshot(), exhausted);
    }
}

#[test]
fn restored_count_is_consumed_history_instead_of_a_fresh_budget() {
    let mut original = CycleBudget::new(NonZeroU128::MIN, NonZeroU32::new(4).unwrap());
    let first = original.admit_new().unwrap();
    original.admit_new().unwrap();
    let recorded = original.snapshot();
    let mut restored = CycleBudget::from_snapshot(recorded).unwrap();
    assert_eq!(restored.snapshot(), recorded);
    assert_eq!(restored.replay(first), Ok(first));
    assert_eq!(restored.snapshot(), recorded);
    assert_eq!(restored.admit_new().unwrap().ordinal.get(), 3);
    assert_eq!(restored.admit_new().unwrap().ordinal.get(), 4);
    assert_eq!(restored.admit_new(), Err(CycleBudgetError::Exhausted));
    let again = CycleBudget::from_snapshot(restored.snapshot()).unwrap();
    assert_eq!(again.snapshot().admitted, 4);
    assert_eq!(again.replay(first), Ok(first));
}

#[test]
fn exact_receipt_replay_never_charges_even_when_exhausted_or_closed() {
    let mut cycle = CycleBudget::new(NonZeroU128::MIN, NonZeroU32::MIN);
    let receipt = cycle.admit_new().unwrap();
    let full = cycle.snapshot();
    for _ in 0..5 {
        assert_eq!(cycle.replay(receipt), Ok(receipt));
        assert_eq!(cycle.snapshot(), full);
    }
    cycle.close();
    let closed = cycle.snapshot();
    assert!(closed.closed);
    assert_eq!(cycle.replay(receipt), Ok(receipt));
    assert_eq!(cycle.snapshot(), closed);
    assert_eq!(cycle.admit_new(), Err(CycleBudgetError::Closed));
    assert_eq!(cycle.snapshot(), closed);
}

#[test]
fn closing_is_idempotent_preserves_charges_and_cannot_be_reopened() {
    let mut cycle = CycleBudget::new(NonZeroU128::MIN, NonZeroU32::new(4).unwrap());
    cycle.admit_new().unwrap();
    cycle.close();
    let closed = cycle.snapshot();
    cycle.close();
    assert_eq!(cycle.snapshot(), closed);
    let mut restored = CycleBudget::from_snapshot(closed).unwrap();
    assert_eq!(restored.admit_new(), Err(CycleBudgetError::Closed));
    assert_eq!(restored.snapshot(), closed);
    let mut empty = CycleBudget::new(NonZeroU128::new(2).unwrap(), NonZeroU32::MIN);
    empty.close();
    assert_eq!(empty.snapshot().admitted, 0);
    assert_eq!(empty.admit_new(), Err(CycleBudgetError::Closed));
}

#[test]
fn wrong_cycle_or_uncommitted_ordinal_cannot_replay_a_charge() {
    let mut cycle = CycleBudget::new(NonZeroU128::MIN, NonZeroU32::new(4).unwrap());
    let invented = CycleAdmissionReceipt {
        cycle: NonZeroU128::MIN,
        ordinal: NonZeroU32::MIN,
    };
    assert_eq!(cycle.replay(invented), Err(CycleBudgetError::StaleReceipt));
    let original = cycle.admit_new().unwrap();
    let before = cycle.snapshot();
    for receipt in [
        CycleAdmissionReceipt {
            cycle: NonZeroU128::new(2).unwrap(),
            ..original
        },
        CycleAdmissionReceipt {
            ordinal: NonZeroU32::new(2).unwrap(),
            ..original
        },
    ] {
        assert_eq!(cycle.replay(receipt), Err(CycleBudgetError::StaleReceipt));
        assert_eq!(cycle.snapshot(), before);
    }
    assert_eq!(cycle.replay(original), Ok(original));
}

#[test]
fn inconsistent_restored_snapshot_is_rejected_without_reset_or_clamp() {
    for closed in [false, true] {
        assert!(matches!(
            CycleBudget::from_snapshot(CycleBudgetSnapshot {
                cycle: NonZeroU128::MIN,
                limit: NonZeroU32::new(3).unwrap(),
                admitted: 4,
                closed,
            }),
            Err(CycleBudgetError::InvalidSnapshot)
        ));
    }
}

#[test]
fn maximum_counter_boundary_is_checked_and_independent_cycles_do_not_refill_each_other() {
    let snapshot = CycleBudgetSnapshot {
        cycle: NonZeroU128::MAX,
        limit: NonZeroU32::MAX,
        admitted: u32::MAX - 1,
        closed: false,
    };
    let mut maximum = CycleBudget::from_snapshot(snapshot).unwrap();
    let last = maximum.admit_new().unwrap();
    assert_eq!(last.ordinal, NonZeroU32::MAX);
    assert_eq!(maximum.admit_new(), Err(CycleBudgetError::Exhausted));
    assert_eq!(maximum.replay(last), Ok(last));
    let mut another = CycleBudget::new(NonZeroU128::MIN, NonZeroU32::MIN);
    let first = another.admit_new().unwrap();
    assert_eq!(another.replay(last), Err(CycleBudgetError::StaleReceipt));
    assert_eq!(maximum.replay(first), Err(CycleBudgetError::StaleReceipt));
    assert_eq!(maximum.snapshot().admitted, u32::MAX);
    assert_eq!(another.snapshot().admitted, 1);
}

#[test]
fn every_valid_small_snapshot_roundtrips_without_changing_budget_or_closure() {
    for limit in 1..=8 {
        for admitted in 0..=limit {
            for closed in [false, true] {
                let snapshot = CycleBudgetSnapshot {
                    cycle: NonZeroU128::new(72).unwrap(),
                    limit: NonZeroU32::new(limit).unwrap(),
                    admitted,
                    closed,
                };
                let cycle = CycleBudget::from_snapshot(snapshot).unwrap();
                assert_eq!(cycle.snapshot(), snapshot);
                for ordinal in 1..=admitted {
                    let receipt = CycleAdmissionReceipt {
                        cycle: snapshot.cycle,
                        ordinal: NonZeroU32::new(ordinal).unwrap(),
                    };
                    assert_eq!(cycle.replay(receipt), Ok(receipt));
                    assert_eq!(cycle.snapshot(), snapshot);
                }
            }
        }
    }
}
