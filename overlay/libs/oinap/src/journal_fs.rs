//! The journal's file system work: create and check its directories, open the journal file
//! without following reparse points, rotate it by handle. The decisions are
//! [`crate::journal_guard`]'s; this module only reads the facts it needs.
//!
//! A refused location is an `io::Error` of kind `PermissionDenied` whose inner error is the
//! [`Refusal`] ([`refusal_of`]).
//!
//! Windows (the station): owners and DACLs come from the handle (`GetSecurityInfo`), attributes
//! and the link count from `GetFileInformationByHandle`; missing directories are created with
//! [`DIRECTORY_SDDL`](crate::journal_guard::DIRECTORY_SDDL); rotation renames the checked handle
//! (`SetFileInformationByHandle(FileRenameInfo)`). Elsewhere (tests, development): symbolic links,
//! non-directories, group/other write bits and extra hard links are refused; owners are not
//! checked.

use crate::journal_guard::{assess, check_dir, check_file, denied_is_refusal, Health, Refusal};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

/// The `io::Error` for a refused location.
pub fn refused(refusal: Refusal) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, refusal)
}

/// Access denied on the location becomes [`Refusal::Unreadable`]; other errors, and refusals,
/// are returned as they are.
pub fn denied_is_tamper(e: io::Error) -> io::Error {
    if refusal_of(&e).is_none() && denied_is_refusal(&e) {
        refused(Refusal::Unreadable)
    } else {
        e
    }
}

/// The refusal inside an error from this module, if it is one.
pub fn refusal_of(e: &io::Error) -> Option<Refusal> {
    e.get_ref()?.downcast_ref::<Refusal>().copied()
}

/// The open, checked journal file and its length.
pub struct Opened {
    pub file: File,
    pub len: u64,
}

/// Creates the directories of `chain` (outermost first) that are missing, with the protected
/// DACL, and checks every one of them.
pub fn prepare_dirs(chain: &[PathBuf]) -> io::Result<()> {
    for dir in chain {
        imp::create_dir_protected(dir)?;
        check_dir(&imp::dir_facts(dir)?).map_err(refused)?;
    }
    Ok(())
}

/// Opens (creating when missing) the journal file for appending, without following a reparse
/// point, and checks the handle.
pub fn open_journal(path: &Path) -> io::Result<Opened> {
    let file = imp::open_append(path)?;
    let (facts, len) = imp::file_facts(&file, path)?;
    check_file(&facts).map_err(refused)?;
    Ok(Opened { file, len })
}

/// The write-free check `--oinap-status` runs: nothing is created, nothing followed.
pub fn inspect(root: &Path, dir: &Path, file: &Path) -> Health {
    assess(root, dir, file, imp::dir_facts, imp::file_facts_at)
}

/// Renames the checked journal `opened` to `to`, replacing `to`.
pub fn rotate(opened: &Opened, from: &Path, to: &Path) -> io::Result<()> {
    imp::rename_checked(&opened.file, from, to)
}

