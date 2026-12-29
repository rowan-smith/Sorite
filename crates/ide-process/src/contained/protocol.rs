//! The supervisor's control protocol (ADR 0102 section 1): versioned,
//! bounded messages over a Unix socket pair. Each message is a 4-byte
//! little-endian length and a body of at most [`MAX_MESSAGE`] bytes; the
//! body is a tag byte and fields (integers little-endian, strings and
//! byte lists length-prefixed). Descriptors travel beside a message as
//! `SCM_RIGHTS`, never inside it. Anything malformed ends the connection.

use std::fmt;

/// Protocol version; both sides refuse another.
pub const VERSION: u32 = 2;
/// Largest message body.
pub const MAX_MESSAGE: usize = 64 * 1024;
/// Commands Sorite may have outstanding without an acknowledgement.
pub const MAX_OUTSTANDING: usize = 16;
/// Arguments and environment entries in one start request.
pub const MAX_LIST: usize = 1024;

/// Sorite to supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// First message: who the parent is, which tree, at which generation.
    Hello {
        version: u32,
        parent_pid: u32,
        /// The parent's start time as the system reports it (Linux: clock
        /// ticks since boot from `/proc/<pid>/stat`), 0 where unknown.
        parent_start: u64,
        tree: String,
        generation: u64,
        /// Limits for the tree (0: none): memory in bytes, processes, CPU
        /// rate in thousandths of a core.
        memory_bytes: u64,
        processes: u64,
        cpu_millicores: u64,
        /// Sorite started the supervisor in a systemd scope of its own
        /// (Linux): set up and verify the tree's cgroups there.
        scope: bool,
        /// Report the tree's usage this often (milliseconds; 0: never).
        sample_ms: u32,
    },
    /// Start the tree's root. Carries three descriptors: the root's
    /// stdin, stdout and stderr (each a pipe end, or `/dev/null`).
    Start {
        program: Vec<u8>,
        args: Vec<Vec<u8>>,
        cwd: Vec<u8>,
        env: Vec<(Vec<u8>, Vec<u8>)>,
        /// Lower its priority before it runs ([`ProcessSpec::gives_way`]).
        ///
        /// [`ProcessSpec::gives_way`]: crate::ProcessSpec::gives_way
        gives_way: bool,
    },
    /// Stop the tree: polite signal, then kill after `grace_ms`.
    Terminate {
        seq: u64,
        generation: u64,
        grace_ms: u32,
    },
    /// Takeover: from `generation` on the tree is the person's. Lift what
    /// can be lifted and stop acting on Sorite's death.
    Transfer { seq: u64, generation: u64 },
}

/// Supervisor to Sorite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Ready {
        version: u32,
        pid: u32,
        /// What containment the supervisor could set up, one line each
        /// (tier and reason), for the person.
        notes: Vec<String>,
        /// The verified workload cgroup (empty without one) and its inode,
        /// for kernel cleanup if the supervisor fails.
        cgroup: String,
        cgroup_inode: u64,
    },
    Started {
        pid: u32,
        start: u64,
    },
    StartFailed {
        message: String,
    },
    Ack {
        seq: u64,
        generation: u64,
        /// Limits that remain on the tree after a transfer, one line each.
        remaining: Vec<String>,
    },
    Refused {
        seq: u64,
        why: String,
    },
    RootExited {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// Cleanup finished; `residual` lists processes it could not confirm
    /// gone (pid and start time). The supervisor exits after this.
    Cleaned {
        residual: Vec<(u32, u64)>,
    },
    /// The tree's usage at one sample (`None`: unavailable here): resident
    /// memory in bytes, live processes, and CPU time in microseconds
    /// including processes that already exited, where the system counts
    /// them.
    Usage {
        memory_bytes: Option<u64>,
        processes: Option<u64>,
        cpu_usec: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub &'static str);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed supervisor message: {}", self.0)
    }
}

impl std::error::Error for DecodeError {}

struct Writer(Vec<u8>);

