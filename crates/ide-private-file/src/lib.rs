//! Files that only their owner can read or write.
//!
//! The run secrets file (`run-secrets.toml`, ADR 0063) holds values that
//! nobody but the person who wrote them may read. On Unix that is mode
//! `0600`. On Windows a file inherits the access list of its folder, which
//! outside the user profile often lets every user read it, so the file gets
//! a *protected* access list (nothing inherited) with a single entry that
//! gives the current user full access.
//!
//! Windows needs Win32 security calls, which are `unsafe`. This crate is
//! register entry E-01 of the unsafe exception policy (ADR 0064,
//! `docs/docs/development/unsafe-exceptions.md`): `unsafe` is allowed only
//! in the `windows` module, only for the operations the register lists,
//! until the operating system credential store replaces the secrets file
//! (Phase 3 package 036). Then the secrets file, and this crate, go away.
//!
//! Every operation works on an open file, never on a path, so what is
//! checked is what is changed:
//!
//! - [`create_new`] creates a new file that is private before anything is
//!   written to it (on Windows no other process can open it meanwhile).
//! - [`open_existing`] opens an existing regular file, without following a
//!   link or reparse point, with just the rights to read and change its
//!   access.
//! - [`restrict`] makes an open file private and checks, through the same
//!   handle, that exactly the intended access was applied.
//! - [`is_owner_only`] says whether it is private now, so a caller can tell
//!   the person when a file was readable by others and had to be fixed.
//!
//! When an operation fails the caller must not write secrets to the file;
//! there is no fallback to weaker storage.

use std::fs::File;
use std::io;
use std::path::Path;

/// Create `path`, which must not exist, as a private file open for reading
/// and writing. The access is restricted and verified before the file is
/// returned; on failure the new file is removed again.
///
/// Windows: the handle shares only deletion (so the file can be renamed
/// into place), so while it is open no other process can open the file to
/// read or write it. Sharing does not cover opens that ask only for the
/// right to read or change the access list: a user whom the folder's
/// inherited access already gives full control could open such a handle
/// in the moment before the list is set (a residual risk recorded in the
/// unsafe exception register, E-01).
pub fn create_new(path: &Path) -> io::Result<File> {
    let file = imp::create_new(path)?;
    if let Err(err) = restrict(&file) {
        drop(file);
        // Nothing was written; the empty file must not stay behind.
        let _ = std::fs::remove_file(path);
        return Err(err);
    }
    Ok(file)
}

/// Open the existing regular file at `path` to check or restrict its
/// access. A link (symbolic link, junction or mount point), folder or other
/// special file is refused (`InvalidInput`); a missing file is `NotFound`.
/// Other reparse points (cloud-synced files) are regular files and open.
pub fn open_existing(path: &Path) -> io::Result<File> {
    imp::open_existing(path)
}

/// Make `file` readable and writable by the current user only, then check
/// through the same handle that it is.
///
/// Unix: mode `0600`. Windows: a protected access list with one entry,
/// full access for the current user; inherited entries are removed. The
/// handle needs the right to change the access list (`WRITE_DAC`), which
/// [`create_new`] and [`open_existing`] ask for; a handle without it is
/// refused by the system. Idempotent.
pub fn restrict(file: &File) -> io::Result<()> {
    imp::restrict(file)?;
    if !is_owner_only(file)? {
        return Err(io::Error::other(
            "the file's access was changed but did not read back as owner-only",
        ));
    }
    Ok(())
}

/// Whether only the current user can read or write `file`.
///
/// Unix: no group or other permission bits. Windows: the access list is
/// protected (inherits nothing) and holds exactly one entry, which allows
/// the current user full access. A missing access list (which Windows reads
/// as "everyone may do anything") is not private.
pub fn is_owner_only(file: &File) -> io::Result<bool> {
    imp::is_owner_only(file)
}

fn not_a_regular_file() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "not a regular file (a link, folder or special file)",
    )
}