#[cfg(windows)]
mod imp {
    use crate::journal_guard::{Ace, AceKind, DirFacts, FileFacts, Trustee, DIRECTORY_SDDL};
    use std::{
        fs::{File, OpenOptions},
        io,
        mem::{size_of, zeroed},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
        ptr::null_mut,
    };
    use winapi::{
        shared::{
            minwindef::{DWORD, FALSE, LPVOID, TRUE},
            sddl::ConvertStringSecurityDescriptorToSecurityDescriptorW,
            winerror::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS},
        },
        um::{
            accctrl::SE_FILE_OBJECT,
            aclapi::GetSecurityInfo,
            fileapi::{
                CreateDirectoryW, GetFileInformationByHandle, SetFileInformationByHandle,
                BY_HANDLE_FILE_INFORMATION, FILE_RENAME_INFO,
            },
            minwinbase::{FileRenameInfo, SECURITY_ATTRIBUTES},
            securitybaseapi::{GetAce, GetAclInformation, IsWellKnownSid},
            winbase::{LocalFree, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT},
            winnt::{
                AclSizeInformation, WinBuiltinAdministratorsSid, WinLocalSystemSid,
                ACCESS_ALLOWED_ACE, ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE,
                ACCESS_DENIED_CALLBACK_ACE_TYPE, ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE,
                ACCESS_DENIED_OBJECT_ACE_TYPE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION,
                DACL_SECURITY_INFORMATION, DELETE, FILE_APPEND_DATA, FILE_READ_ATTRIBUTES, HANDLE,
                OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, READ_CONTROL, SYNCHRONIZE,
            },
        },
    };

    /// `SDDL_REVISION_1`.
    const SDDL_REVISION_1: DWORD = 1;

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    /// Frees a buffer the system allocated with `LocalAlloc`.
    struct LocalBox(LPVOID);

    impl Drop for LocalBox {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the pointer came from an API that documents `LocalFree`.
                unsafe { LocalFree(self.0) };
            }
        }
    }

    /// `CreateDirectoryW` with the protected DACL; an existing directory is left as it is (and
    /// checked by the caller).
    pub fn create_dir_protected(dir: &Path) -> io::Result<()> {
        let sddl = wide(Path::new(DIRECTORY_SDDL));
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `sddl` is NUL terminated; `sd` receives a LocalAlloc buffer freed below.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                null_mut(),
            )
        };
        if ok == FALSE {
            return Err(io::Error::last_os_error());
        }
        let _sd = LocalBox(sd);
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as DWORD,
            lpSecurityDescriptor: sd,
            bInheritHandle: FALSE,
        };
        let path = wide(dir);
        // SAFETY: `path` is NUL terminated, `attributes` points at a valid descriptor.
        if unsafe { CreateDirectoryW(path.as_ptr(), &mut attributes) } != FALSE {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
            return Ok(());
        }
        Err(e)
    }

    fn handle_info(handle: HANDLE) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        // SAFETY: plain C struct, filled by the call.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        // SAFETY: `handle` is an open handle owned by the caller.
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == FALSE {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    }

    fn trustee(sid: PSID) -> Trustee {
        // SAFETY: `sid` points into a security descriptor that outlives this call.
        unsafe {
            if IsWellKnownSid(sid, WinLocalSystemSid) != FALSE {
                Trustee::System
            } else if IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != FALSE {
                Trustee::Administrators
            } else {
                Trustee::Other
            }
        }
    }

    /// The ACEs of a non-NULL DACL.
    ///
    /// SAFETY: `dacl` points at a valid ACL that outlives this call.
    unsafe fn aces(dacl: *mut ACL) -> io::Result<Vec<Ace>> {
        let mut size: ACL_SIZE_INFORMATION = zeroed();
        if GetAclInformation(
            dacl,
            &mut size as *mut _ as LPVOID,
            size_of::<ACL_SIZE_INFORMATION>() as DWORD,
            AclSizeInformation,
        ) == FALSE
        {
            return Err(io::Error::last_os_error());
        }
        let mut aces = Vec::with_capacity(size.AceCount as usize);
        for index in 0..size.AceCount {
            let mut ace: LPVOID = null_mut();
            if GetAce(dacl, index, &mut ace) == FALSE {
                return Err(io::Error::last_os_error());
            }
            let header = &*(ace as *const ACE_HEADER);
            let parsed = match header.AceType {
                ACCESS_ALLOWED_ACE_TYPE => {
                    let allowed = &*(ace as *const ACCESS_ALLOWED_ACE);
                    Ace {
                        kind: AceKind::Allow,
                        trustee: trustee(&allowed.SidStart as *const DWORD as PSID),
                        mask: allowed.Mask,
                    }
                }
                ACCESS_DENIED_ACE_TYPE
                | ACCESS_DENIED_OBJECT_ACE_TYPE
                | ACCESS_DENIED_CALLBACK_ACE_TYPE
                | ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE => Ace {
                    kind: AceKind::Deny,
                    trustee: Trustee::Other,
                    mask: 0,
                },
                _ => Ace {
                    kind: AceKind::Unknown,
                    trustee: Trustee::Other,
                    mask: 0,
                },
            };
            aces.push(parsed);
        }
        Ok(aces)
    }

    /// Attributes, owner and DACL of `dir`, read from a handle opened without following a
    /// reparse point.
    pub fn dir_facts(dir: &Path) -> io::Result<DirFacts> {
        let handle = OpenOptions::new()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(dir)?;
        let raw = handle.as_raw_handle() as HANDLE;
        let info = handle_info(raw)?;
        let mut owner: PSID = null_mut();
        let mut dacl: *mut ACL = null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `raw` is open with READ_CONTROL; the out pointers point into `sd`, freed by
        // `_sd` after the last use below.
        let status = unsafe {
            GetSecurityInfo(
                raw,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let _sd = LocalBox(sd);
        let owner = if owner.is_null() {
            Trustee::Other
        } else {
            trustee(owner)
        };
        let dacl = if dacl.is_null() {
            None
        } else {
            // SAFETY: `dacl` points into `sd`, alive until `_sd` drops.
            Some(unsafe { aces(dacl)? })
        };
        Ok(DirFacts {
            attributes: info.dwFileAttributes,
            owner,
            dacl,
        })
    }

    /// Attributes and link count of `path`, from a handle opened for attributes only, without
    /// following a reparse point and without creating anything.
    pub fn file_facts_at(path: &Path) -> io::Result<FileFacts> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let info = handle_info(file.as_raw_handle() as HANDLE)?;
        Ok(FileFacts {
            attributes: info.dwFileAttributes,
            links: info.nNumberOfLinks,
        })
    }

    /// The journal file opened for appending (created when missing), without following a reparse
    /// point. `DELETE` access so the same, checked handle can be renamed.
    pub fn open_append(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .append(true)
            .create(true)
            .access_mode(FILE_APPEND_DATA | FILE_READ_ATTRIBUTES | DELETE | SYNCHRONIZE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    }

    pub fn file_facts(file: &File, _path: &Path) -> io::Result<(FileFacts, u64)> {
        let info = handle_info(file.as_raw_handle() as HANDLE)?;
        let len = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
        Ok((
            FileFacts {
                attributes: info.dwFileAttributes,
                links: info.nNumberOfLinks,
            },
            len,
        ))
    }

    /// Renames the open, checked `file` to `to` (full path), replacing it.
    pub fn rename_checked(file: &File, _from: &Path, to: &Path) -> io::Result<()> {
        let name: Vec<u16> = to.as_os_str().encode_wide().collect();
        let name_bytes = name.len() * size_of::<u16>();
        let header = size_of::<FILE_RENAME_INFO>();
        // Room for the struct, the name and a NUL, aligned for FILE_RENAME_INFO.
        let words = (header + name_bytes + size_of::<u16>()).div_ceil(size_of::<u64>());
        let mut buffer = vec![0u64; words];
        let info = buffer.as_mut_ptr() as *mut FILE_RENAME_INFO;
        // SAFETY: `buffer` is large enough and aligned for the struct plus the name.
        unsafe {
            (*info).ReplaceIfExists = TRUE;
            (*info).RootDirectory = null_mut();
            (*info).FileNameLength = name_bytes as DWORD;
            std::ptr::copy_nonoverlapping(name.as_ptr(), (*info).FileName.as_mut_ptr(), name.len());
        }
        // SAFETY: the handle has DELETE access; the buffer holds a FILE_RENAME_INFO.
        let ok = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle() as HANDLE,
                FileRenameInfo,
                info as LPVOID,
                (buffer.len() * size_of::<u64>()) as DWORD,
            )
        };
        if ok == FALSE {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::journal_guard::{
        Ace, AceKind, DirFacts, FileFacts, Trustee, ATTRIBUTE_DIRECTORY, ATTRIBUTE_REPARSE_POINT,
        WRITE_RIGHTS,
    };
    use std::{
        fs::{self, File, OpenOptions},
        io,
        path::Path,
    };

    fn attributes(meta: &fs::Metadata) -> u32 {
        let mut attributes = 0;
        if meta.file_type().is_symlink() {
            attributes |= ATTRIBUTE_REPARSE_POINT;
        }
        if meta.is_dir() {
            attributes |= ATTRIBUTE_DIRECTORY;
        }
        attributes
    }

    pub fn create_dir_protected(dir: &Path) -> io::Result<()> {
        match fs::create_dir(dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e),
            _ => Ok(()),
        }
    }

    /// Owners are not checked here; group or other write bits count as a foreign write.
    pub fn dir_facts(dir: &Path) -> io::Result<DirFacts> {
        let meta = fs::symlink_metadata(dir)?;
        let mut dacl = Vec::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o022 != 0 {
                dacl.push(Ace {
                    kind: AceKind::Allow,
                    trustee: Trustee::Other,
                    mask: WRITE_RIGHTS,
                });
            }
        }
        Ok(DirFacts {
            attributes: attributes(&meta),
            owner: Trustee::System,
            dacl: Some(dacl),
        })
    }

    /// Refuses a symbolic link before opening; the link count is read from the handle.
    pub fn open_append(path: &Path) -> io::Result<File> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(super::refused(crate::journal_guard::Refusal::ReparsePoint))
            }
            _ => {}
        }
        OpenOptions::new().create(true).append(true).open(path)
    }

    pub fn file_facts(file: &File, _path: &Path) -> io::Result<(FileFacts, u64)> {
        let meta = file.metadata()?;
        #[cfg(unix)]
        let links = {
            use std::os::unix::fs::MetadataExt;
            u32::try_from(meta.nlink()).unwrap_or(u32::MAX)
        };
        #[cfg(not(unix))]
        let links = 1;
        Ok((
            FileFacts {
                attributes: attributes(&meta),
                links,
            },
            meta.len(),
        ))
    }

    pub fn rename_checked(_file: &File, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    /// Attributes and link count of `path` itself (a symbolic link is not followed).
    pub fn file_facts_at(path: &Path) -> io::Result<FileFacts> {
        let meta = fs::symlink_metadata(path)?;
        #[cfg(unix)]
        let links = {
            use std::os::unix::fs::MetadataExt;
            u32::try_from(meta.nlink()).unwrap_or(u32::MAX)
        };
        #[cfg(not(unix))]
        let links = 1;
        Ok(FileFacts {
            attributes: attributes(&meta),
            links,
        })
    }
}