impl Writer {
    fn new(tag: u8) -> Self {
        // Room for the length prefix, filled in by `finish`.
        Self(vec![0, 0, 0, 0, tag])
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn opt_i32(&mut self, v: Option<i32>) {
        match v {
            Some(v) => {
                self.0.push(1);
                self.0.extend_from_slice(&v.to_le_bytes());
            }
            None => self.0.push(0),
        }
    }
    fn opt_u64(&mut self, v: Option<u64>) {
        match v {
            Some(v) => {
                self.0.push(1);
                self.0.extend_from_slice(&v.to_le_bytes());
            }
            None => self.0.push(0),
        }
    }
    fn bytes(&mut self, v: &[u8]) {
        self.u32(u32::try_from(v.len()).unwrap_or(u32::MAX));
        self.0.extend_from_slice(v);
    }
    fn list(&mut self, items: &[Vec<u8>]) {
        self.u32(u32::try_from(items.len()).unwrap_or(u32::MAX));
        for i in items {
            self.bytes(i);
        }
    }
    fn strings(&mut self, items: &[String]) {
        self.u32(u32::try_from(items.len()).unwrap_or(u32::MAX));
        for i in items {
            self.bytes(i.as_bytes());
        }
    }
    /// The framed message, or `None` when it would exceed the bound.
    fn finish(mut self) -> Option<Vec<u8>> {
        let body = self.0.len() - 4;
        if body > MAX_MESSAGE {
            return None;
        }
        let len = u32::try_from(body).ok()?.to_le_bytes();
        self.0[..4].copy_from_slice(&len);
        Some(self.0)
    }
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.rest.len() < n {
            return Err(DecodeError("truncated"));
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, DecodeError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }
    fn opt_i32(&mut self) -> Result<Option<i32>, DecodeError> {
        match self.u8()? {
            0 => Ok(None),
            1 => {
                let b = self.take(4)?;
                Ok(Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]])))
            }
            _ => Err(DecodeError("bad option")),
        }
    }
    fn opt_u64(&mut self) -> Result<Option<u64>, DecodeError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.u64()?)),
            _ => Err(DecodeError("bad option")),
        }
    }
    fn bytes(&mut self) -> Result<Vec<u8>, DecodeError> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn string(&mut self) -> Result<String, DecodeError> {
        String::from_utf8(self.bytes()?).map_err(|_| DecodeError("not UTF-8"))
    }
    fn count(&mut self) -> Result<usize, DecodeError> {
        let n = self.u32()? as usize;
        if n > MAX_LIST {
            return Err(DecodeError("list too long"));
        }
        Ok(n)
    }
    fn list(&mut self) -> Result<Vec<Vec<u8>>, DecodeError> {
        let n = self.count()?;
        (0..n).map(|_| self.bytes()).collect()
    }
    fn strings(&mut self) -> Result<Vec<String>, DecodeError> {
        let n = self.count()?;
        (0..n).map(|_| self.string()).collect()
    }
    fn end(&self) -> Result<(), DecodeError> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(DecodeError("trailing bytes"))
        }
    }
}

impl Command {
    /// The framed message; `None` when it would exceed [`MAX_MESSAGE`] or
    /// a list is longer than [`MAX_LIST`].
    pub fn encode(&self) -> Option<Vec<u8>> {
        let w = match self {
            Command::Hello {
                version,
                parent_pid,
                parent_start,
                tree,
                generation,
                memory_bytes,
                processes,
                cpu_millicores,
                scope,
                sample_ms,
            } => {
                let mut w = Writer::new(1);
                w.u32(*version);
                w.u32(*parent_pid);
                w.u64(*parent_start);
                w.bytes(tree.as_bytes());
                w.u64(*generation);
                w.u64(*memory_bytes);
                w.u64(*processes);
                w.u64(*cpu_millicores);
                w.0.push(u8::from(*scope));
                w.u32(*sample_ms);
                w
            }
            Command::Start {
                program,
                args,
                cwd,
                env,
                gives_way,
            } => {
                if args.len() > MAX_LIST || env.len() > MAX_LIST {
                    return None;
                }
                let mut w = Writer::new(2);
                w.0.push(u8::from(*gives_way));
                w.bytes(program);
                w.list(args);
                w.bytes(cwd);
                w.u32(u32::try_from(env.len()).ok()?);
                for (k, v) in env {
                    w.bytes(k);
                    w.bytes(v);
                }
                w
            }
            Command::Terminate {
                seq,
                generation,
                grace_ms,
            } => {
                let mut w = Writer::new(3);
                w.u64(*seq);
                w.u64(*generation);
                w.u32(*grace_ms);
                w
            }
            Command::Transfer { seq, generation } => {
                let mut w = Writer::new(4);
                w.u64(*seq);
                w.u64(*generation);
                w
            }
        };
        w.finish()
    }

