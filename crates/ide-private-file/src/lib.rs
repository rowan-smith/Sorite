//! Make a file readable and writable by its owner only.
//!
//! The run secrets file (`run-secrets.toml`, ADR 0063) holds values that
//! nobody but the person who wrote them may read. On Unix that is mode
//! `0600`. On Windows a file inherits the access list of its folder, which
//! outside the user profile often lets every user read it, so the file gets
//! a *protected* access list (nothing inherited) with a single entry that
//! gives the current user full access.
//!
//! Windows needs Win32 security calls, which are `unsafe`. The workspace
//! forbids `unsafe`; the owner approved this crate as the one exception on
//! 2026-12-11, limited to the `windows` module below, until the operating
//! system credential store replaces the secrets file (Phase 3 package 036).
//! When that lands the secrets file, and with it this crate, goes away.
//!
//! Two operations:
//!
//! - [`restrict_to_owner`] makes the file private.
//! - [`is_owner_only`] says whether it is private now, so a caller can tell
//!   the person when a file was readable by others and had to be fixed.

use std::io;
use std::path::Path;

/// Make `path` readable and writable by the current user only.
///
/// Unix: mode `0600`. Windows: a protected access list with one entry,
/// full access for the current user; inherited entries are removed.
/// Idempotent. Fails when the file does not exist or cannot be changed;
/// the caller must then not write secrets to it.
pub fn restrict_to_owner(path: &Path) -> io::Result<()> {
    imp::restrict_to_owner(path)
}

/// Whether only the current user can read or write `path`.
///
/// Unix: no group or other permission bits. Windows: the access list is
/// protected (inherits nothing) and holds exactly one entry, which allows
/// the current user. A missing access list (which Windows reads as "everyone
/// may do anything") is not private. Fails when the file does not exist.
pub fn is_owner_only(path: &Path) -> io::Result<bool> {
    imp::is_owner_only(path)
}

#[cfg(unix)]
mod imp {
    use std::fs;
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    pub(crate) fn restrict_to_owner(path: &Path) -> io::Result<()> {
        // Fails on a missing path, which is what we want.
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
    }

