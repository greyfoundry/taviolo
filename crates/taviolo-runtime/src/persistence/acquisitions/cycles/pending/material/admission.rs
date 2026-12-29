//! Stable source choice and original canonical charge in the existing transaction.
use super::super::admission as canonical;
use super::*;

type StoredSourceCharge = (i64, i64, i64, i64, i64, i64, i64);

async fn original(
    c: &mut SqliteConnection,
    charge: RecurringItemCharge,
) -> Result<Option<SourceRepresentationRef>, AcquisitionError> {
    let row: Option<StoredSourceCharge> = sqlx::query_as(
        "SELECT cycle_id,job_id,identity_id,observation_id,source_cycle_id,source_sequence,source_ordinal FROM recurring_source_charges WHERE interest_id=? AND item_id=?",
    ).bind(charge.interest.get() as i64).bind(charge.item.get() as i64)
        .fetch_optional(&mut *c).await?;
    let source_mode: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=?)")
            .bind(charge.cycle.get() as i64)
            .fetch_one(&mut *c)
            .await?;
    let Some((cycle, job, identity, observation, source_cycle, sequence, ordinal)) = row else {
        return if source_mode {
            Err(AcquisitionError::Integrity)
        } else {
            Ok(None)
        };
    };
    if !source_mode
        || cycle != charge.cycle.get() as i64
        || job != charge.job.get() as i64
        || identity != charge.identity.get() as i64
        || observation_ref(c, observation, charge.interest, charge.item).await?
            != charge.observation
        || source_cycle != charge.observation.page.cycle.get() as i64
        || sequence != charge.observation.page.sequence.get() as i64
        || ordinal != i64::from(charge.observation.ordinal.get())
    {
        return Err(AcquisitionError::Integrity);
    }
    let representation: i64 = sqlx::query_scalar("SELECT representation_ordinal FROM recurring_source_charges WHERE interest_id=? AND item_id=?")
        .bind(charge.interest.get() as i64).bind(charge.item.get() as i64).fetch_one(&mut *c).await?;
    let available: i64 = sqlx::query_scalar("SELECT representation_count FROM recurring_source_items WHERE cycle_id=? AND sequence=? AND ordinal=?")
        .bind(source_cycle).bind(sequence).bind(ordinal).fetch_optional(c).await?.ok_or(AcquisitionError::Integrity)?;
    if !(1..=16).contains(&representation) || representation > available {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(SourceRepresentationRef {
        observation: charge.observation,
        ordinal: NonZeroU8::new(representation as u8).ok_or(AcquisitionError::Integrity)?,
    }))
}
pub(super) async fn check(
    c: &mut SqliteConnection,
    charge: RecurringItemCharge,
) -> Result<bool, AcquisitionError> {
    original(c, charge).await.map(|v| v.is_some())
}

