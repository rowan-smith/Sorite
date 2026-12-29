//! The second layer (EM-016C): before this program reads one byte of an
//! extension, it gives up what it does not need. If the interpreter ever
//! let an extension's code act as this process, the system would still
//! refuse it files, connections and other programs.
//!
//! Linux: Landlock takes every file away, and seccomp ends the process at
//! any system call that is not on a short list, or that names anything but
//! its three pipes. Memory has a limit of its own, because Sorite sees only
//! now and then how much is in use. Everything holds for this thread
//! and what it starts, so [`confine`] runs before anything else does.
//! Elsewhere there is no second layer yet, and Sorite is told so.

/// Whether the second layer holds. An error: this system should have it and
/// does not, so no extension may start.
#[cfg(not(target_os = "linux"))]
pub fn confine() -> Result<bool, String> {
    Ok(false)
}

#[cfg(target_os = "linux")]
pub fn confine() -> Result<bool, String> {
    memory().map_err(|e| format!("limits: {e}"))?;
    files().map_err(|e| format!("Landlock: {e}"))?;
    calls().map_err(|e| format!("seccomp: {e}"))?;
    Ok(true)
}

/// Memory this process may have at all, with the program and what an
/// extension may use (128 MiB) twice, for the moment in which it grows.
#[cfg(target_os = "linux")]
pub(crate) const MOST_MEMORY: u64 = 512 * 1024 * 1024;

/// Memory, and no copy of it on disk when the process is ended: it can hold
/// what an extension has read. One byte is too little for a file, and the
/// kernel's sign not to hand the copy to a program either; that would
/// happen with a limit of none.
#[cfg(target_os = "linux")]
fn memory() -> std::io::Result<()> {
    use rustix::process::{Resource, Rlimit, setrlimit};
    let most = |n| Rlimit {
        current: Some(n),
        maximum: Some(n),
    };
    setrlimit(Resource::As, most(MOST_MEMORY))?;
    setrlimit(Resource::Core, most(1))?;
    Ok(())
}

/// No file at all: no rule allows one. The first version (Linux 5.13) has
/// to be there. What later ones add (TCP, signals to other processes) is
/// taken where the kernel has it; seccomp refuses the same everywhere.
#[cfg(target_os = "linux")]
pub(crate) fn files() -> Result<(), Box<dyn std::error::Error>> {
    use landlock::{
        ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, Ruleset, RulesetAttr,
        RulesetStatus, Scope,
    };
    let newest = ABI::V6;
    let status = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V1))?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(newest))?
        .handle_access(AccessNet::from_all(newest))?
        .scope(Scope::from_all(newest))?
        .create()?
        .restrict_self()?;
    if status.ruleset == RulesetStatus::NotEnforced || !status.no_new_privs {
        return Err("the kernel does not enforce it".into());
    }
    Ok(())
}

/// The system calls that reading, writing, computing, waiting and ending
/// take. Any other ends the process at once.
#[cfg(target_os = "linux")]
fn calls() -> Result<(), Box<dyn std::error::Error>> {
    seccompiler::apply_filter(&allowed()?)?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn allowed() -> Result<seccompiler::BpfProgram, Box<dyn std::error::Error>> {
    use seccompiler::{
        SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };
    let is =
        |argument, op, value| SeccompCondition::new(argument, SeccompCmpArgLen::Dword, op, value);
    // Any of the values.
    let one_of = |argument, values: &[u64]| -> Result<_, seccompiler::BackendError> {
        let rule = |v: &u64| SeccompRule::new(vec![is(argument, SeccompCmpOp::Eq, *v)?]);
        values.iter().map(rule).collect::<Result<Vec<_>, _>>()
    };
    let bits = |flags: libc::c_int| u64::from(flags.cast_unsigned());
    let executable = bits(libc::PROT_EXEC);
    let no_code = || is(2, SeccompCmpOp::MaskedEq(executable), 0);
    let me = u64::from(std::process::id());

    let mut rules: std::collections::BTreeMap<i64, Vec<SeccompRule>> = [
        libc::SYS_close,
        // Memory.
        libc::SYS_brk,
        libc::SYS_munmap,
        libc::SYS_mremap,
        // Waiting, the time, chance.
        libc::SYS_futex,
        libc::SYS_nanosleep,
        libc::SYS_clock_nanosleep,
        libc::SYS_restart_syscall,
        libc::SYS_sched_yield,
        libc::SYS_clock_gettime,
        libc::SYS_clock_getres,
        libc::SYS_gettimeofday,
        libc::SYS_getrandom,
        // Ending, also by a fault of its own.
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_getpid,
        libc::SYS_gettid,
    ]
    .into_iter()
    .map(|call| (call, Vec::new()))
    .collect();
    // Its pipes to Sorite, and no other file that whoever started Sorite
    // left open.
    for (call, files) in [
        (libc::SYS_read, &[0][..]),
        (libc::SYS_readv, &[0]),
        (libc::SYS_write, &[1, 2]),
        (libc::SYS_writev, &[1, 2]),
    ] {
        rules.insert(call, one_of(0, files)?);
    }
    // Memory of its own, where the kernel puts it, so that Sorite sees it in
    // what the process uses. It never becomes code: the interpreter makes
    // none.
    let own = bits(libc::MAP_PRIVATE | libc::MAP_ANONYMOUS);
    let kind = bits(libc::MAP_TYPE | libc::MAP_ANONYMOUS | libc::MAP_HUGETLB);
    let mapped = vec![
        SeccompCondition::new(0, SeccompCmpArgLen::Qword, SeccompCmpOp::Eq, 0)?,
        no_code()?,
        is(3, SeccompCmpOp::MaskedEq(kind), own)?,
    ];
    rules.insert(libc::SYS_mmap, vec![SeccompRule::new(mapped)?]);
    rules.insert(
        libc::SYS_mprotect,
        vec![SeccompRule::new(vec![no_code()?])?],
    );
    // Giving memory back, as the allocator does.
    let back = [bits(libc::MADV_DONTNEED), bits(libc::MADV_FREE)];
    rules.insert(libc::SYS_madvise, one_of(2, &back)?);
    // How `abort` ends this process, and only this one.
    rules.insert(libc::SYS_tgkill, one_of(0, &[me])?);

    let filter = SeccompFilter::new(
        rules,
        SeccompAction::KillProcess,
        SeccompAction::Allow,
        std::env::consts::ARCH.try_into()?,
    )?;
    Ok(filter.try_into()?)
}