    /// Decode one body (without its length prefix).
    pub fn decode(body: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader { rest: body };
        let command = match r.u8()? {
            1 => Command::Hello {
                version: r.u32()?,
                parent_pid: r.u32()?,
                parent_start: r.u64()?,
                tree: r.string()?,
                generation: r.u64()?,
                memory_bytes: r.u64()?,
                processes: r.u64()?,
                cpu_millicores: r.u64()?,
                scope: match r.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(DecodeError("bad flag")),
                },
                sample_ms: r.u32()?,
            },
            2 => {
                let gives_way = match r.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(DecodeError("not a flag")),
                };
                let program = r.bytes()?;
                let args = r.list()?;
                let cwd = r.bytes()?;
                let n = r.count()?;
                let env = (0..n)
                    .map(|_| Ok((r.bytes()?, r.bytes()?)))
                    .collect::<Result<_, DecodeError>>()?;
                Command::Start {
                    program,
                    args,
                    cwd,
                    env,
                    gives_way,
                }
            }
            3 => Command::Terminate {
                seq: r.u64()?,
                generation: r.u64()?,
                grace_ms: r.u32()?,
            },
            4 => Command::Transfer {
                seq: r.u64()?,
                generation: r.u64()?,
            },
            _ => return Err(DecodeError("unknown command")),
        };
        r.end()?;
        Ok(command)
    }
}

impl Reply {
    pub fn encode(&self) -> Option<Vec<u8>> {
        let w = match self {
            Reply::Ready {
                version,
                pid,
                notes,
                cgroup,
                cgroup_inode,
            } => {
                let mut w = Writer::new(101);
                w.u32(*version);
                w.u32(*pid);
                w.strings(notes);
                w.bytes(cgroup.as_bytes());
                w.u64(*cgroup_inode);
                w
            }
            Reply::Started { pid, start } => {
                let mut w = Writer::new(102);
                w.u32(*pid);
                w.u64(*start);
                w
            }
            Reply::StartFailed { message } => {
                let mut w = Writer::new(103);
                w.bytes(message.as_bytes());
                w
            }
            Reply::Ack {
                seq,
                generation,
                remaining,
            } => {
                let mut w = Writer::new(104);
                w.u64(*seq);
                w.u64(*generation);
                w.strings(remaining);
                w
            }
            Reply::Refused { seq, why } => {
                let mut w = Writer::new(105);
                w.u64(*seq);
                w.bytes(why.as_bytes());
                w
            }
            Reply::RootExited { code, signal } => {
                let mut w = Writer::new(106);
                w.opt_i32(*code);
                w.opt_i32(*signal);
                w
            }
            Reply::Cleaned { residual } => {
                let mut w = Writer::new(107);
                let residual = &residual[..residual.len().min(MAX_LIST)];
                w.u32(u32::try_from(residual.len()).ok()?);
                for (pid, start) in residual {
                    w.u32(*pid);
                    w.u64(*start);
                }
                w
            }
            Reply::Usage {
                memory_bytes,
                processes,
                cpu_usec,
            } => {
                let mut w = Writer::new(108);
                w.opt_u64(*memory_bytes);
                w.opt_u64(*processes);
                w.opt_u64(*cpu_usec);
                w
            }
        };
        w.finish()
    }

    pub fn decode(body: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader { rest: body };
        let reply = match r.u8()? {
            101 => Reply::Ready {
                version: r.u32()?,
                pid: r.u32()?,
                notes: r.strings()?,
                cgroup: r.string()?,
                cgroup_inode: r.u64()?,
            },
            102 => Reply::Started {
                pid: r.u32()?,
                start: r.u64()?,
            },
            103 => Reply::StartFailed {
                message: r.string()?,
            },
            104 => Reply::Ack {
                seq: r.u64()?,
                generation: r.u64()?,
                remaining: r.strings()?,
            },
            105 => Reply::Refused {
                seq: r.u64()?,
                why: r.string()?,
            },
            106 => Reply::RootExited {
                code: r.opt_i32()?,
                signal: r.opt_i32()?,
            },
            107 => {
                let n = r.count()?;
                let residual = (0..n)
                    .map(|_| Ok((r.u32()?, r.u64()?)))
                    .collect::<Result<_, DecodeError>>()?;
                Reply::Cleaned { residual }
            }
            108 => Reply::Usage {
                memory_bytes: r.opt_u64()?,
                processes: r.opt_u64()?,
                cpu_usec: r.opt_u64()?,
            },
            _ => return Err(DecodeError("unknown reply")),
        };
        r.end()?;
        Ok(reply)
    }
}

