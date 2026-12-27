use std::num::{NonZeroU16, NonZeroU64};
use taviolo_core::policy::ProfileError;
use taviolo_core::policy::profiles::{
    ParallelismOrigin, ParallelismRevision, ProfileResolutionError, ProfileRevisionRef,
    resolve_profile_parallelism,
};

fn reference(profile: u8, revision: u64) -> ProfileRevisionRef<u8> {
    ProfileRevisionRef {
        profile,
        revision: NonZeroU64::new(revision).unwrap(),
    }
}
fn layer(
    profile: u8,
    revision: u64,
    parent: Option<ProfileRevisionRef<u8>>,
    value: Option<u16>,
) -> ParallelismRevision<u8> {
    ParallelismRevision {
        reference: reference(profile, revision),
        parent,
        parallelism: value.map(|v| NonZeroU16::new(v).unwrap()),
    }
}

// Ignoring the named chain, selecting an implicit latest parent or applying the
// parent after the child breaks the actual resolved value and its provenance.
#[test]
fn named_chain_uses_exact_parent_revision_and_nearest_scalar() {
    let root = layer(1, 2, None, Some(3));
    let later_root = layer(1, 3, None, Some(7));
    let child = layer(2, 1, Some(root.reference), Some(5));
    let leaf = layer(3, 1, Some(child.reference), None);
    let result = resolve_profile_parallelism(
        2,
        &[later_root, leaf, root, child],
        Some(leaf.reference),
        None,
        None,
        8,
    )
    .unwrap();
    assert_eq!(result.value.get(), 5);
    assert_eq!(result.ceiling.get(), 8);
    assert_eq!(result.origin, ParallelismOrigin::Profile(child.reference));
    assert_eq!(
        result.chain,
        [leaf.reference, child.reference, root.reference]
    );
}

#[test]
fn omitted_values_defaults_and_explicit_layers_have_stable_precedence() {
    let parent = layer(1, 1, None, Some(4));
    let leaf = layer(2, 1, Some(parent.reference), None);
    for (group, operation, want, origin) in [
        (None, None, 4, ParallelismOrigin::Profile(parent.reference)),
        (Some(6), None, 6, ParallelismOrigin::GroupOverride),
        (Some(6), Some(3), 3, ParallelismOrigin::OperationOverride),
    ] {
        let resolved = resolve_profile_parallelism(
            2,
            &[leaf, parent],
            Some(leaf.reference),
            group,
            operation,
            8,
        )
        .unwrap();
        assert_eq!(resolved.value.get(), want);
        assert_eq!(resolved.origin, origin);
        assert_eq!(resolved.chain, [leaf.reference, parent.reference]);
    }
    let empty = layer(3, 1, None, None);
    let resolved =
        resolve_profile_parallelism(2, &[empty], Some(empty.reference), None, None, 8).unwrap();
    assert_eq!(resolved.value.get(), 2);
    assert_eq!(resolved.origin, ParallelismOrigin::Default);
    let resolved = resolve_profile_parallelism::<u8>(2, &[], None, None, None, 8).unwrap();
    assert_eq!(resolved.value.get(), 2);
    assert!(resolved.chain.is_empty());
}

#[test]
fn current_ceiling_and_zero_validation_cannot_be_inherited_or_clamped() {
    let parent = layer(1, 1, None, Some(9));
    let leaf = layer(2, 1, Some(parent.reference), Some(3));
    assert_eq!(
        resolve_profile_parallelism(2, &[parent, leaf], Some(leaf.reference), None, None, 4)
            .unwrap()
            .value
            .get(),
        3
    );
    assert_eq!(
        resolve_profile_parallelism(2, &[parent], Some(parent.reference), None, None, 8),
        Err(ProfileResolutionError::Policy(
            ProfileError::ExceedsCeiling {
                requested: 9,
                ceiling: 8
            }
        ))
    );
    assert_eq!(
        resolve_profile_parallelism(2, &[parent], Some(parent.reference), None, Some(3), 4)
            .unwrap()
            .value
            .get(),
        3
    );
    assert_eq!(
        resolve_profile_parallelism(2, &[parent], Some(parent.reference), None, Some(3), 2),
        Err(ProfileResolutionError::Policy(
            ProfileError::ExceedsCeiling {
                requested: 3,
                ceiling: 2
            }
        ))
    );
    for (group, operation) in [(Some(0), None), (None, Some(0))] {
        assert_eq!(
            resolve_profile_parallelism(2, &[parent], Some(parent.reference), group, operation, 8),
            Err(ProfileResolutionError::Policy(ProfileError::Zero))
        );
    }
    // Invalid inherited candidates are replaced before final validation, exactly
    // as in the existing scalar rule. Current ceiling validation still comes first.
    assert_eq!(
        resolve_profile_parallelism::<u8>(0, &[], None, Some(0), Some(3), 8)
            .unwrap()
            .value
            .get(),
        3
    );
    assert_eq!(
        resolve_profile_parallelism::<u8>(0, &[], None, None, Some(0), 0),
        Err(ProfileResolutionError::Policy(ProfileError::InvalidCeiling))
    );
}