#[cfg(unix)]
mod imp {
    use std::fs::{File, OpenOptions, Permissions};
    use std::io;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    pub(crate) fn create_new(path: &Path) -> io::Result<File> {
        // O_CREAT | O_EXCL never follows a link; mode 0600 from the start.
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
    }

    pub(crate) fn open_existing(path: &Path) -> io::Result<File> {
        use rustix::fs::{Mode, OFlags};
        // NOFOLLOW refuses a link; NONBLOCK keeps a FIFO from waiting for
        // a writer. A file its owner may write but not read (`0200`) is
        // opened for writing instead, without truncating; `fchmod` needs
        // ownership, not access. A file its owner can neither read nor
        // write (`0000`) cannot be opened by anyone but the superuser and
        // is reported as `PermissionDenied`.
        let common = OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
        let opened = match rustix::fs::open(path, OFlags::RDONLY | common, Mode::empty()) {
            Err(rustix::io::Errno::ACCESS) => {
                rustix::fs::open(path, OFlags::WRONLY | common, Mode::empty())
            }
            other => other,
        };
        let file = match opened {
            Ok(fd) => File::from(fd),
            // Linux and macOS report ELOOP for a link, FreeBSD EMLINK.
            Err(rustix::io::Errno::LOOP | rustix::io::Errno::MLINK) => {
                return Err(super::not_a_regular_file());
            }
            Err(err) => return Err(err.into()),
        };
        if !file.metadata()?.is_file() {
            return Err(super::not_a_regular_file());
        }
        Ok(file)
    }

    pub(crate) fn restrict(file: &File) -> io::Result<()> {
        // fchmod: changes the open file, whatever its path now names.
        file.set_permissions(Permissions::from_mode(0o600))
    }

    pub(crate) fn is_owner_only(file: &File) -> io::Result<bool> {
        Ok(file.metadata()?.permissions().mode() & 0o077 == 0)
    }
}

