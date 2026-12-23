//! A supervised debug adapter process and its bounded stdio transport.
//!
//! A reader thread validates frames and messages and hands them to the
//! owner through a bounded queue (back-pressure: the reader waits, so
//! order is never lost). A writer thread sends queued frames; a full
//! outgoing queue means the adapter stopped reading, which fails the
//! session instead of blocking the caller.
//!
//! Requests the adapter sends to the client ("reverse requests") are
//! answered on the reader thread with an error, except `startDebugging`
//! from an adapter that is a server ([`Transport::Server`] or
//! [`Transport::Connect`]): that one asks for a child session, which is
//! one more connection to the same server, and the session decides.
//! `runInTerminal` is always refused: nothing an adapter asks for is
//! executed.
//!
//! An adapter is reached in one of three ways: its standard input and
//! output; a server it starts, listening on a loopback port it prints;
//! or a loopback port that is already listening (a server another session
//! started, or one a language server started). Only loopback is ever
//! connected to.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use ide_process::framing::{FrameError, FrameLimits, read_frame};
use ide_process::{
    EnvPolicy, ExitReport, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor,
};
use serde_json::Value;

use crate::protocol::{Message, frame};

/// How to start an adapter: a typed argv, never a shell line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}

/// How the adapter is reached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Transport {
    /// Its standard input and output.
    #[default]
    Stdio,
    /// It is a server: started from the [`AdapterCommand`], it prints the
    /// loopback port it listens on (`127.0.0.1:<port>`,
    /// `localhost:<port>` or `[::1]:<port>`) on standard output.
    Server,
    /// A loopback port that already listens; no process is started.
    Connect { port: u16 },
    /// A loopback port the owner learns later (for example from a language
    /// server that starts the adapter): [`Connection::connect_deferred`].
    /// Requests wait, bounded, until then.
    Deferred,
}

/// Where a [`Transport::Deferred`] connection goes: a loopback port and,
/// for adapters that want one, the bytes that prove the client is the one
/// that started it (java-debug's single-use token, sent before any
/// protocol message).
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub port: u16,
    pub handshake: Option<Vec<u8>>,
}

impl Endpoint {
    pub fn port(port: u16) -> Self {
        Self {
            port,
            handshake: None,
        }
    }
}

// The handshake is a credential: never printed.
impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("port", &self.port)
            .field("handshake", &self.handshake.as_ref().map(|_| "…"))
            .finish()
    }
}

/// Lines of output searched for the port a server listens on.
const MAX_ANNOUNCE_LINES: usize = 200;
const MAX_ANNOUNCE_LINE: u64 = 4_096;