pub(super) async fn insert(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
    job: AcquisitionId,
) -> Result<(), AcquisitionError> {
    let Some(CanonicalSource::Material(reference)) = input.source else {
        return Ok(());
    };
    validate_reference(reference)?;
    let result = sqlx::query("INSERT INTO recurring_source_charges(interest_id,item_id,identity_id,observation_id,cycle_id,job_id,source_cycle_id,source_sequence,source_ordinal,representation_ordinal) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(input.interest.get() as i64).bind(input.item.get() as i64)
        .bind(input.identity.get() as i64).bind(input.observation)
        .bind(cycle.get() as i64).bind(job.get() as i64)
        .bind(reference.observation.page.cycle.get() as i64)
        .bind(reference.observation.page.sequence.get() as i64)
        .bind(i64::from(reference.observation.ordinal.get()))
        .bind(i64::from(reference.ordinal.get())).execute(c).await?;
    if result.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(())
}

pub(super) async fn admit(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringSourceHttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringSourceItemAdmission, AcquisitionError> {
    admit_with_window(c, runtime, scope, input, limits, false, false).await
}
pub(super) async fn admit_with_window(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringSourceHttpItem,
    limits: RecurringAdmissionLimits,
    native_pending_window: bool,
    replay_only: bool,
) -> Result<RecurringSourceItemAdmission, AcquisitionError> {
    validate_admission(&input)?;
    let snapshot = policy(c, scope, input.cycle).await?;
    let Some(source) = pages::metadata(c, scope, input.representation.observation.page).await?
    else {
        return Err(AcquisitionError::RecurringCandidateUnavailable);
    };
    if snapshot.interest.interest.id != source.page.policy.interest.interest.id
        || snapshot.binding.source != source.page.policy.binding.source
    {
        return Err(AcquisitionError::CycleConflict);
    }
    let index = usize::from(input.representation.observation.ordinal.get()) - 1;
    let row = source
        .page
        .observations
        .get(index)
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    let receipt = canonical::read_charge(c, scope, snapshot.interest.interest.id, row.item).await?;
    if let Some(receipt) = receipt {
        if receipt.cycle != input.cycle || original(c, receipt).await? != Some(input.representation)
        {
            return Err(AcquisitionError::CycleConflict);
        }
    } else {
        if replay_only {
            return Err(AcquisitionError::RecurringCandidateUnavailable);
        }
        let current: Option<i64> = sqlx::query_scalar("SELECT observation_id FROM recurring_identity_heads WHERE interest_id=? AND identity_id=? AND item_id=?")
            .bind(snapshot.interest.interest.id.get() as i64).bind(row.identity.get() as i64)
            .bind(row.item.get() as i64).fetch_optional(&mut *c).await?;
        let current = current.ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
        if observation_ref(c, current, snapshot.interest.interest.id, row.item).await?
            != input.representation.observation
        {
            return Err(AcquisitionError::SourceRepresentationStale);
        }
        if let Some(tag) = pages::adapter(c, scope, input.cycle).await? {
            let compatible_native = native_pending_window
                && tag.expose_tag() == "rss-atom/v1"
                && matches!(source.adapter.expose_tag(), "rss2/v1" | "atom1/v1");
            if tag != source.adapter && !compatible_native {
                return Err(AcquisitionError::SourceMaterialInterface);
            }
        } else {
            let legacy: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=?) OR EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=?) OR EXISTS(SELECT 1 FROM discovery_cycle_items WHERE cycle_id=?)")
                .bind(input.cycle.get() as i64).bind(input.cycle.get() as i64).bind(input.cycle.get() as i64).fetch_one(&mut *c).await?;
            if legacy {
                let incompatible: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=?) OR EXISTS(SELECT 1 FROM discovery_cycle_items WHERE cycle_id=?)")
                    .bind(input.cycle.get() as i64).bind(input.cycle.get() as i64).fetch_one(&mut *c).await?;
                if !native_pending_window || incompatible {
                    return Err(AcquisitionError::SourceMaterialInterface);
                }
            }
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            if now < 0 {
                return Err(AcquisitionError::Clock);
            }
            let inserted = sqlx::query(
                "INSERT INTO recurring_source_modes(cycle_id,adapter_tag,created_at) VALUES(?,?,?)",
            )
            .bind(input.cycle.get() as i64)
            .bind(if native_pending_window {
                "rss-atom/v1"
            } else {
                source.adapter.expose_tag()
            })
            .bind(now)
            .execute(&mut *c)
            .await?;
            if inserted.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
        }
    }
    let selected = pages::representation(c, runtime, scope, input.representation)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    let request =
        HttpAcquisitionRequest::new(selected.source, input.max_bytes, input.max_attempts)?;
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
        Some(CanonicalSource::Material(input.representation)),
    )
    .await?;
    if original(c, admission.charge).await? != Some(input.representation) {
        return Err(AcquisitionError::Integrity);
    }
    Ok(RecurringSourceItemAdmission {
        admission,
        representation: input.representation,
    })
}
