//! Bounded, pure resolution of exact immutable parallelism profile revisions.
//! Identities are supplied by the caller; this module grants no authority.

use super::{ProfileError, resolve_parallelism};
use std::{
    fmt,
    num::{NonZeroU16, NonZeroU64},
};

/// Maximum selected ancestry, including the selected revision.
pub const MAX_PROFILE_DEPTH: usize = 16;
/// Maximum relevant revisions in one resolution packet, not a library quota.
pub const MAX_PROFILE_PACKET: usize = 64;

/// Exact revision of a caller-defined, already validated scoped identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileRevisionRef<Id> {
    pub profile: Id,
    pub revision: NonZeroU64,
}

/// One immutable typed revision. Omitted scalar inherits; it cannot clear a
/// hard constraint. Parent references never select an implicit latest revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParallelismRevision<Id> {
    pub reference: ProfileRevisionRef<Id>,
    pub parent: Option<ProfileRevisionRef<Id>>,
    pub parallelism: Option<NonZeroU16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParallelismOrigin<Id> {
    Default,
    Profile(ProfileRevisionRef<Id>),
    GroupOverride,
    OperationOverride,
}

/// Explainable observation, not a reservation or future permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedParallelism<Id> {
    pub value: NonZeroU16,
    pub ceiling: NonZeroU16,
    pub origin: ParallelismOrigin<Id>,
    /// Selected revision to root, at most16 entries.
    pub chain: Vec<ProfileRevisionRef<Id>>,
}

/// Structured paths are deliberate explanation data; Display omits identities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileResolutionError<Id> {
    Policy(ProfileError),
    PacketTooLarge,
    DuplicateRevision(ProfileRevisionRef<Id>),
    MissingRevision {
        reference: ProfileRevisionRef<Id>,
        path: Vec<ProfileRevisionRef<Id>>,
    },
    Cycle {
        path: Vec<ProfileRevisionRef<Id>>,
    },
    DepthExceeded {
        path: Vec<ProfileRevisionRef<Id>>,
        next: ProfileRevisionRef<Id>,
    },
}
impl<Id> fmt::Display for ProfileResolutionError<Id> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Policy(_) => "profile parallelism violates current limits",
            Self::PacketTooLarge => "profile resolution packet is too large",
            Self::DuplicateRevision(_) => "profile resolution contains a duplicate revision",
            Self::MissingRevision { .. } => "profile resolution requires a missing exact revision",
            Self::Cycle { .. } => "profile inheritance contains a cycle",
            Self::DepthExceeded { .. } => "profile inheritance exceeds the depth limit",
        })
    }
}
impl<Id: fmt::Debug> std::error::Error for ProfileResolutionError<Id> {}

/// Resolves defaults, the nearest named scalar, group replacement and operation
/// replacement, in that order, against the supplied current operator ceiling.
/// No IO, latest-revision lookup, persistence or authentication is performed.
///
/// # Errors
/// Rejects invalid current limits and invalid selected ancestry. Explicit
/// replacement cannot excuse an unresolved or cyclic selected chain.
pub fn resolve_profile_parallelism<Id: Copy + Eq>(
    default: u16,
    revisions: &[ParallelismRevision<Id>],
    selected: Option<ProfileRevisionRef<Id>>,
    group: Option<u16>,
    operation: Option<u16>,
    ceiling: u16,
) -> Result<ResolvedParallelism<Id>, ProfileResolutionError<Id>> {
    if ceiling == 0 {
        return Err(ProfileResolutionError::Policy(ProfileError::InvalidCeiling));
    }
    if revisions.len() > MAX_PROFILE_PACKET {
        return Err(ProfileResolutionError::PacketTooLarge);
    }
    for (index, revision) in revisions.iter().enumerate() {
        if revisions[..index]
            .iter()
            .any(|earlier| earlier.reference == revision.reference)
        {
            return Err(ProfileResolutionError::DuplicateRevision(
                revision.reference,
            ));
        }
    }
    let mut chain = Vec::with_capacity(MAX_PROFILE_DEPTH);
    let mut next = selected;
    let mut inherited = None;
    while let Some(reference) = next {
        if chain.contains(&reference) {
            chain.push(reference);
            return Err(ProfileResolutionError::Cycle { path: chain });
        }
        if chain.len() == MAX_PROFILE_DEPTH {
            return Err(ProfileResolutionError::DepthExceeded {
                path: chain,
                next: reference,
            });
        }
        chain.push(reference);
        let revision = revisions
            .iter()
            .find(|entry| entry.reference == reference)
            .ok_or_else(|| ProfileResolutionError::MissingRevision {
                reference,
                path: chain.clone(),
            })?;
        if inherited.is_none() {
            inherited = revision.parallelism.map(|value| (reference, value.get()));
        }
        next = revision.parent;
    }
    let (requested, origin) = if let Some(value) = operation {
        (value, ParallelismOrigin::OperationOverride)
    } else if let Some(value) = group {
        (value, ParallelismOrigin::GroupOverride)
    } else if let Some((reference, value)) = inherited {
        (value, ParallelismOrigin::Profile(reference))
    } else {
        (default, ParallelismOrigin::Default)
    };
    let value = resolve_parallelism(default, Some(requested), ceiling)
        .map_err(ProfileResolutionError::Policy)?;
    Ok(ResolvedParallelism {
        value,
        ceiling: NonZeroU16::new(ceiling).expect("validated ceiling"),
        origin,
        chain,
    })
}