/// The loopback port written in `line`, if any.
pub fn announced_port(line: &str) -> Option<u16> {
    ["127.0.0.1:", "localhost:", "[::1]:"]
        .iter()
        .filter_map(|host| {
            let at = line.rfind(host)? + host.len();
            let digits: String = line[at..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse::<u16>().ok().filter(|&p| p != 0)
        })
        .next()
}

/// What the reader thread reports.
#[derive(Debug)]
pub enum Incoming {
    Message(Message),
    /// `startDebugging`, from an adapter that is a server; not yet
    /// answered.
    StartDebugging {
        seq: i64,
        arguments: Value,
    },
    /// A reverse request was refused (for the console).
    Refused {
        command: String,
    },
    /// The stream ended (`None`) or broke (`Some(reason)`); nothing more
    /// will arrive.
    Closed(Option<String>),
    /// The stream ended partway through a message; nothing more will
    /// arrive. Kept apart from other breakage because an adapter that
    /// dies while tearing down after the program exited is not a failure.
    Truncated,
}

pub(crate) type Waker = Arc<dyn Fn() + Send + Sync>;

/// A running adapter.
#[derive(Debug)]
pub struct Connection {
    /// `None` when joined to a port another process listens on.
    process: Option<ProcessHandle>,
    /// The loopback port of a server, once connected.
    port: Arc<OnceLock<u16>>,
    /// The socket, so ending the connection closes it.
    socket: Arc<Mutex<Option<TcpStream>>>,
    /// Where a [`Transport::Deferred`] connection learns its port.
    deferred: Mutex<Option<Sender<Result<Endpoint, String>>>>,
    outgoing: Sender<Vec<u8>>,
    pub(crate) incoming: Receiver<Incoming>,
    /// Shared with the reader, which numbers its replies to reverse
    /// requests from the same sequence.
    seq: Arc<AtomicI64>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    #[error(transparent)]
    Spawn(#[from] ide_process::SpawnError),
    #[error("the debug adapter is not reading its input")]
    Overloaded,
    #[error("the debug adapter has stopped")]
    Closed,
}

type Writer = Box<dyn Write + Send>;
type Reader = Box<dyn Read + Send>;

impl Connection {
    /// Start the adapter (or connect to it). The caller has checked
    /// workspace trust.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        command: &AdapterCommand,
        transport: Transport,
        target: &ide_process::ExecutionTarget,
        owner: Owner,
        holder: ide_process::Holder,
        supervisor: &Supervisor,
        frame_limits: FrameLimits,
        queue: usize,
        waker: Option<Waker>,
    ) -> Result<Self, ConnectionError> {
        let mut process = match transport {
            Transport::Connect { .. } | Transport::Deferred => None,
            Transport::Stdio | Transport::Server => {
                let mut spec = ProcessSpec::new(&command.program, &command.cwd, owner)
                    .args(&command.args)
                    .held_by(holder);
                // Debuggees inherit the environment (minus secret-looking
                // variables) as they would from a terminal.
                spec.env_policy = EnvPolicy::InheritWithoutSecrets;
                spec.env = command
                    .env
                    .iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect();
                spec.stdin = if transport == Transport::Stdio {
                    Input::Piped
                } else {
                    Input::Null
                };
                spec.stdout = OutputMode::Piped;
                spec.stderr_lines = 40;
                spec.target = target.clone();
                Some(supervisor.spawn(spec, waker.clone())?)
            }
        };
        let stdin: Option<Writer> = process
            .as_mut()
            .and_then(|p| p.take_stdin())
            .map(|w| Box::new(w) as Writer);
        let stdout: Option<Reader> = process
            .as_mut()
            .and_then(|p| p.take_stdout())
            .map(|r| Box::new(r) as Reader);
        let queue = queue.max(1);
        let (outgoing, outgoing_rx) = bounded::<Vec<u8>>(queue);
        let (incoming_tx, incoming) = bounded::<Incoming>(queue);
        let (writer_tx, writer_rx) = bounded::<Writer>(1);
        let seq = Arc::new(AtomicI64::new(1));
        let port = Arc::new(OnceLock::new());
        let socket = Arc::new(Mutex::new(None::<TcpStream>));
        let (deferred_tx, deferred_rx) = bounded::<Result<Endpoint, String>>(1);

        let writer_closed = incoming_tx.clone();
        let writer_waker = waker.clone();
        std::thread::Builder::new()
            .name("dap-writer".into())
            .spawn(move || {
                // Until the reader has connected (a server), nothing is
                // written; requests wait in the bounded queue.
                let Ok(mut stdin) = writer_rx.recv() else {
                    return;
                };
                for bytes in outgoing_rx {
                    if let Err(err) = stdin.write_all(&bytes).and_then(|()| stdin.flush()) {
                        let _ = writer_closed
                            .send(Incoming::Closed(Some(format!("writing failed: {err}"))));
                        if let Some(w) = &writer_waker {
                            w();
                        }
                        return;
                    }
                }
            })
            .expect("spawn dap writer");

        let replies = outgoing.clone();
        let reader_seq = Arc::clone(&seq);
        let reader_port = Arc::clone(&port);
        let reader_socket = Arc::clone(&socket);
        let children = transport != Transport::Stdio;
        std::thread::Builder::new()
            .name("dap-reader".into())
            .spawn(move || {
                let wake = || {
                    if let Some(w) = &waker {
                        w();
                    }
                };
                let input = match open(
                    transport,
                    stdin,
                    stdout,
                    &deferred_rx,
                    &reader_port,
                    &reader_socket,
                ) {
                    Ok((input, output)) => {
                        let _ = writer_tx.send(output);
                        input
                    }
                    Err(reason) => {
                        let _ = incoming_tx.send(Incoming::Closed(Some(reason)));
                        wake();
                        return;
                    }
                };
                drop(writer_tx);
                let mut reader = BufReader::new(input);
                loop {
                    let item = match read_frame(&mut reader, &frame_limits) {
                        Ok(None) => Incoming::Closed(None),
                        Err(FrameError::Truncated) => Incoming::Truncated,
                        Err(err) => Incoming::Closed(Some(err.to_string())),
                        Ok(Some(bytes)) => match Message::parse(&bytes) {
                            Err(err) => Incoming::Closed(Some(err.to_string())),
                            Ok(Message::Request {
                                seq,
                                arguments,
                                command,
                            }) if children && command == "startDebugging" => {
                                Incoming::StartDebugging { seq, arguments }
                            }
                            Ok(Message::Request { seq, command, .. }) => {
                                let reply = Message::Response {
                                    seq: reader_seq.fetch_add(1, Ordering::Relaxed),
                                    request_seq: seq,
                                    success: false,
                                    command: command.clone(),
                                    message: Some(format!(
                                        "`{command}` is not supported by this client"
                                    )),
                                    body: Value::Null,
                                };
                                let _ = replies.try_send(frame(&reply));
                                Incoming::Refused { command }
                            }
                            Ok(message) => Incoming::Message(message),
                        },
                    };
                    let closed = matches!(item, Incoming::Closed(_) | Incoming::Truncated);
                    if incoming_tx.send(item).is_err() {
                        return;
                    }
                    wake();
                    if closed {
                        return;
                    }
                }
            })
            .expect("spawn dap reader");
        if let Transport::Connect { port: p } = transport {
            let _ = port.set(p);
        }
        Ok(Self {
            process,
            port,
            socket,
            deferred: Mutex::new((transport == Transport::Deferred).then_some(deferred_tx)),
            outgoing,
            incoming,
            seq,
        })
    }

    /// The loopback port of the adapter's server, once connected; a child
    /// session connects to the same one.
    pub fn server_port(&self) -> Option<u16> {
        self.port.get().copied()
    }

    /// Answer a reverse request the session handled itself.
    pub fn respond(
        &self,
        request_seq: i64,
        command: &str,
        result: Result<(), String>,
    ) -> Result<(), ConnectionError> {
        let (success, message) = match result {
            Ok(()) => (true, None),
            Err(message) => (false, Some(message)),
        };
        let reply = Message::Response {
            seq: self.seq.fetch_add(1, Ordering::Relaxed),
            request_seq,
            success,
            command: command.to_owned(),
            message,
            body: Value::Null,
        };
        match self.outgoing.try_send(frame(&reply)) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(ConnectionError::Overloaded),
            Err(TrySendError::Disconnected(_)) => Err(ConnectionError::Closed),
        }
    }

    /// Give a [`Transport::Deferred`] connection its port, or the reason
    /// there is none (the session then fails with it). Only the first call
    /// counts.
    pub fn connect_deferred(&self, port: Result<Endpoint, String>) {
        if let Some(tx) = self.deferred.lock().ok().and_then(|mut d| d.take()) {
            let _ = tx.send(port);
        }
    }

    fn close_socket(&self) {
        // A deferred connection still waiting gives up.
        if let Ok(mut deferred) = self.deferred.lock() {
            deferred.take();
        }
        if let Some(socket) = self.socket.lock().ok().and_then(|mut s| s.take()) {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Queue a request; returns its sequence number.
    pub fn request(&self, command: &str, arguments: Value) -> Result<i64, ConnectionError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let message = Message::Request {
            seq,
            command: command.to_owned(),
            arguments,
        };
        match self.outgoing.try_send(frame(&message)) {
            Ok(()) => Ok(seq),
            Err(TrySendError::Full(_)) => Err(ConnectionError::Overloaded),
            Err(TrySendError::Disconnected(_)) => Err(ConnectionError::Closed),
        }
    }

    /// The adapter's process id; 0 when joined to another process's
    /// server.
    pub fn pid(&self) -> u32 {
        self.process.as_ref().map_or(0, ProcessHandle::pid)
    }

    /// Hand the adapter's process tree to `holder` (takeover).
    pub fn set_holder(&self, holder: ide_process::Holder) {
        if let Some(process) = &self.process {
            process.set_holder(holder);
        }
    }

    /// Hand the adapter's process tree to the person (takeover): the limits
    /// that remain on it, or why the hand-over failed (the tree was then
    /// stopped: containment failure).
    pub fn hand_over_to_person(&self) -> Result<Vec<String>, String> {
        match &self.process {
            Some(process) if process.is_contained() => process.hand_over_to_person(),
            Some(process) => {
                process.set_holder(ide_process::Holder::Person);
                Ok(Vec::new())
            }
            None => Ok(Vec::new()),
        }
    }

    pub fn terminate(&self, grace: Duration) {
        self.close_socket();
        if let Some(process) = &self.process {
            process.terminate(grace);
        }
    }

    pub fn kill(&self) {
        self.close_socket();
        if let Some(process) = &self.process {
            process.kill();
        }
    }

    pub fn exit_report(&self) -> Option<ExitReport> {
        self.process.as_ref().and_then(ProcessHandle::try_report)
    }

    pub fn stderr_tail(&self) -> Vec<String> {
        self.process
            .as_ref()
            .map(ProcessHandle::stderr_tail)
            .unwrap_or_default()
    }
}

/// The two halves of the stream to the adapter: its stdio, or a loopback
/// socket (after finding the port a server announced).
fn open(
    transport: Transport,
    stdin: Option<Writer>,
    stdout: Option<Reader>,
    deferred: &Receiver<Result<Endpoint, String>>,
    port: &OnceLock<u16>,
    socket: &Mutex<Option<TcpStream>>,
) -> Result<(Reader, Writer), String> {
    let mut handshake = None;
    let port = match transport {
        Transport::Stdio => {
            return match (stdout, stdin) {
                (Some(r), Some(w)) => Ok((r, w)),
                _ => Err("the debug adapter has no standard input and output".into()),
            };
        }
        Transport::Connect { port } => port,
        Transport::Deferred => {
            let endpoint = match deferred.recv() {
                Ok(result) => result?,
                Err(_) => return Err("the debug session ended before its adapter started".into()),
            };
            refuse_exposed(endpoint.port)?;
            handshake = endpoint.handshake;
            let _ = port.set(endpoint.port);
            endpoint.port
        }
        Transport::Server => {
            let mut stdout = BufReader::new(stdout.ok_or("the debug adapter has no output")?);
            let mut found = None;
            for _ in 0..MAX_ANNOUNCE_LINES {
                let mut line = Vec::new();
                match (&mut stdout)
                    .take(MAX_ANNOUNCE_LINE)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if let Some(p) = announced_port(&String::from_utf8_lossy(&line)) {
                    found = Some(p);
                    break;
                }
            }
            let Some(p) = found else {
                return Err("the debug adapter did not say which port it listens on".into());
            };
            // Keep reading what the server prints, so it never blocks on
            // a full pipe; the debug console gets the protocol's output.
            std::thread::Builder::new()
                .name("dap-server-output".into())
                .spawn(move || {
                    let _ = std::io::copy(&mut stdout, &mut std::io::sink());
                })
                .map_err(|e| e.to_string())?;
            refuse_exposed(p)?;
            let _ = port.set(p);
            p
        }
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(10))
        .map_err(|e| format!("could not connect to the debug adapter on port {port}: {e}"))?;
    let _ = stream.set_nodelay(true);
    if let Some(bytes) = handshake {
        (&stream)
            .write_all(&bytes)
            .map_err(|e| format!("could not reach the debug adapter on port {port}: {e}"))?;
    }
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    let writer = stream.try_clone().map_err(|e| e.to_string())?;
    if let Ok(mut slot) = socket.lock() {
        *slot = Some(stream);
    }
    Ok((Box::new(reader), Box::new(writer)))
}

/// A server adapter must listen on loopback only. The host connecting
/// through loopback proves nothing about where else it listens, so the
/// listening sockets themselves are checked: on Linux every listener on
/// `port` in the kernel's tables; everywhere, a connection to `port` on
/// this computer's own outward addresses (none of its packets leave the
/// machine). Loopback is still not an authentication boundary: any local
/// process can connect, so adapters stay trusted-folder only and
/// short-lived.
fn refuse_exposed(port: u16) -> Result<(), String> {
    match exposure(port) {
        Some(address) => Err(format!(
            "the debug adapter listens on {address}, not only on loopback, so other computers could control it; Sorite will not use it"
        )),
        None => Ok(()),
    }
}

/// A non-loopback address where something listens on `port`, if any.
pub fn exposure(port: u16) -> Option<String> {
    #[cfg(target_os = "linux")]
    if let Some(address) = linux_listeners(port)
        .into_iter()
        .find(|ip| !ip.is_loopback())
    {
        return Some(SocketAddr::new(address, port).to_string());
    }
    outward_addresses()
        .into_iter()
        .map(|ip| SocketAddr::new(ip, port))
        .find(|address| TcpStream::connect_timeout(address, Duration::from_millis(300)).is_ok())
        .map(|address| address.to_string())
}

/// The addresses this computer uses towards other hosts, one per address
/// family (a UDP socket is pointed at a documentation address; nothing
/// is sent).
fn outward_addresses() -> Vec<IpAddr> {
    let probes: [(SocketAddr, SocketAddr); 2] = [
        (
            (Ipv4Addr::UNSPECIFIED, 0).into(),
            (Ipv4Addr::new(192, 0, 2, 1), 9).into(),
        ),
        (
            (Ipv6Addr::UNSPECIFIED, 0).into(),
            (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1), 9).into(),
        ),
    ];
    probes
        .iter()
        .filter_map(|(local, remote)| {
            let socket = UdpSocket::bind(local).ok()?;
            socket.connect(remote).ok()?;
            let ip = socket.local_addr().ok()?.ip();
            (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
        })
        .collect()
}

/// Local addresses of listening TCP sockets on `port` (`/proc/net/tcp`
/// and `tcp6`). A wildcard listener shows as the unspecified address.
#[cfg(target_os = "linux")]
fn linux_listeners(port: u16) -> Vec<IpAddr> {
    let mut found = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(table) else {
            continue;
        };
        found.extend(
            text.lines()
                .skip(1)
                .filter_map(|line| parse_listener(line, port)),
        );
    }
    found
}

