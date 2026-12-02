//! Ask the host to keep a file in one extent, then check whether it did.

use std::fs::File;
use std::io;
use std::path::Path;

/// Reserve `len` bytes as one extent. Returns false when this host cannot.
pub(crate) fn reserve_one_extent(file: &File, len: u64) -> bool {
    #[cfg(target_os = "macos")]
    {
        preallocate_contig(file, len)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (file, len);
        false
    }
}

pub(crate) fn file_is_one_extent(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        extent_count(path).unwrap_or(0) == 1
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

#[cfg(target_os = "macos")]
fn preallocate_contig(file: &File, len: u64) -> bool {
    if len == 0 {
        return true;
    }
    #[repr(C)]
    struct Fstore {
        flags: u32,
        posmode: i32,
        offset: i64,
        length: i64,
        bytesalloc: i64,
    }
    let mut store = Fstore {
        flags: 0x2 | 0x4,
        posmode: 3,
        offset: 0,
        length: len as i64,
        bytesalloc: 0,
    };
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    }
    unsafe { fcntl(file.as_raw_fd(), 42, &mut store) == 0 }
}

#[cfg(target_os = "macos")]
fn extent_count(path: &Path) -> io::Result<u32> {
    #[repr(C)]
    struct AttrList {
        bitmapcount: u16,
        reserved: u16,
        commonattr: u32,
        volattr: u32,
        dirattr: u32,
        fileattr: u32,
        forkattr: u32,
    }
    #[repr(C)]
    struct AttrRef {
        offset: i32,
        length: u32,
    }
    let mut list = AttrList {
        bitmapcount: 5,
        reserved: 0,
        commonattr: 0,
        volattr: 0,
        dirattr: 0,
        fileattr: 0x0000_0800,
        forkattr: 0,
    };
    let mut buf = [0u8; 4096];
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    extern "C" {
        fn getattrlist(
            path: *const i8,
            attr_list: *mut AttrList,
            attr_buf: *mut std::ffi::c_void,
            attr_buf_size: usize,
            options: u32,
        ) -> i32;
    }
    let rc = unsafe {
        getattrlist(
            c_path.as_ptr(),
            &mut list,
            buf.as_mut_ptr().cast(),
            buf.len(),
            0x0000_0001,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if buf.len() < 8 {
        return Ok(0);
    }
    let attr = unsafe { &*(buf.as_ptr().add(4) as *const AttrRef) };
    if attr.length == 0 {
        return Ok(0);
    }
    Ok(attr.length / 8)
}
