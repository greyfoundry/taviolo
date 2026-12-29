//! Original collection structure and explicit owned selection in the caller's transaction.
use super::*;
use crate::{
    adapters::sources::opds::{OpdsCatalog, OpdsPublication},
    persistence::acquisitions::ResolvedOpds2Catalog,
};

pub(super) fn publications(
    catalog: &OpdsCatalog,
    collection: Opds2Collection,
) -> Result<&[OpdsPublication], AcquisitionError> {
    collection.stored()?;
    match collection {
        Opds2Collection::Root => Ok(catalog.publications()),
        Opds2Collection::Group(ordinal) => catalog
            .groups()
            .get(usize::from(ordinal.get()) - 1)
            .map(crate::adapters::sources::opds::OpdsGroup::publications)
            .ok_or(AcquisitionError::InvalidOpds2Projection),
    }
}

pub(super) async fn selected(
    c: &mut SqliteConnection,
    cycle: DiscoveryCycleId,
    catalog: &Opds2CatalogRecord,
) -> Result<Option<(Opds2Collection, usize)>, AcquisitionError> {
    // Only genuine published-layout unit fixtures execute before migration33.
    // Production owners always validate the complete current manifest at open.
    #[cfg(test)]
    {
        let present:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='recurring_opds2_collection_selections')").fetch_one(&mut *c).await?;
        if !present {
            return Ok(None);
        }
    }
    let row:Option<(i64,i64,i64,i64)>=sqlx::query_as("SELECT s.source_id,s.revision,s.ordinal,m.publication_count FROM recurring_opds2_collection_selections s JOIN discovery_opds2_collection_members m ON m.source_id=s.source_id AND m.revision=s.revision AND m.ordinal=s.ordinal JOIN discovery_opds2_collection_map_completions a ON a.source_id=s.source_id AND a.revision=s.revision JOIN recurring_opds2_observations o ON o.run_id=s.run_id AND o.catalog_source=s.source_id AND o.catalog_revision=s.revision JOIN recurring_opds2_runs r ON r.id=o.run_id AND r.cycle_id=s.cycle_id AND r.mode=0 AND r.phase=4 WHERE s.cycle_id=?")
        .bind(cycle.get() as i64).fetch_optional(&mut *c).await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recurring_opds2_collection_selections WHERE cycle_id=?)",
    )
    .bind(cycle.get() as i64)
    .fetch_one(&mut *c)
    .await?;
    let Some((source, revision, ordinal, count)) = row else {
        return if exists {
            Err(AcquisitionError::Integrity)
        } else {
            Ok(None)
        };
    };
    if source != catalog.reference.source.get() as i64
        || revision != catalog.reference.revision.get() as i64
        || !(0..=256).contains(&count)
        || ordinal > i64::from(catalog.groups)
    {
        return Err(AcquisitionError::Integrity);
    }
    let members:Vec<(i64,i64)>=sqlx::query_as("SELECT ordinal,publication_count FROM discovery_opds2_collection_members WHERE source_id=? AND revision=? ORDER BY ordinal LIMIT 66")
        .bind(source).bind(revision).fetch_all(c).await?;
    if members.len() != usize::from(catalog.groups) + 1
        || members.first() != Some(&(0, i64::from(catalog.root_publications)))
        || members
            .iter()
            .enumerate()
            .any(|(i, (o, n))| *o != i as i64 || !(0..=256).contains(n))
        || members.iter().map(|(_, n)| *n).sum::<i64>() != i64::from(catalog.publications)
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some((Opds2Collection::load(ordinal)?, count as usize)))
}

pub(super) async fn record(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
    raw: &ResolvedOpds2Catalog,
    collection: Opds2Collection,
) -> Result<(), AcquisitionError> {
    let ordinal = collection.stored()?;
    publications(raw.catalog(), collection)?;
    let counts = ensure_map(c, raw).await?;
    let catalog = &raw.record;
    let source = catalog.reference.source.get() as i64;
    let revision = catalog.reference.revision.get() as i64;
    let run:Option<i64>=sqlx::query_scalar("SELECT r.id FROM recurring_opds2_runs r JOIN recurring_opds2_observations o ON o.run_id=r.id JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.cycle_id=? AND r.mode=0 AND r.phase=4 AND d.principal_id=? AND d.library_id=? AND o.catalog_source=? AND o.catalog_revision=?")
        .bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(source).bind(revision).fetch_optional(&mut *c).await?;
    let run = run.ok_or(AcquisitionError::Opds2RunInterface)?;
    let inserted=sqlx::query("INSERT INTO recurring_opds2_collection_selections(cycle_id,run_id,source_id,revision,ordinal) VALUES(?,?,?,?,?)")
        .bind(cycle.get() as i64).bind(run).bind(source).bind(revision).bind(ordinal).execute(&mut *c).await?;
    if inserted.rows_affected() != 1
        || selected(c, cycle, catalog).await? != Some((collection, counts[ordinal as usize]))
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(())
}

pub(super) async fn ensure_map(
    c: &mut SqliteConnection,
    raw: &ResolvedOpds2Catalog,
) -> Result<Vec<usize>, AcquisitionError> {
    let catalog = &raw.record;
    let source = catalog.reference.source.get() as i64;
    let revision = catalog.reference.revision.get() as i64;
    let counts = std::iter::once(raw.catalog().publications().len())
        .chain(
            raw.catalog()
                .groups()
                .iter()
                .map(|g| g.publications().len()),
        )
        .collect::<Vec<_>>();
    if counts.len() != usize::from(catalog.groups) + 1
        || counts[0] != usize::from(catalog.root_publications)
        || counts.iter().sum::<usize>() != usize::from(catalog.publications)
    {
        return Err(AcquisitionError::Integrity);
    }
    let complete:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_opds2_collection_map_completions WHERE source_id=? AND revision=?)").bind(source).bind(revision).fetch_one(&mut *c).await?;
    if !complete {
        let inserted = sqlx::query(
            "INSERT INTO discovery_opds2_collection_maps(source_id,revision) VALUES(?,?)",
        )
        .bind(source)
        .bind(revision)
        .execute(&mut *c)
        .await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
        for (i, count) in counts.iter().enumerate() {
            let inserted=sqlx::query("INSERT INTO discovery_opds2_collection_members(source_id,revision,ordinal,publication_count) VALUES(?,?,?,?)").bind(source).bind(revision).bind(i as i64).bind(*count as i64).execute(&mut *c).await?;
            if inserted.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
        }
        let inserted=sqlx::query("INSERT INTO discovery_opds2_collection_map_completions(source_id,revision) VALUES(?,?)").bind(source).bind(revision).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let original:Vec<(i64,i64)>=sqlx::query_as("SELECT ordinal,publication_count FROM discovery_opds2_collection_members WHERE source_id=? AND revision=? ORDER BY ordinal LIMIT 66")
        .bind(source).bind(revision).fetch_all(&mut *c).await?;
    if original
        != counts
            .iter()
            .enumerate()
            .map(|(i, n)| (i as i64, *n as i64))
            .collect::<Vec<_>>()
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(counts)
}
