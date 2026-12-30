//! Exact original-link provenance joins the existing permanent canonical HTTP charge.
use super::super::admission as canonical;
use super::*;

type Stored = (i64, i64, i64, i64, i64, i64, i64, i64);
async fn original(
    c: &mut SqliteConnection,
    charge: RecurringItemCharge,
) -> Result<Option<Opds2RepresentationRef>, AcquisitionError> {
    let row:Option<Stored>=sqlx::query_as("SELECT cycle_id,job_id,identity_id,observation_id,source_cycle_id,source_sequence,source_ordinal,representation_ordinal FROM recurring_opds2_charges WHERE interest_id=? AND item_id=?")
        .bind(charge.interest.get() as i64).bind(charge.item.get() as i64).fetch_optional(&mut *c).await?;
    let mode: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=?)")
            .bind(charge.cycle.get() as i64)
            .fetch_one(&mut *c)
            .await?;
    let origin:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_items WHERE cycle_id=? AND sequence=? AND ordinal=?)")
        .bind(charge.observation.page.cycle.get() as i64).bind(charge.observation.page.sequence.get() as i64).bind(i64::from(charge.observation.ordinal.get())).fetch_one(&mut *c).await?;
    let Some((cycle, job, identity, observation, source_cycle, sequence, ordinal, representation)) =
        row
    else {
        return if mode || origin {
            Err(AcquisitionError::Integrity)
        } else {
            Ok(None)
        };
    };
    if !mode
        || !origin
        || cycle != charge.cycle.get() as i64
        || job != charge.job.get() as i64
        || identity != charge.identity.get() as i64
        || observation_ref(c, observation, charge.interest, charge.item).await?
            != charge.observation
        || source_cycle != charge.observation.page.cycle.get() as i64
        || sequence != charge.observation.page.sequence.get() as i64
        || ordinal != i64::from(charge.observation.ordinal.get())
        || !(1..=64).contains(&representation)
    {
        return Err(AcquisitionError::Integrity);
    }
    let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_items i JOIN recurring_opds2_pages p ON p.cycle_id=i.cycle_id AND p.sequence=i.sequence JOIN recurring_opds2_modes m ON m.cycle_id=? WHERE i.cycle_id=? AND i.sequence=? AND i.ordinal=? AND i.representation_count>=? AND p.interest_id=? AND p.catalog_source_id=m.source_id)")
        .bind(cycle).bind(source_cycle).bind(sequence).bind(ordinal).bind(representation).bind(charge.interest.get() as i64).fetch_one(c).await?;
    if !valid {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(Opds2RepresentationRef {
        observation: charge.observation,
        ordinal: NonZeroU8::new(representation as u8).ok_or(AcquisitionError::Integrity)?,
    }))
}
pub(super) async fn check(
    c: &mut SqliteConnection,
    charge: RecurringItemCharge,
) -> Result<(), AcquisitionError> {
    original(c, charge).await.map(|_| ())
}
pub(super) async fn insert(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
    job: AcquisitionId,
) -> Result<(), AcquisitionError> {
    let reference = match input.source {
        Some(CanonicalSource::Opds2(v)) => v,
        // Each source owner proves its own complete typed companion.
        // Native guards keep the source modes mutually exclusive.
        Some(CanonicalSource::Material(_) | CanonicalSource::Opds12(_)) => return Ok(()),
        _ => {
            let required:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=?) OR EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_opds2_items i ON i.cycle_id=o.cycle_id AND i.sequence=o.sequence AND i.ordinal=o.ordinal WHERE o.id=?)")
                .bind(cycle.get() as i64).bind(input.observation).fetch_one(c).await?;
            return if required {
                Err(AcquisitionError::SourceMaterialInterface)
            } else {
                Ok(())
            };
        }
    };
    validate_reference(reference)?;
    let inserted=sqlx::query("INSERT INTO recurring_opds2_charges(interest_id,item_id,identity_id,observation_id,cycle_id,job_id,source_cycle_id,source_sequence,source_ordinal,representation_ordinal) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(input.interest.get() as i64).bind(input.item.get() as i64).bind(input.identity.get() as i64).bind(input.observation)
        .bind(cycle.get() as i64).bind(job.get() as i64).bind(reference.observation.page.cycle.get() as i64)
        .bind(reference.observation.page.sequence.get() as i64).bind(i64::from(reference.observation.ordinal.get())).bind(i64::from(reference.ordinal.get())).execute(c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(())
}
pub(super) async fn admit(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringOpds2HttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringOpds2ItemAdmission, AcquisitionError> {
    validate_admission(&input)?;
    let owned =
        super::super::super::opds_runs::completed_capture_mode(c, runtime, scope, input.cycle)
            .await?;
    if owned.is_none() {
        super::super::super::feed_runs::require_unowned_cycle(c, scope, input.cycle).await?;
    }
    let replay_only = owned == Some(super::super::super::opds_runs::Opds2RunMode::PendingDrain);
    let kind = owned.map(|mode| match mode {
        super::super::super::opds_runs::Opds2RunMode::Observe => 0,
        super::super::super::opds_runs::Opds2RunMode::PendingDrain => 1,
    });
    admit_inner(c, runtime, scope, input, limits, kind, replay_only).await
}
pub(super) async fn admit_from_pending(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: super::super::super::opds_runs::PendingOpds2Lease,
    input: RecurringOpds2HttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringOpds2ItemAdmission, AcquisitionError> {
    validate_admission(&input)?;
    let record =
        super::super::super::opds_runs::active_pending_cycle(c, runtime, scope, lease).await?;
    if record.trigger.cycle.id != input.cycle {
        return Err(AcquisitionError::CycleConflict);
    }
    admit_inner(c, runtime, scope, input, limits, Some(1), false).await
}
async fn admit_inner(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringOpds2HttpItem,
    limits: RecurringAdmissionLimits,
    owned: Option<i64>,
    replay_only: bool,
) -> Result<RecurringOpds2ItemAdmission, AcquisitionError> {
    let snapshot = policy(c, scope, input.cycle).await?;
    let source = pages::metadata(c, scope, input.representation.observation.page.cycle)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    if source.page.policy.interest.interest.id != snapshot.interest.interest.id
        || source.page.policy.binding.source != snapshot.binding.source
    {
        return Err(AcquisitionError::CycleConflict);
    }
    if source.page.reference != input.representation.observation.page {
        return Err(AcquisitionError::RecurringCandidateUnavailable);
    }
    let row = source
        .page
        .observations
        .get(usize::from(input.representation.observation.ordinal.get()) - 1)
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    let receipt = canonical::read_charge(c, scope, snapshot.interest.interest.id, row.item).await?;
    if replay_only && receipt.is_none() {
        return Err(AcquisitionError::CycleClosed);
    }
    if let Some(receipt) = receipt {
        if receipt.cycle != input.cycle || original(c, receipt).await? != Some(input.representation)
        {
            return Err(AcquisitionError::CycleConflict);
        }
    } else {
        if !interest(c, scope, snapshot.interest.interest.id)
            .await?
            .enabled
        {
            return Err(AcquisitionError::RecurringInterestDisabled);
        }
        let current:Option<i64>=sqlx::query_scalar("SELECT observation_id FROM recurring_identity_heads WHERE interest_id=? AND identity_id=? AND item_id=?")
            .bind(snapshot.interest.interest.id.get() as i64).bind(row.identity.get() as i64).bind(row.item.get() as i64).fetch_optional(&mut *c).await?;
        let current = current.ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
        if observation_ref(c, current, snapshot.interest.interest.id, row.item).await?
            != input.representation.observation
        {
            return Err(AcquisitionError::SourceRepresentationStale);
        }
    }
    let selected = pages::representation(c, runtime, scope, input.representation)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    if selected.kind != OpdsLinkKind::DirectDownload {
        return Err(AcquisitionError::Opds2ResolutionRequired);
    }
    let address = selected
        .source
        .ok_or(AcquisitionError::Opds2ResolutionRequired)?;
    // Source-declared original size and media type are not HTTP transfer guarantees.
    let request = HttpAcquisitionRequest::new(address, input.max_bytes, input.max_attempts)?;
    if let Some(kind) = owned {
        if kind == 1 {
            pages::bind_mode_inner(c, scope, input.cycle, 1).await?;
        }
        if pages::mode(c, scope, input.cycle).await? != Some(kind) {
            return Err(AcquisitionError::Opds2RunInterface);
        }
    } else {
        pages::bind_mode(c, scope, input.cycle, 1).await?;
    }
    let admission = canonical::admit_with_source(
        c,
        runtime,
        scope,
        RecurringHttpItem {
            cycle: input.cycle,
            item: row.item,
            identity: row.identity,
            request_key: input.request_key,
            request,
        },
        limits,
        Some(CanonicalSource::Opds2(input.representation)),
    )
    .await?;
    if original(c, admission.charge).await? != Some(input.representation) {
        return Err(AcquisitionError::Integrity);
    }
    Ok(RecurringOpds2ItemAdmission {
        admission,
        representation: input.representation,
    })
}