/// The user ids owning the TCP listeners on `port` (`/proc/net/tcp` and
/// `tcp6`), for checking whose program a debugger endpoint is (P4-026).
/// `None` where the kernel's tables cannot be read (every platform but
/// Linux).
pub fn listener_owners(port: u16) -> Option<Vec<u32>> {
    #[cfg(target_os = "linux")]
    {
        let mut owners = Vec::new();
        let mut read = false;
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let Ok(text) = std::fs::read_to_string(table) else {
                continue;
            };
            read = true;
            owners.extend(
                text.lines()
                    .skip(1)
                    .filter_map(|line| listener_owner(line, port)),
            );
        }
        read.then_some(owners)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = port;
        None
    }
}

/// One `/proc/net/tcp{,6}` row's owner, when it is a listener on `port`.
#[cfg(any(target_os = "linux", test))]
fn listener_owner(line: &str, port: u16) -> Option<u32> {
    parse_listener(line, port)?;
    line.split_whitespace().nth(7)?.parse().ok()
}

/// One `/proc/net/tcp{,6}` row: its local address when it is a listener
/// (state `0A`) on `port`.
#[cfg(any(target_os = "linux", test))]
fn parse_listener(line: &str, port: u16) -> Option<IpAddr> {
    let mut fields = line.split_whitespace();
    let local = fields.nth(1)?;
    let state = fields.nth(1)?;
    if state != "0A" {
        return None;
    }
    let (address, hex_port) = local.split_once(':')?;
    if u16::from_str_radix(hex_port, 16).ok()? != port {
        return None;
    }
    // The kernel prints each 32-bit word in host (little-endian on every
    // platform Sorite supports) byte order.
    let words: Vec<[u8; 4]> = (0..address.len() / 8)
        .map(|i| {
            u32::from_str_radix(address.get(i * 8..i * 8 + 8)?, 16)
                .ok()
                .map(u32::to_le_bytes)
        })
        .collect::<Option<_>>()?;
    match words.as_slice() {
        [a] => Some(IpAddr::V4(Ipv4Addr::from(*a))),
        [a, b, c, d] => {
            let mut bytes = [0u8; 16];
            for (i, w) in [a, b, c, d].iter().enumerate() {
                bytes[i * 4..i * 4 + 4].copy_from_slice(*w);
            }
            let v6 = Ipv6Addr::from(bytes);
            Some(match v6.to_ipv4_mapped() {
                Some(v4) => IpAddr::V4(v4),
                None => IpAddr::V6(v6),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{announced_port, exposure, listener_owner, parse_listener};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};

    #[test]
    fn listeners_are_read_from_the_kernel_tables() {
        let v4 = "   1: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1 1 0000000000000000 100 0 0 10 0";
        assert_eq!(
            parse_listener(v4, 8080),
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
        );
        assert_eq!(parse_listener(v4, 8081), None);
        let any = "   2: 00000000:1F90 00000000:0000 0A 0";
        assert_eq!(
            parse_listener(any, 8080),
            Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        );
        let established = "   3: 0100007F:1F90 0100007F:9C40 01 0";
        assert_eq!(parse_listener(established, 8080), None);
        // The owner is the eighth field (P4-026 endpoint checks).
        assert_eq!(listener_owner(v4, 8080), Some(1000));
        assert_eq!(listener_owner(v4, 8081), None);
        assert_eq!(listener_owner(established, 8080), None);
        let v6_loopback = "   0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 0";
        assert_eq!(
            parse_listener(v6_loopback, 8080),
            Some(IpAddr::V6(Ipv6Addr::LOCALHOST))
        );
        let v6_any = "   0: 00000000000000000000000000000000:1F90 00000000000000000000000000000000:0000 0A 0";
        assert_eq!(
            parse_listener(v6_any, 8080),
            Some(IpAddr::V6(Ipv6Addr::UNSPECIFIED))
        );
        let mapped = "   0: 0000000000000000FFFF00000100007F:1F90 00000000000000000000000000000000:0000 0A 0";
        assert_eq!(
            parse_listener(mapped, 8080),
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
        );
    }

    #[test]
    fn a_loopback_listener_is_private_and_a_wildcard_one_is_exposed() {
        let private = TcpListener::bind("127.0.0.1:0").unwrap();
        assert_eq!(exposure(private.local_addr().unwrap().port()), None);
        let open = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = open.local_addr().unwrap().port();
        // Seen in the kernel's tables on Linux; elsewhere only when this
        // computer has an outward address to try.
        if cfg!(target_os = "linux") || !super::outward_addresses().is_empty() {
            assert!(exposure(port).is_some(), "a wildcard listener on {port}");
        }
    }

    #[test]
    fn only_a_loopback_port_is_taken_from_what_a_server_prints() {
        assert_eq!(
            announced_port("Debug server listening at 127.0.0.1:43211\n"),
            Some(43211)
        );
        assert_eq!(announced_port("listening on localhost:9229"), Some(9229));
        assert_eq!(announced_port("at [::1]:5005 now"), Some(5005));
        assert_eq!(announced_port("listening on 0.0.0.0:5005"), None);
        assert_eq!(announced_port("127.0.0.1:0"), None);
        assert_eq!(announced_port("127.0.0.1:99999"), None);
        assert_eq!(announced_port("starting up"), None);
    }
}
