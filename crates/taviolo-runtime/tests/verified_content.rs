use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::num::{NonZeroU16, NonZeroU32};
use std::path::Path;
use std::time::{Duration, Instant};
use taviolo_core::jobs::JobState;
use taviolo_core::security::Action;
use taviolo_runtime::content::{ContentError, LocalContent};
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionCapacity, AcquisitionClaim, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
};
use taviolo_runtime::persistence::local_authority::{
    ProvisionedScope, ProvisioningKey, provision_local_scope,
};
use taviolo_runtime::persistence::store::StoreOwner;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn controlled_native_producer_stores_bytes_then_reads_them_with_the_source_closed() {
    // Only a controlled fixture adapter; this does not implement the production HTTP source.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let payload = vec![0x5a; 2 * taviolo_runtime::content::MAX_CHUNK + 17];
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup_source(
        root.path(),
        payload.len() as u64 + 1,
        &format!("http://{address}/native-fixture"),
    );
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut stage = content.begin(claim.lease).unwrap();
    std::thread::scope(|threads| {
        let bytes = &payload;
        let server = threads.spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::yield_now()
                    }
                    Err(error) => panic!("controlled listener failed: {error:?}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            {
                let mut request = BufReader::new((&mut stream).take(4097));
                let mut total = 0;
                loop {
                    let mut line = String::new();
                    let read = request.read_line(&mut line).unwrap();
                    assert!(read > 0);
                    total += read;
                    assert!(total <= 4096);
                    if line == "\r\n" {
                        break;
                    }
                }
            }
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            stream.write_all(bytes).unwrap();
        });
        let mut source = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
        source
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        source
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        source
            .write_all(
                b"GET /native-fixture HTTP/1.1\r\nHost: fixture\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        let mut source = BufReader::new(source);
        let mut total = 0;
        loop {
            let mut line = String::new();
            source.read_line(&mut line).unwrap();
            total += line.len();
            assert!(total < 4096);
            if line == "\r\n" {
                break;
            }
        }
        let mut buffer = [0; 65536];
        let mut offset = 0;
        loop {
            let n = source.read(&mut buffer).unwrap();
            if n == 0 {
                break;
            }
            offset = stage.append(offset, &buffer[..n]).unwrap();
        }
        assert_eq!(offset, payload.len() as u64);
        server.join().unwrap();
    });
    assert!(TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_err());
    let asset = stage.seal().unwrap().publish().unwrap().commit().unwrap();
    let mut reader = content
        .open_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    let mut copied = Vec::new();
    let mut verified = false;
    while let Some(chunk) = reader.next_chunk().unwrap() {
        copied.extend_from_slice(chunk.bytes());
        verified |= chunk.verified();
    }
    assert_eq!(copied, payload);
    assert!(verified);
    drop(reader);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn reader_permits_scope_and_current_grants_are_checked_before_more_bytes_are_exposed() {
    let root = tempfile::tempdir().unwrap();
    let max = taviolo_runtime::content::MAX_CHUNK;
    let (scope, owner, claim) = setup(root.path(), (max * 2) as u64);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut stage = content.begin(claim.lease).unwrap();
    let bytes = vec![0x33; max];
    stage.append(0, &bytes).unwrap();
    stage.append(max as u64, b"tail").unwrap();
    let asset = stage.seal().unwrap().publish().unwrap().commit().unwrap();
    assert!(matches!(
        content.open_asset(scope.principal, scope.library, asset.id, false),
        Err(ContentError::Denied)
    ));
    let other = block_on(
        owner
            .client()
            .provision_local_scope(&ProvisioningKey::parse("other-reader").unwrap()),
    )
    .unwrap();
    assert!(matches!(
        content.open_asset(other.principal, other.library, asset.id, true),
        Err(ContentError::NotFound)
    ));
    let mut reader = content
        .open_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    assert!(matches!(
        content.open_asset(scope.principal, scope.library, asset.id, true),
        Err(ContentError::Busy)
    ));
    let chunk = reader.next_chunk().unwrap().unwrap();
    assert_eq!(chunk.bytes(), bytes);
    assert!(!chunk.verified());
    block_on(owner.client().revoke_local_grant(
        scope.principal,
        scope.library,
        Action::ReadCatalogue,
    ))
    .unwrap();
    assert!(matches!(reader.next_chunk(), Err(ContentError::Denied)));
    drop(reader);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}