/// Split a framed buffer: the body length announced by the first four
/// bytes, refused above the bound.
pub fn body_len(prefix: [u8; 4]) -> Result<usize, DecodeError> {
    let n = u32::from_le_bytes(prefix) as usize;
    if n == 0 || n > MAX_MESSAGE {
        return Err(DecodeError("bad length"));
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_command(c: Command) {
        let framed = c.encode().expect("fits");
        let n = body_len([framed[0], framed[1], framed[2], framed[3]]).unwrap();
        assert_eq!(n, framed.len() - 4);
        assert_eq!(Command::decode(&framed[4..]).unwrap(), c);
    }

    fn round_reply(r: Reply) {
        let framed = r.encode().expect("fits");
        assert_eq!(Reply::decode(&framed[4..]).unwrap(), r);
    }

    #[test]
    fn every_message_round_trips() {
        round_command(Command::Hello {
            version: VERSION,
            parent_pid: 42,
            parent_start: 7,
            tree: "abc".into(),
            generation: 3,
            memory_bytes: 1 << 32,
            processes: 64,
            cpu_millicores: 2000,
            scope: true,
            sample_ms: 1000,
        });
        round_command(Command::Start {
            program: b"/bin/x".to_vec(),
            args: vec![b"a".to_vec(), Vec::new()],
            cwd: b"/tmp".to_vec(),
            env: vec![(b"K".to_vec(), b"V".to_vec())],
            gives_way: true,
        });
        round_command(Command::Terminate {
            seq: 1,
            generation: 2,
            grace_ms: 500,
        });
        round_command(Command::Transfer {
            seq: 9,
            generation: 4,
        });
        round_reply(Reply::Ready {
            version: VERSION,
            pid: 5,
            notes: vec!["memory: monitored".into()],
            cgroup: "/sys/fs/cgroup/x/workload".into(),
            cgroup_inode: 9,
        });
        round_reply(Reply::Started { pid: 6, start: 99 });
        round_reply(Reply::StartFailed {
            message: "no".into(),
        });
        round_reply(Reply::Ack {
            seq: 1,
            generation: 2,
            remaining: vec!["kill-on-close".into()],
        });
        round_reply(Reply::Refused {
            seq: 3,
            why: "stale".into(),
        });
        round_reply(Reply::RootExited {
            code: Some(1),
            signal: None,
        });
        round_reply(Reply::Cleaned {
            residual: vec![(1, 2), (3, 4)],
        });
        round_reply(Reply::Usage {
            memory_bytes: Some(1 << 30),
            processes: None,
            cpu_usec: Some(5),
        });
    }

    #[test]
    fn oversized_truncated_and_trailing_messages_are_refused() {
        let big = Command::Start {
            program: vec![b'x'; MAX_MESSAGE],
            args: Vec::new(),
            cwd: Vec::new(),
            env: Vec::new(),
            gives_way: false,
        };
        assert!(big.encode().is_none());
        assert!(body_len([0, 0, 0, 0]).is_err());
        assert!(body_len((MAX_MESSAGE as u32 + 1).to_le_bytes()).is_err());
        let framed = Command::Transfer {
            seq: 1,
            generation: 1,
        }
        .encode()
        .unwrap();
        assert!(Command::decode(&framed[4..framed.len() - 1]).is_err());
        let mut trailing = framed[4..].to_vec();
        trailing.push(0);
        assert!(Command::decode(&trailing).is_err());
        assert!(Command::decode(&[200]).is_err());
        // A list longer than the bound is refused before it is read.
        let mut body = vec![2u8, 0];
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&(MAX_LIST as u32 + 1).to_le_bytes());
        assert_eq!(Command::decode(&body), Err(DecodeError("list too long")));
    }
}