    pub(crate) fn is_owner_only(path: &Path) -> io::Result<bool> {
        Ok(fs::metadata(path)?.permissions().mode() & 0o077 == 0)
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // Owner exception 2026-12-11 (ADR 0063); see the crate docs.
mod imp {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GENERIC_ALL, HANDLE, LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::{
        EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SET_ACCESS,
        SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation,
        GetSecurityDescriptorControl, GetTokenInformation, IsValidSid, NO_INHERITANCE,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED, TOKEN_QUERY,
        TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// `ACCESS_ALLOWED_ACE_TYPE` (winnt.h); its windows-sys home needs a
    /// feature we do not otherwise use.
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    /// `FILE_ALL_ACCESS`: what Windows stores for `GENERIC_ALL` on a file.
    const FILE_ALL_ACCESS: u32 = 0x001F_01FF;

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn win32(code: u32) -> io::Error {
        io::Error::from_raw_os_error(code as i32)
    }

    /// The current user's `TOKEN_USER`, in a buffer aligned for it. The SID
    /// it points to lives inside the same buffer.
    struct CurrentUser {
        buffer: Vec<u64>,
    }

    impl CurrentUser {
        fn get() -> io::Result<Self> {
            let mut token: HANDLE = ptr::null_mut();
            // SAFETY: GetCurrentProcess returns a pseudo handle that needs no
            // closing; `token` is a valid out pointer.
            if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let result = Self::from_token(token);
            // SAFETY: `token` was opened above and is closed exactly once.
            unsafe { CloseHandle(token) };
            result
        }

        fn from_token(token: HANDLE) -> io::Result<Self> {
            let mut needed = 0u32;
            // SAFETY: a size query: null buffer with length 0; `needed` is a
            // valid out pointer. It fails with ERROR_INSUFFICIENT_BUFFER.
            unsafe { GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed) };
            if needed == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
            let len = u32::try_from(buffer.len() * 8).map_err(|_| io::Error::other("token"))?;
            // SAFETY: `buffer` holds at least `len` writable bytes, aligned to
            // 8 (enough for TOKEN_USER); `needed` is a valid out pointer.
            let ok = unsafe {
                GetTokenInformation(
                    token,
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
            // SAFETY: the SID pointer was just filled in by the system and
            // points into `buffer`, which is alive.
            if unsafe { IsValidSid(user.sid()) } == 0 {
                return Err(io::Error::other("the current user has no valid SID"));
            }
            Ok(user)
        }

        fn sid(&self) -> *mut c_void {
            // SAFETY: GetTokenInformation(TokenUser) wrote a TOKEN_USER at the
            // start of the aligned buffer.
            unsafe { (*self.buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        }
    }

    /// A buffer the system allocated with LocalAlloc; freed on drop.
    struct Local(*mut c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the pointer came from a system call that allocates
                // with LocalAlloc and is freed exactly once here.
                unsafe { LocalFree(self.0) };
            }
        }
    }

    pub(crate) fn restrict_to_owner(path: &Path) -> io::Result<()> {
        // SetNamedSecurityInfoW on a missing file reports ERROR_FILE_NOT_FOUND
        // too; checking first gives the usual io::ErrorKind::NotFound text.
        std::fs::metadata(path)?;
        let user = CurrentUser::get()?;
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
        // SAFETY: one valid entry; no old list (a fresh list with only this
        // entry); `acl` is a valid out pointer, freed by `Local` below.
        let code = unsafe { SetEntriesInAclW(1, &access, ptr::null(), &mut acl) };
        let acl_guard = Local(acl.cast());
        if code != ERROR_SUCCESS {
            return Err(win32(code));
        }
        let name = wide(path);
        // SAFETY: `name` is NUL-terminated and alive; owner, group and SACL
        // are not changed (null); `acl` is the list built above, alive until
        // `acl_guard` drops after this call.
        let code = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                acl,
                ptr::null(),
            )
        };
        drop(acl_guard);
        if code != ERROR_SUCCESS {
            return Err(win32(code));
        }
        Ok(())
    }

    pub(crate) fn is_owner_only(path: &Path) -> io::Result<bool> {
        let name = wide(path);
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `name` is NUL-terminated; only the DACL is asked for; the
        // out pointers are valid. `dacl` points into `descriptor`, which is
        // freed by `Local` once we are done with both.
        let code = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut dacl,
                ptr::null_mut(),
                &mut descriptor,
            )
        };
        let _descriptor = Local(descriptor);
        if code == ERROR_FILE_NOT_FOUND {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        if code != ERROR_SUCCESS {
            return Err(win32(code));
        }
        // A null DACL grants everyone everything.
        if dacl.is_null() {
            return Ok(false);
        }
        let mut control = 0u16;
        let mut revision = 0u32;
        // SAFETY: `descriptor` is the valid descriptor returned above; the out
        // pointers are valid.
        if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if control & SE_DACL_PROTECTED == 0 {
            return Ok(false);
        }
        let mut size = ACL_SIZE_INFORMATION::default();
        // SAFETY: `dacl` is valid while `descriptor` lives; `size` is a
        // properly sized, writable ACL_SIZE_INFORMATION.
        let ok = unsafe {
            GetAclInformation(
                dacl,
                (&mut size as *mut ACL_SIZE_INFORMATION).cast::<c_void>(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if size.AceCount != 1 {
            return Ok(false);
        }
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: index 0 exists (AceCount is 1); `ace` is a valid out pointer
        // and points into `dacl`.
        if unsafe { GetAce(dacl, 0, &mut ace) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: every ACE starts with an ACE_HEADER; `ace` is valid while
        // `descriptor` lives.
        let header = unsafe { (*ace).Header };
        if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
            return Ok(false);
        }
        // SAFETY: the header says this is an ACCESS_ALLOWED_ACE, so Mask and
        // the SID starting at SidStart are part of it.
        let (mask, sid) = unsafe { ((*ace).Mask, (&raw mut (*ace).SidStart).cast::<c_void>()) };
        let user = CurrentUser::get()?;
        // SAFETY: both SIDs are valid: one inside the ACE, one inside the
        // token buffer, both alive for this call.
        let same = unsafe { EqualSid(sid, user.sid()) } != 0;
        let full = mask & GENERIC_ALL != 0 || mask & FILE_ALL_ACCESS == FILE_ALL_ACCESS;
        Ok(same && full)
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::io;
    use std::path::Path;

    pub(crate) fn restrict_to_owner(_path: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "owner-only files are not supported on this platform",
        ))
    }

    pub(crate) fn is_owner_only(_path: &Path) -> io::Result<bool> {
        Ok(false)
    }
}
