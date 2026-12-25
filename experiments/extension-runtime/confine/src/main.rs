//! `ert-confine [--read PATH]... -- PROGRAM ARGS...`: takes away what the
//! program does not need, then becomes it. Files: only those named and the
//! system's libraries, read only (Landlock). Network: no socket at all
//! (seccomp). It refuses to go on when either cannot be enforced in full.

#[cfg(target_os = "linux")]
fn main() {
    let error = linux::run();
    eprintln!("not confined, so not started: {error}");
    std::process::exit(126);
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("not confined, so not started: only Linux is tried here");
    std::process::exit(126);
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;
    use std::error::Error;
    use std::os::unix::process::CommandExt;

    use landlock::{
        ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetStatus, path_beneath_rules,
    };
    use seccompiler::{
        SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };

    /// Where a dynamically linked program finds its libraries.
    const SYSTEM: [&str; 5] = [
        "/lib",
        "/lib64",
        "/usr/lib",
        "/usr/lib64",
        "/etc/ld.so.cache",
    ];

    pub fn run() -> Box<dyn Error> {
        match confined() {
            Ok(never) => match never {},
            Err(e) => e,
        }
    }

    fn confined() -> Result<std::convert::Infallible, Box<dyn Error>> {
        let mut args = std::env::args().skip(1);
        let mut readable: Vec<String> = SYSTEM.iter().map(|s| (*s).to_owned()).collect();
        let program = loop {
            match args.next().as_deref() {
                Some("--read") => readable.push(args.next().ok_or("--read needs a path")?),
                Some("--") => break args.next().ok_or("no program")?,
                _ => return Err("usage: --read PATH ... -- PROGRAM ARGS".into()),
            }
        };
        readable.push(program.clone());

        // ABI 4 (Linux 6.7): files, and TCP for good measure.
        let abi = ABI::V4;
        let status = Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessFs::from_all(abi))?
            .handle_access(AccessNet::from_all(abi))?
            .create()?
            .add_rules(path_beneath_rules(&readable, AccessFs::from_read(abi)))?
            .restrict_self()?;
        if status.ruleset != RulesetStatus::FullyEnforced {
            return Err("the kernel does not enforce all of it".into());
        }

        // Landlock before ABI 10 leaves UDP alone, so no socket of any
        // family but the local one is made at all.
        let local = SeccompCondition::new(
            0,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::Ne,
            libc::AF_UNIX as u64,
        )?;
        let rules = BTreeMap::from([
            (libc::SYS_socket, vec![SeccompRule::new(vec![local])?]),
            // The other way to make one.
            (libc::SYS_io_uring_setup, vec![]),
            (libc::SYS_ptrace, vec![]),
            (libc::SYS_process_vm_readv, vec![]),
            (libc::SYS_process_vm_writev, vec![]),
        ]);
        let filter: seccompiler::BpfProgram = SeccompFilter::new(
            rules,
            SeccompAction::Allow,
            SeccompAction::Errno(libc::EPERM as u32),
            std::env::consts::ARCH.try_into()?,
        )?
        .try_into()?;
        seccompiler::apply_filter(&filter)?;
        Err(std::process::Command::new(program).args(args).exec().into())
    }
}
