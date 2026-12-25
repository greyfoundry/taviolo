use taviolo_core::policy::{ProfileError, resolve_parallelism};

#[test]
fn explicit_override_replaces_inherited_value() {
    assert_eq!(resolve_parallelism(2, None, 8).unwrap().get(), 2);
    assert_eq!(resolve_parallelism(2, Some(6), 8).unwrap().get(), 6);
    assert_eq!(resolve_parallelism(0, Some(3), 8).unwrap().get(), 3);
    assert_eq!(resolve_parallelism(9, Some(3), 8).unwrap().get(), 3);
}

#[test]
fn zero_values_and_invalid_operator_ceiling_are_rejected() {
    assert_eq!(resolve_parallelism(2, Some(0), 8), Err(ProfileError::Zero));
    assert_eq!(resolve_parallelism(0, None, 8), Err(ProfileError::Zero));
    assert_eq!(
        resolve_parallelism(2, None, 0),
        Err(ProfileError::InvalidCeiling)
    );
    assert_eq!(
        resolve_parallelism(0, Some(0), 0),
        Err(ProfileError::InvalidCeiling)
    );
}

#[test]
fn above_ceiling_values_report_exact_request_instead_of_clamping() {
    let expected = Err(ProfileError::ExceedsCeiling {
        requested: 9,
        ceiling: 8,
    });
    assert_eq!(resolve_parallelism(2, Some(9), 8), expected);
    assert_eq!(resolve_parallelism(9, None, 8), expected);
}

#[test]
fn boundary_values_are_preserved_without_overflow() {
    assert_eq!(resolve_parallelism(1, None, 1).unwrap().get(), 1);
    assert_eq!(resolve_parallelism(8, None, 8).unwrap().get(), 8);
    assert_eq!(
        resolve_parallelism(u16::MAX, None, u16::MAX).unwrap().get(),
        u16::MAX
    );
    assert_eq!(
        resolve_parallelism(1, Some(u16::MAX), u16::MAX - 1),
        Err(ProfileError::ExceedsCeiling {
            requested: u16::MAX,
            ceiling: u16::MAX - 1,
        })
    );
}

#[test]
fn every_requested_value_obeys_the_same_inherited_and_explicit_ceiling() {
    for requested in 0..=u16::MAX {
        let inherited = resolve_parallelism(requested, None, 8);
        let explicit = resolve_parallelism(2, Some(requested), 8);
        assert_eq!(inherited, explicit);
        match requested {
            0 => assert_eq!(inherited, Err(ProfileError::Zero)),
            1..=8 => assert_eq!(inherited.unwrap().get(), requested),
            _ => assert_eq!(
                inherited,
                Err(ProfileError::ExceedsCeiling {
                    requested,
                    ceiling: 8
                })
            ),
        }
    }
}
