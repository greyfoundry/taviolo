use taviolo_core::security::{Action, Grant, LibraryId, PrincipalId, is_allowed};

#[test]
fn access_requires_one_complete_match_and_operator_permission() {
    let owner = PrincipalId(1);
    let other = PrincipalId(2);
    let private = LibraryId(10);
    let elsewhere = LibraryId(20);
    let grants = [Grant {
        principal: owner,
        library: private,
        action: Action::ReadCatalogue,
    }];

    for principal in [owner, other] {
        for library in [private, elsewhere] {
            for action in [Action::ReadCatalogue, Action::CreateJob] {
                for operator_permits in [false, true] {
                    let expected = principal == owner
                        && library == private
                        && action == Action::ReadCatalogue
                        && operator_permits;
                    assert_eq!(
                        is_allowed(&grants, principal, library, action, operator_permits),
                        expected,
                        "{principal:?}/{library:?}/{action:?}/{operator_permits}"
                    );
                }
            }
        }
    }
    assert!(!is_allowed(
        &[],
        owner,
        private,
        Action::ReadCatalogue,
        true
    ));
}

#[test]
fn partial_matches_across_grants_do_not_combine() {
    let grants = [
        Grant {
            principal: PrincipalId(1),
            library: LibraryId(20),
            action: Action::ReadCatalogue,
        },
        Grant {
            principal: PrincipalId(2),
            library: LibraryId(10),
            action: Action::ReadCatalogue,
        },
        Grant {
            principal: PrincipalId(1),
            library: LibraryId(10),
            action: Action::CreateJob,
        },
    ];
    assert!(!is_allowed(
        &grants,
        PrincipalId(1),
        LibraryId(10),
        Action::ReadCatalogue,
        true
    ));
}

#[test]
fn unrelated_and_duplicate_grants_do_not_change_a_valid_match() {
    let matching = Grant {
        principal: PrincipalId(1),
        library: LibraryId(10),
        action: Action::ReadCatalogue,
    };
    let grants = [
        Grant {
            principal: PrincipalId(2),
            ..matching
        },
        matching,
        matching,
    ];
    assert!(is_allowed(
        &grants,
        matching.principal,
        matching.library,
        matching.action,
        true
    ));
    assert!(!is_allowed(
        &grants,
        matching.principal,
        matching.library,
        matching.action,
        false
    ));
}
