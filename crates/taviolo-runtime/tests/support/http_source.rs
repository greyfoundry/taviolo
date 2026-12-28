use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    sync::{oneshot, watch},
    task::JoinSet,
    time::timeout,
};

fn peer_stopped(result: std::io::Result<usize>) {
    match result {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::UnexpectedEof
            ) => {}
        other => panic!("expected stopped peer, observed {other:?}"),
    }
}

pub enum Reply {
    Raw(Vec<u8>),
    Stall,
    Hold {
        prefix: Vec<u8>,
        suffix: Vec<u8>,
        gate: watch::Receiver<bool>,
    },
}
pub fn response(status: u16, headers: &str, bytes: &[u8]) -> Vec<u8> {
    let mut response = format!(
        "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n",
        bytes.len()
    )
    .into_bytes();
    response.extend_from_slice(bytes);
    response
}
trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
struct Active(Arc<AtomicUsize>);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct Fixture {
    pub address: SocketAddr,
    requests: Arc<Mutex<Vec<Vec<u8>>>>,
    active: Arc<AtomicUsize>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}
impl Fixture {
    pub fn new(handler: impl Fn(&[u8]) -> Reply + Send + Sync + 'static) -> Self {
        Self::with_delay(handler, Duration::ZERO)
    }
    pub fn with_delay(
        handler: impl Fn(&[u8]) -> Reply + Send + Sync + 'static,
        delay: Duration,
    ) -> Self {
        Self::start(handler, None, false, delay)
    }
    pub fn tls(
        handler: impl Fn(&[u8]) -> Reply + Send + Sync + 'static,
        config: Arc<rustls::ServerConfig>,
    ) -> Self {
        Self::start(handler, Some(config), false, Duration::ZERO)
    }
    pub fn ipv6(handler: impl Fn(&[u8]) -> Reply + Send + Sync + 'static) -> Self {
        Self::start(handler, None, true, Duration::ZERO)
    }
    fn start(
        handler: impl Fn(&[u8]) -> Reply + Send + Sync + 'static,
        tls: Option<Arc<rustls::ServerConfig>>,
        ipv6: bool,
        delay: Duration,
    ) -> Self {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let active = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&active);
        let (stop, mut stopped) = oneshot::channel();
        let (ready, address) = mpsc::sync_channel(1);
        let handler = Arc::new(handler);
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let listener=TcpListener::bind(if ipv6 {"[::1]:0"} else {"127.0.0.1:0"}).await.unwrap();
                ready.send(listener.local_addr().unwrap()).unwrap();
                let mut tasks=JoinSet::new();
                loop {
                    tokio::select! {
                        _=&mut stopped=>break,
                        incoming=listener.accept()=>{
                            let (socket,_)=incoming.unwrap();
                            assert!(count.load(Ordering::Acquire)<64,"fixture connection cap");
                            count.fetch_add(1,Ordering::AcqRel);
                            let active=Active(Arc::clone(&count));
                            let handler=Arc::clone(&handler);let requests=Arc::clone(&recorded);let tls=tls.clone();
                            tasks.spawn(async move {
                                let _active=active;
                                let mut stream:Box<dyn Io>=match tls {
                                    Some(config)=>match timeout(Duration::from_secs(5),tokio_rustls::TlsAcceptor::from(config).accept(socket)).await {
                                        Ok(Ok(tls))=>Box::new(tls),_=>return,
                                    },None=>Box::new(socket),
                                };
                                let mut request=Vec::new();let mut buffer=[0;1024];
                                loop {
                                    let n=match timeout(Duration::from_secs(5),stream.read(&mut buffer)).await {Ok(Ok(n)) if n>0=>n,_=>return};
                                    request.extend_from_slice(&buffer[..n]);
                                    assert!(request.len()<=16384);
                                    if request.windows(4).any(|w|w==b"\r\n\r\n"){break;}
                                }
                                requests.lock().unwrap().push(request.clone());
                                if !delay.is_zero(){tokio::time::sleep(delay).await;}
                                match handler(&request) {
                                    Reply::Raw(bytes)=>{let _=timeout(Duration::from_secs(5),stream.write_all(&bytes)).await;},
                                    Reply::Stall=>{let mut eof=[0]; peer_stopped(timeout(Duration::from_secs(10),stream.read(&mut eof)).await.unwrap());},
                                    Reply::Hold{prefix,suffix,mut gate}=>{
                                        if !matches!(timeout(Duration::from_secs(5),stream.write_all(&prefix)).await,Ok(Ok(()))){return;}
                                        let mut eof=[0];
                                        loop {
                                            if *gate.borrow(){break;}
                                            tokio::select! {
                                                changed=gate.changed()=>if changed.is_err(){return;},
                                                read=stream.read(&mut eof)=>{peer_stopped(read);return;},
                                            }
                                        }
                                        let _=timeout(Duration::from_secs(5),stream.write_all(&suffix)).await;
                                    }
                                }
                                let _=timeout(Duration::from_secs(5),stream.shutdown()).await;
                            });
                        },
                        done=tasks.join_next(),if !tasks.is_empty()=>{done.unwrap().unwrap();},
                    }
                }
                drop(listener);tasks.abort_all();while let Some(done)=tasks.join_next().await {if let Err(e)=done {assert!(e.is_cancelled());}}
            });
        });
        let address = address.recv_timeout(Duration::from_secs(10)).unwrap();
        Self {
            address,
            requests,
            active,
            stop: Some(stop),
            thread: Some(thread),
        }
    }
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }
    pub fn requests(&self) -> Vec<Vec<u8>> {
        self.requests.lock().unwrap().clone()
    }
    pub fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }
    pub fn close(mut self) {
        self.stop.take().unwrap().send(()).ok();
        self.thread.take().unwrap().join().unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