#[cfg(windows)]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};

    /// `READ_CONTROL` and `WRITE_DAC` (winnt.h): read and change the access
    /// list through the handle.
    const READ_CONTROL: u32 = 0x0002_0000;
    const WRITE_DAC: u32 = 0x0004_0000;
    /// `FILE_READ_ATTRIBUTES` (winnt.h), for the metadata check.
    const FILE_READ_ATTRIBUTES: u32 = 0x0080;
    /// `FILE_SHARE_*` (winnt.h).
    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    const FILE_SHARE_DELETE: u32 = 0x4;
    /// `FILE_FLAG_OPEN_REPARSE_POINT` (winbase.h): open a link itself.
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    /// `FILE_FLAG_BACKUP_SEMANTICS` (winbase.h): lets a folder open, so the
    /// metadata check below is what refuses it.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

    pub(crate) fn create_new(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | READ_CONTROL | WRITE_DAC)
            // Others may not open it to read or write while it is open;
            // deletion is shared so it can be renamed into place.
            .share_mode(FILE_SHARE_DELETE)
            .open(path)
    }

    pub(crate) fn open_existing(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .access_mode(READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        // `is_file` is false for folders and for name-surrogate reparse
        // points (symbolic links, junctions, mount points); a cloud file's
        // reparse point is not a link and stays a file.
        let meta = file.metadata()?;
        if !meta.is_file() || meta.file_type().is_symlink() {
            return Err(super::not_a_regular_file());
        }
        Ok(file)
    }

    fn handle(file: &File) -> HANDLE {
        file.as_raw_handle().cast()
    }

    pub(crate) fn restrict(file: &File) -> io::Result<()> {
        let user = sys::CurrentUser::get()?;
        let acl = sys::OwnerOnlyAcl::new(&user)?;
        sys::set_dacl(handle(file), &acl)
    }

    pub(crate) fn is_owner_only(file: &File) -> io::Result<bool> {
        let dacl = sys::Dacl::of(handle(file))?;
        if !dacl.is_protected()? {
            return Ok(false);
        }
        let Some(entry) = dacl.only_allowed_entry()? else {
            return Ok(false);
        };
        let user = sys::CurrentUser::get()?;
        Ok(entry.is_full_access() && entry.is_for(&user))
    }

    /// The Win32 calls. Everything `unsafe` in the crate is in here.
    ///
    /// # Safety
    ///
    /// - **Ownership.** The process token handle is closed exactly once
    ///   (`Token`'s drop). Buffers the system allocates with `LocalAlloc`
    ///   (the new access list, the security descriptor) are freed exactly
    ///   once (`Local`'s drop). File handles belong to the caller's `File`,
    ///   which outlives every call here.
    /// - **Alignment.** `TOKEN_USER` is read from a `Vec<u64>` buffer,
    ///   aligned to 8, more than its pointer alignment requires.
    /// - **Lifetimes.** The user's SID points into `CurrentUser::buffer`; the
    ///   access list read back points into the descriptor that `Dacl` owns.
    ///   Neither pointer leaves the value that owns its memory.
    /// - **Threads.** No call keeps global state; every value is used by one
    ///   thread at a time (none is `Sync`-shared).
    /// - **Windows version.** The calls exist since Windows 2000/XP; Sorite
    ///   supports Windows 10 and later.
    #[allow(unsafe_code)] // Register entry E-01 (ADR 0064).
    mod sys {
        use std::ffi::c_void;
        use std::io;
        use std::marker::PhantomData;
        use std::ptr;

        use windows_sys::Win32::Foundation::{
            CloseHandle, ERROR_SUCCESS, GENERIC_ALL, HANDLE, LocalFree,
        };
        use windows_sys::Win32::Security::Authorization::{
            EXPLICIT_ACCESS_W, GetSecurityInfo, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SET_ACCESS,
            SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
        };
        use windows_sys::Win32::Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
            DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation,
            GetSecurityDescriptorControl, GetTokenInformation, IsValidSid, NO_INHERITANCE,
            PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED,
            TOKEN_QUERY, TOKEN_USER, TokenUser,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        /// `ACCESS_ALLOWED_ACE_TYPE` (winnt.h); its windows-sys home needs a
        /// feature we do not otherwise use.
        const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
        /// `FILE_ALL_ACCESS`: what Windows stores for `GENERIC_ALL` on a file.
        const FILE_ALL_ACCESS: u32 = 0x001F_01FF;

        fn win32(code: u32) -> io::Error {
            io::Error::from_raw_os_error(code as i32)
        }

        /// A buffer the system allocated with `LocalAlloc`; freed on drop.
        struct Local(*mut c_void);

        impl Drop for Local {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    // SAFETY: the pointer came from a system call that
                    // allocates with LocalAlloc and is freed only here.
                    unsafe { LocalFree(self.0) };
                }
            }
        }

        /// The process token, open for queries; closed on drop.
        struct Token(HANDLE);

        impl Token {
            fn open() -> io::Result<Self> {
                // SAFETY: no arguments; returns a pseudo handle that needs
                // no closing.
                let process = unsafe { GetCurrentProcess() };
                let mut token: HANDLE = ptr::null_mut();
                // SAFETY: `process` is the current process's pseudo handle;
                // `token` is a valid out pointer.
                if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self(token))
            }
        }

        impl Drop for Token {
            fn drop(&mut self) {
                // SAFETY: the handle was opened by `Token::open` and is
                // closed only here.
                unsafe { CloseHandle(self.0) };
            }
        }

        /// The current user's `TOKEN_USER`, in a buffer aligned for it.
        /// The SID it points to lives inside the same buffer.
        pub(super) struct CurrentUser {
            buffer: Vec<u64>,
        }

        impl CurrentUser {
            pub(super) fn get() -> io::Result<Self> {
                let token = Token::open()?;
                let mut needed = 0u32;
                // SAFETY: a size query: null buffer with length 0; `needed`
                // is a valid out pointer. It fails with
                // ERROR_INSUFFICIENT_BUFFER and sets `needed`.
                unsafe { GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut needed) };
                if needed == 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
                let len =
                    u32::try_from(buffer.len() * 8).map_err(|_| io::Error::other("token size"))?;
                // SAFETY: `buffer` holds `len` writable bytes, aligned to 8
                // (enough for TOKEN_USER); `needed` is a valid out pointer.
                let ok = unsafe {
                    GetTokenInformation(
                        token.0,
                        TokenUser,
                        buffer.as_mut_ptr().cast::<c_void>(),
                        len,
                        &mut needed,
                    )
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                let user = Self { buffer };
                // SAFETY: the SID pointer was just written by the system and
                // points into `buffer`, which is alive.
                if unsafe { IsValidSid(user.sid()) } == 0 {
                    return Err(io::Error::other("the current user has no valid SID"));
                }
                Ok(user)
            }

            fn sid(&self) -> *mut c_void {
                let user = self.buffer.as_ptr().cast::<TOKEN_USER>();
                // SAFETY: GetTokenInformation(TokenUser) wrote a TOKEN_USER
                // at the start of the aligned, live buffer.
                unsafe { (*user).User.Sid }
            }
        }

        /// A new access list with one entry: full access for the user.
        pub(super) struct OwnerOnlyAcl(Local);

        impl OwnerOnlyAcl {
            pub(super) fn new(user: &CurrentUser) -> io::Result<Self> {
                let access = EXPLICIT_ACCESS_W {
                    grfAccessPermissions: GENERIC_ALL,
                    grfAccessMode: SET_ACCESS,
                    grfInheritance: NO_INHERITANCE,
                    Trustee: TRUSTEE_W {
                        pMultipleTrustee: ptr::null_mut(),
                        MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                        TrusteeForm: TRUSTEE_IS_SID,
                        TrusteeType: TRUSTEE_IS_USER,
                        ptstrName: user.sid().cast::<u16>(),
                    },
                };
                let mut acl: *mut ACL = ptr::null_mut();
                // SAFETY: one valid entry whose SID lives in `user`; no old
                // list; `acl` is a valid out pointer, freed by `Local`.
                let code = unsafe { SetEntriesInAclW(1, &access, ptr::null(), &mut acl) };
                let acl = Local(acl.cast());
                if code != ERROR_SUCCESS {
                    return Err(win32(code));
                }
                Ok(Self(acl))
            }
        }

        /// Replace the file's access list with `acl`, protected.
        pub(super) fn set_dacl(file: HANDLE, acl: &OwnerOnlyAcl) -> io::Result<()> {
            // SAFETY: `file` is an open file handle the caller's `File`
            // owns; owner, group and SACL are not changed (null); `acl` is a
            // valid list alive for the call.
            let code = unsafe {
                SetSecurityInfo(
                    file,
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    acl.0.0.cast::<ACL>(),
                    ptr::null(),
                )
            };
            if code != ERROR_SUCCESS {
                return Err(win32(code));
            }
            Ok(())
        }

        /// A file's access list, read through its handle. The list points
        /// into the descriptor, which this value owns.
        pub(super) struct Dacl {
            descriptor: Local,
            dacl: *mut ACL,
        }

        impl Dacl {
            pub(super) fn of(file: HANDLE) -> io::Result<Self> {
                let mut dacl: *mut ACL = ptr::null_mut();
                let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
                // SAFETY: `file` is an open handle the caller's `File` owns;
                // only the DACL is asked for; the out pointers are valid.
                // The descriptor is freed by `Local`.
                let code = unsafe {
                    GetSecurityInfo(
                        file,
                        SE_FILE_OBJECT,
                        DACL_SECURITY_INFORMATION,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        &mut dacl,
                        ptr::null_mut(),
                        &mut descriptor,
                    )
                };
                let descriptor = Local(descriptor);
                if code != ERROR_SUCCESS {
                    return Err(win32(code));
                }
                Ok(Self { descriptor, dacl })
            }

            pub(super) fn is_protected(&self) -> io::Result<bool> {
                let mut control = 0u16;
                let mut revision = 0u32;
                // SAFETY: the descriptor is the valid one returned by
                // GetSecurityInfo and alive; the out pointers are valid.
                let ok = unsafe {
                    GetSecurityDescriptorControl(self.descriptor.0, &mut control, &mut revision)
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(control & SE_DACL_PROTECTED != 0)
            }

            /// The mask and SID of the list's only entry, when it has
            /// exactly one and it allows access. A null list (everyone may
            /// do anything) has none.
            pub(super) fn only_allowed_entry(&self) -> io::Result<Option<Entry<'_>>> {
                if self.dacl.is_null() {
                    return Ok(None);
                }
                let mut size = ACL_SIZE_INFORMATION::default();
                // SAFETY: `dacl` is valid while the descriptor lives; `size`
                // is a writable ACL_SIZE_INFORMATION of the size passed.
                let ok = unsafe {
                    GetAclInformation(
                        self.dacl,
                        (&mut size as *mut ACL_SIZE_INFORMATION).cast::<c_void>(),
                        std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                        AclSizeInformation,
                    )
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                if size.AceCount != 1 {
                    return Ok(None);
                }
                let mut ace: *mut c_void = ptr::null_mut();
                // SAFETY: index 0 exists (AceCount is 1); `ace` is a valid
                // out pointer and will point into `dacl`.
                if unsafe { GetAce(self.dacl, 0, &mut ace) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                let header = ace.cast::<ACE_HEADER>();
                // SAFETY: every entry starts with an ACE_HEADER; `ace` points
                // into the live list.
                let kind = unsafe { (*header).AceType };
                if kind != ACCESS_ALLOWED_ACE_TYPE {
                    return Ok(None);
                }
                let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
                // SAFETY: the header says this is an ACCESS_ALLOWED_ACE, so
                // `Mask` is part of it.
                let mask = unsafe { (*allowed).Mask };
                // SAFETY: as above; the SID starts at `SidStart` inside the
                // entry. Only the address is taken.
                let sid = unsafe { (&raw mut (*allowed).SidStart).cast::<c_void>() };
                Ok(Some(Entry {
                    mask,
                    sid,
                    _list: PhantomData,
                }))
            }
        }

        /// The one allowing entry of a [`Dacl`]; its SID points into the
        /// list, so the entry cannot outlive it.
        pub(super) struct Entry<'a> {
            mask: u32,
            sid: *mut c_void,
            _list: PhantomData<&'a Dacl>,
        }

        impl Entry<'_> {
            pub(super) fn is_full_access(&self) -> bool {
                self.mask & GENERIC_ALL != 0 || self.mask & FILE_ALL_ACCESS == FILE_ALL_ACCESS
            }

            /// Whether the entry is for `user`.
            pub(super) fn is_for(&self, user: &CurrentUser) -> bool {
                // SAFETY: both SIDs are valid: one inside an entry of the
                // list this entry borrows, one inside the user's live token
                // buffer.
                unsafe { EqualSid(self.sid, user.sid()) != 0 }
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::fs::File;
    use std::io;
    use std::path::Path;

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "owner-only files are not supported on this platform",
        )
    }

    pub(crate) fn create_new(_path: &Path) -> io::Result<File> {
        Err(unsupported())
    }

    pub(crate) fn open_existing(_path: &Path) -> io::Result<File> {
        Err(unsupported())
    }

    pub(crate) fn restrict(_file: &File) -> io::Result<()> {
        Err(unsupported())
    }

    pub(crate) fn is_owner_only(_file: &File) -> io::Result<bool> {
        Ok(false)
    }
}