#[test]
fn missing_exact_parent_never_falls_back_to_a_later_revision_or_override() {
    let parent = layer(1, 2, None, Some(3));
    let absent = reference(1, 1);
    let child = layer(2, 1, Some(absent), Some(4));
    assert_eq!(
        resolve_profile_parallelism(2, &[child, parent], Some(child.reference), None, Some(3), 8),
        Err(ProfileResolutionError::MissingRevision {
            reference: absent,
            path: vec![child.reference, absent]
        })
    );
    assert_eq!(
        resolve_profile_parallelism(2, &[parent], Some(absent), None, None, 8),
        Err(ProfileResolutionError::MissingRevision {
            reference: absent,
            path: vec![absent]
        })
    );
}

#[test]
fn cycles_report_the_exact_bounded_path_even_with_an_operation_override() {
    let self_cycle = layer(1, 1, Some(reference(1, 1)), Some(3));
    assert_eq!(
        resolve_profile_parallelism(
            2,
            &[self_cycle],
            Some(self_cycle.reference),
            None,
            Some(4),
            8
        ),
        Err(ProfileResolutionError::Cycle {
            path: vec![reference(1, 1), reference(1, 1)]
        })
    );
    let a = layer(1, 1, Some(reference(2, 1)), None);
    let b = layer(2, 1, Some(a.reference), None);
    assert_eq!(
        resolve_profile_parallelism(2, &[a, b], Some(a.reference), None, None, 8),
        Err(ProfileResolutionError::Cycle {
            path: vec![a.reference, b.reference, a.reference]
        })
    );
    // Different revisions of one identity are distinct nodes, not a false cycle.
    let old = layer(1, 1, None, Some(3));
    let new = layer(1, 2, Some(old.reference), None);
    assert_eq!(
        resolve_profile_parallelism(2, &[old, new], Some(new.reference), None, None, 8)
            .unwrap()
            .chain,
        [new.reference, old.reference]
    );
    let ring: Vec<_> = (1..=16)
        .map(|n| {
            layer(
                n,
                1,
                Some(reference(if n == 16 { 1 } else { n + 1 }, 1)),
                None,
            )
        })
        .collect();
    match resolve_profile_parallelism(2, &ring, Some(reference(1, 1)), None, None, 8).unwrap_err() {
        ProfileResolutionError::Cycle { path } => {
            assert_eq!(path.len(), 17);
            assert_eq!(path[0], reference(1, 1));
            assert_eq!(path[16], reference(1, 1));
        }
        _ => panic!("the closing cycle is reported without an unbounded walk"),
    }
}

#[test]
fn sixteen_revisions_fit_but_the_seventeenth_requires_an_explicit_depth_error() {
    let layers: Vec<_> = (1..=17)
        .map(|n| {
            layer(
                n,
                1,
                if n == 1 {
                    None
                } else {
                    Some(reference(n - 1, 1))
                },
                None,
            )
        })
        .collect();
    let sixteen =
        resolve_profile_parallelism(2, &layers, Some(reference(16, 1)), None, None, 8).unwrap();
    assert_eq!(sixteen.chain.len(), 16);
    assert_eq!(sixteen.chain[15], reference(1, 1));
    let error = resolve_profile_parallelism(2, &layers, Some(reference(17, 1)), None, Some(3), 8)
        .unwrap_err();
    match error {
        ProfileResolutionError::DepthExceeded { path, next } => {
            assert_eq!(path.len(), 16);
            assert_eq!(path[0], reference(17, 1));
            assert_eq!(path[15], reference(2, 1));
            assert_eq!(next, reference(1, 1));
        }
        _ => panic!("depth must be explicit"),
    }
}

#[test]
fn ambiguous_duplicate_revisions_and_oversized_packets_are_rejected() {
    let a = layer(1, 1, None, Some(3));
    let mut duplicate = a;
    duplicate.parallelism = NonZeroU16::new(5);
    assert_eq!(
        resolve_profile_parallelism(2, &[a, duplicate], Some(a.reference), None, None, 8),
        Err(ProfileResolutionError::DuplicateRevision(a.reference))
    );
    let packet: Vec<_> = (1..=65).map(|n| layer(n, 1, None, Some(3))).collect();
    assert_eq!(
        resolve_profile_parallelism(2, &packet[..64], Some(reference(1, 1)), None, None, 8)
            .unwrap()
            .value
            .get(),
        3
    );
    assert_eq!(
        resolve_profile_parallelism(2, &packet, Some(reference(1, 1)), None, None, 8),
        Err(ProfileResolutionError::PacketTooLarge)
    );
    assert_eq!(
        resolve_profile_parallelism(2, &packet, None, None, None, 0),
        Err(ProfileResolutionError::Policy(ProfileError::InvalidCeiling))
    );
}

#[test]
fn packet_order_does_not_change_resolution_and_unselected_nodes_are_not_certified() {
    let root = layer(1, 1, None, Some(3));
    let leaf = layer(2, 1, Some(root.reference), None);
    let unrelated = layer(3, 1, Some(reference(3, 1)), Some(7));
    let expected =
        resolve_profile_parallelism(2, &[root, leaf], Some(leaf.reference), None, None, 8).unwrap();
    for packet in [
        [leaf, root, unrelated],
        [root, unrelated, leaf],
        [unrelated, leaf, root],
    ] {
        assert_eq!(
            resolve_profile_parallelism(2, &packet, Some(leaf.reference), None, None, 8).unwrap(),
            expected
        );
    }
}