fn setup(root: &Path, max_bytes: u64) -> (ProvisionedScope, StoreOwner, AcquisitionClaim) {
    setup_source(root, max_bytes, "https://fixture.invalid/native-content")
}
fn setup_source(
    root: &Path,
    max_bytes: u64,
    source: &str,
) -> (ProvisionedScope, StoreOwner, AcquisitionClaim) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("native-content").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    let claim = block_on(async {
        let client = owner.client();
        client
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("content").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned(source.into()).unwrap(),
                    max_bytes,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        client
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(8).unwrap(), max_bytes.saturating_mul(8))
                    .unwrap(),
                NonZeroU16::new(600).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
    });
    (scope, owner, claim)
}

#[test]
fn real_bytes_commit_once_and_reopen_for_scoped_offline_read_and_verification() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), 1024);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap();
    let mut stage = content.begin(claim.lease).unwrap();
    let bytes = b"native fixture bytes preserved independently of the source";
    assert_eq!(stage.append(0, bytes).unwrap(), bytes.len() as u64);
    assert_eq!(stage.append(0, bytes).unwrap(), bytes.len() as u64);
    assert!(matches!(
        stage.append(0, b"different"),
        Err(ContentError::OffsetConflict)
    ));
    let asset = stage.seal().unwrap().publish().unwrap().commit().unwrap();
    assert_eq!(asset.byte_length, bytes.len() as u64);
    assert_eq!(
        content
            .acquisition_result(scope.principal, scope.library, claim.record.id, true)
            .unwrap(),
        Some(asset)
    );
    assert_eq!(
        block_on(owner.client().inspect_acquisition(
            scope.principal,
            scope.library,
            true,
            claim.record.id
        ))
        .unwrap()
        .unwrap()
        .snapshot
        .state,
        JobState::Completed
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap();
    let mut reader = content
        .open_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    let mut copy = Vec::new();
    let mut verified = false;
    while let Some(chunk) = reader.next_chunk().unwrap() {
        copy.extend_from_slice(chunk.bytes());
        verified |= chunk.verified();
    }
    assert_eq!(copy, bytes);
    assert!(verified);
    drop(reader);
    assert_eq!(
        content
            .verify_asset(scope.principal, scope.library, asset.id, true)
            .unwrap()
            .asset,
        asset
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn bounds_native_permits_and_cancellation_preserve_stages_without_false_assets() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), 8);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap()
        ),
        Err(ContentError::Busy)
    ));
    let mut stage = content.begin(claim.lease).unwrap();
    assert!(matches!(
        content.begin(claim.lease),
        Err(ContentError::Busy)
    ));
    assert!(matches!(
        stage.append(0, b"too many bytes"),
        Err(ContentError::TooLarge)
    ));
    assert_eq!(stage.append(0, b"partial").unwrap(), 7);
    block_on(owner.client().cancel_acquisition(
        scope.principal,
        scope.library,
        true,
        claim.record.id,
    ))
    .unwrap();
    assert!(matches!(
        stage.append(7, b"x"),
        Err(ContentError::Cancelled)
    ));
    drop(stage);
    assert!(
        content
            .acquisition_result(scope.principal, scope.library, claim.record.id, true)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        block_on(owner.client().inspect_acquisition(
            scope.principal,
            scope.library,
            true,
            claim.record.id
        ))
        .unwrap()
        .unwrap()
        .snapshot
        .state,
        JobState::Cancelling
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn empty_content_is_verified_and_stored_without_a_synthetic_payload() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), 1);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let asset = content
        .begin(claim.lease)
        .unwrap()
        .seal()
        .unwrap()
        .publish()
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(asset.byte_length, 0);
    assert_eq!(
        content
            .verify_asset(scope.principal, scope.library, asset.id, true)
            .unwrap()
            .asset,
        asset
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}
